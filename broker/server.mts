import { generateKeyPairSync, randomBytes, timingSafeEqual } from 'node:crypto';
import { createServer } from 'node:http';
import { fileURLToPath } from 'node:url';
import { memoryAdapter } from './store.mts';
import { openDatabase } from './database.mts';
import { DurableVault } from './durable-vault.mts';
import { isCimdId, interactionRedirect, normalizeNative, validRegistration, validCimd, metadataFetcher } from './client-policy.mts';
import { secret as readSecret } from './secrets.mts';
import express from 'express';
import type { Request, Response, NextFunction } from 'express';
import type { BrokerConfig, BrokerDatabase, MetadataFetch, ClientMetadata, PersonalOperation, NativeSession, AccessToken, OAuthGrant, AuthResult } from './types.mts';
import rateLimit from 'express-rate-limit';
import Provider, { errors } from 'oidc-provider';
import { Beacon, Vault, browserSession, uuid } from './beacon.mts';
import { WRITE_SCOPES, writeRequest } from './personal-write.mts';

const PREFIX = '/mcp-auth';
const SCOPE = 'beacon:read';
const PERSONAL_SCOPES = Object.freeze({ atlas: 'beacon:atlas:read', alerts: 'beacon:alerts:read' });
const personalScopes = (cfg: BrokerConfig): string[] => cfg.personal ? [...Object.values(PERSONAL_SCOPES),
  ...(cfg.personalWrite ? new Set(Object.values(WRITE_SCOPES)) : [])] : [];
const resourceScopes = (cfg: BrokerConfig): string[] => [SCOPE, ...personalScopes(cfg)];
const hasScope = (value: unknown, scope: string) => typeof value === 'string' && value.split(' ').includes(scope);
function required(env: NodeJS.ProcessEnv, key: string): string {
  const value = env[key];
  if (!value || value.length > 2048) throw new Error('Missing or invalid ' + key);
  return value;
}
function origin(value: string) {
  const url = new URL(value);
  if (url.protocol !== 'https:' || url.username || url.password || url.search ||
      url.hash || url.pathname !== '/') throw new Error('Expected HTTPS origin');
  return url.origin;
}
export function config(env: NodeJS.ProcessEnv): BrokerConfig {
  const beaconOrigin = origin(required(env, 'BROKER_BEACON_ORIGIN'));
  const resource = origin(required(env, 'MCP_PUBLIC_URL'));
  const clientId = required(env, 'MCP_OAUTH_CLIENT_ID');
  const secret = readSecret(env, 'MCP_OAUTH_CLIENT_SECRET') ?? '';
  if (secret.length < 32 || secret.length > 2048 || !/^[A-Za-z0-9._~-]+$/.test(secret) ||
      !/^[A-Za-z0-9._~-]+$/.test(clientId)) throw new Error('Use a random URL-safe introspection secret and client ID');
  const allowAll = env.MCP_AUTH_ALLOW_ALL_USERS ?? 'false';
  const users = (env.MCP_AUTH_ALLOWED_USERS ?? '').split(',').map(s => s.trim()).filter(Boolean);
  if (!['true','false'].includes(allowAll) || users.some(s => !uuid(s)) ||
      (allowAll === 'true') === (users.length > 0)) throw new Error('Choose an explicit UUID allowlist or allow-all');
  const days = env.BROKER_GRANT_TTL_DAYS ?? '7';
  if (!/^([1-9]|[12][0-9]|30)$/.test(days)) throw new Error('BROKER_GRANT_TTL_DAYS must be 1–30');
  const issuer = beaconOrigin + PREFIX;
  // Outbound metadata may never address the authorization/resource origins.
  // Client registration is automatic; no callback or client allowlists.
  const policy = { blockedOrigins: new Set([beaconOrigin, resource]) };
  const personal = env.MCP_OAUTH_PERSONAL_ENABLED ?? 'false';
  if (!['true','false'].includes(personal)) throw new Error('Invalid MCP_OAUTH_PERSONAL_ENABLED');
  const personalWrite = env.MCP_OAUTH_PERSONAL_WRITE_ENABLED ?? 'false';
  if (!['true','false'].includes(personalWrite) || (personalWrite === 'true' && personal !== 'true'))
    throw new Error('Personal writes require explicit personal read opt-in');
  return { beaconOrigin, issuer, resource, clientId, secret, grantDays: Number(days),
    personal: personal === 'true', personalWrite: personalWrite === 'true', policy,
    allowed: id => allowAll === 'true' || users.map(uuid).includes(id) };
}
const esc = (value: unknown) => String(value).replace(/[&<>"']/g, c =>
  ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' })[c]);

export function build(cfg: BrokerConfig, beacon: Beacon = new Beacon(cfg.beaconOrigin), database?: BrokerDatabase, metadataFetch?: MetadataFetch) {
  if (cfg.personal && !database) throw new Error('Personal access requires the durable vault');
  const grantSeconds = (cfg.grantDays ?? 7) * 86400;
  const vault = database ? new DurableVault(beacon, database, { ttl: grantSeconds * 1000 }) : new Vault(beacon, 512, grantSeconds * 1000);
  const key = database?.jwk ?? { ...generateKeyPairSync('rsa', { modulusLength: 2048 }).privateKey.export({ format: 'jwk' }),
    use: 'sig', alg: 'RS256', kid: randomBytes(16).toString('hex') };
  const consenting = new Set<string>(), linkingUsers = new Set<string>();
  const provider = new Provider(cfg.issuer, {
    adapter: database?.adapter ?? memoryAdapter(),
    // All remote CIMD/JWKS retrieval is bounded and DNS-pinned by the broker.
    // DCR cannot register remote key URLs or other server-side fetch targets.
    fetch: metadataFetcher(cfg.policy, metadataFetch),
    jwks: { keys: [key] },
    cookies: { keys: [database?.cookieKey ?? randomBytes(32).toString('base64url')], names: {
      session: '_beacon_mcp_session', interaction: '_beacon_mcp_interaction',
      resume: '_beacon_mcp_resume',
    }},
    clients: [{
      client_id: cfg.clientId, client_secret: cfg.secret,
      token_endpoint_auth_method: 'client_secret_basic',
      grant_types: [], response_types: [], redirect_uris: [],
    }],
    clientAuthMethods: ['none', 'client_secret_basic', 'client_secret_post', 'private_key_jwt'],
    responseTypes: ['code'],
    subjectTypes: ['public'],
    pkce: { required: () => true },
    ttl: { AccessToken: 900, RefreshToken: grantSeconds, Grant: grantSeconds,
      Session: 900, Interaction: 600, AuthorizationCode: 60 },
    expiresWithSession: () => false,
    issueRefreshToken: (_ctx, client) => client.grantTypeAllowed('refresh_token'),
    rotateRefreshToken: () => true,
    // Explicit revocation of either token ends the entire dedicated grant.
    // In particular, prevent an in-flight refresh from reviving a revoked grant.
    revokeGrantPolicy: () => true,
    // Always collect fresh consent for a new authorization request. Do not
    // silently reuse a previous user's grant after a browser account switch.
    loadExistingGrant: async ctx => {
      const id = ctx.oidc.result?.consent?.grantId;
      return id ? ctx.oidc.provider.Grant.find(id) : undefined;
    },
    findAccount: async (_ctx, sub, token) => {
      if (!uuid(sub) || !cfg.allowed(sub)) return undefined;
      if (token && !(await vault.valid(token.grantId, sub))) return undefined;
      return { accountId: sub, async claims() { return { sub }; } };
    },
    interactions: { url: (_ctx, interaction) => PREFIX + '/interaction/' + interaction.uid },
    features: {
      devInteractions: { enabled: false },
      // oidc-provider 9.15.1 implements CIMD draft-03. Acknowledge the exact
      // reviewed revision, never silently accept a future experimental draft.
      clientIdMetadataDocument: { enabled: true, ack: 'draft-03',
        allowFetch: (_ctx, id) => id !== cfg.issuer && id !== cfg.resource && isCimdId(id, cfg.policy),
        allowClient: (_ctx, client) => validCimd(client, cfg.policy) },
      requestObjects: { enabled: false },
      dPoP: { enabled: false },
      registration: { enabled: true,
        initialAccessToken: false,
        issueRegistrationAccessToken: false },
      registrationManagement: { enabled: false },
      userinfo: { enabled: false },
      revocation: { enabled: true, allowedPolicy: (_ctx, client, token) => client.clientId === token.clientId },
      introspection: { enabled: true, allowedPolicy: async (_ctx, client, token) =>
        client.clientId === cfg.clientId && token.kind === 'AccessToken' &&
        cfg.allowed(token.accountId) && await vault.valid(token.grantId, token.accountId) },
      resourceIndicators: {
        enabled: true, defaultResource: () => cfg.resource, useGrantedResource: () => true,
        getResourceServerInfo: (_ctx, resource, client) => {
          if (resource !== cfg.resource || client.clientId === cfg.clientId) throw new errors.InvalidTarget();
          return { scope: resourceScopes(cfg).join(' '), audience: cfg.resource, accessTokenTTL: 900, accessTokenFormat: 'opaque' };
        },
      },
    },
  });
  // The pinned provider's discovery extension cannot override its derived
  // scopes_supported field. Keep resource scopes in resourceIndicators (not
  // global OIDC scopes); advertise the union only on generated discovery.
  provider.use(async (ctx, next) => {
    await next();
    if (ctx.oidc?.route === 'discovery' && ctx.status === 200 &&
        Array.isArray(ctx.body?.scopes_supported)) {
      ctx.body.scopes_supported = [...new Set([...ctx.body.scopes_supported, ...resourceScopes(cfg)])];
    }
  });
  // Only the loopback-bound broker / trusted TLS reverse proxy may reach this
  // service. The entry point replaces forwarded host/protocol headers.
  provider.proxy = true;
  const revoke = grantId => Promise.resolve(vault.remove(grantId)).catch(() => {});
  provider.on('grant.revoked', (_ctx, grantId) => { void revoke(grantId); });
  provider.on('grant.destroyed', grant => { void revoke(grant.jti); });
  const app = express();
  app.disable('x-powered-by');
  const router = express.Router();
  const security = (_req: Request, res: Response, next: NextFunction) => {
    res.set({ 'Cache-Control': 'no-store', 'Referrer-Policy': 'no-referrer',
      'Content-Security-Policy': "default-src 'none'; form-action 'self'; frame-ancestors 'none'; base-uri 'none'",
      'X-Content-Type-Options': 'nosniff', 'X-Frame-Options': 'DENY' });
    next();
  };
  const page = (res: Response, title: string, body: string, status = 200) =>
    res.status(status).type('html').send('<!doctype html><meta charset="utf-8"><title>' +
      esc(title) + '</title><h1>' + esc(title) + '</h1>' + body);
  async function details(req: Request, res: Response) {
    const info = await provider.interactionDetails(req, res);
    if (info.uid !== req.params.uid || !['login','consent'].includes(info.prompt.name)) {
      throw new Error('Invalid interaction');
    }
    return info;
  }
  const interaction = '/interaction/:uid';
  router.get(interaction, security, async (req, res) => {
    const info = await details(req, res);
    const client = await provider.Client.find(info.params.client_id);
    if (!interactionRedirect(client, info.params.redirect_uri)) return res.sendStatus(403);
    const user = await beacon.user(browserSession(req.headers.cookie));
    if (!user) return page(res, 'Sign in to Beacon',
      '<p><a target="_blank" rel="noopener noreferrer" href="' + esc(cfg.beaconOrigin) +
      '">Open Beacon and sign in</a>, then return here and reload this page.</p>' +
      '<p>No Beacon password is collected by this service.</p>');
    if (!cfg.allowed(user)) return page(res, 'Access denied', '<p>This Beacon account is not permitted.</p>', 403);
    if (info.prompt.name === 'consent' && info.session?.accountId !== user) {
      return page(res, 'Account changed', '<p>Restart the connection with the intended Beacon account.</p>', 403);
    }
    const consent = info.prompt.name === 'consent';
    const requestedScopes = info.prompt.details.missingResourceScopes?.[cfg.resource] ?? [];
    const personalConsent = [
      ...(requestedScopes.includes(PERSONAL_SCOPES.atlas) ? ['Read your personal Atlas pins and dashboard settings.'] : []),
      ...(requestedScopes.includes(PERSONAL_SCOPES.alerts) ? ['Read your personal alert rules and notification settings.'] : []),
      ...(requestedScopes.includes('beacon:atlas:write') ? ['Change or remove your Atlas pins and dashboard settings, including rules removed by unpinning.'] : []),
      ...(requestedScopes.includes('beacon:alerts:write') ? ['Create, change or delete alert rules and turn email or push notifications on or off.'] : []),
    ].map(label => '<p>' + esc(label) + '</p>').join('');
    const clientHost = client.clientIdMetadataDocument === true
      ? '<p>Client metadata host: ' + esc(new URL(info.params.client_id).hostname) + '</p><p>Published client metadata; application name is self-declared.</p>' :
      '<p>Unverified dynamically registered client; application name is self-declared.</p>';
    return page(res, consent ? 'Authorize Beacon MCP' : 'Continue with Beacon',
      '<p>Account: ' + esc(user) + '</p><p>Client: ' + esc(client?.clientName ?? info.params.client_id) +
      '</p>' + clientHost + '<p>Registered callback: ' + esc(info.params.redirect_uri) +
      '</p><p>' + (consent ? 'Allow this client to use read-only public network tools for up to ' + esc(cfg.grantDays ?? 7) + ' days. You can revoke the dedicated Beacon MCP session in Beacon.' :
      'Use your currently signed-in Beacon account.') + '</p>' +
      (consent ? personalConsent : '') +
      '<form method="post"><button name="decision" value="allow">Continue</button> ' +
      '<button name="decision" value="deny">Cancel</button></form>');
  });
  router.post(interaction, security, express.urlencoded({ extended: false, limit: '2kb' }), async (req, res) => {
    // All browser actions require the exact Beacon origin plus the provider's
    // signed interaction cookie and matching URL UID. No cross-origin writes.
    if (req.headers.origin !== cfg.beaconOrigin ||
        (req.headers['sec-fetch-site'] && req.headers['sec-fetch-site'] !== 'same-origin')) {
      return res.sendStatus(403);
    }
    const info = await details(req, res);
    const client = await provider.Client.find(info.params.client_id);
    if (!interactionRedirect(client, info.params.redirect_uri)) return res.sendStatus(403);
    if (req.body?.decision === 'deny') return provider.interactionFinished(req, res,
      { error: 'access_denied', error_description: 'User declined' }, { mergeWithLastSubmission: false });
    if (req.body?.decision !== 'allow') return res.sendStatus(400);
    const session = browserSession(req.headers.cookie);
    const user = await beacon.user(session);
    if (!user || !cfg.allowed(user)) return res.sendStatus(403);
    if (info.prompt.name === 'login') return provider.interactionFinished(req, res,
      { login: { accountId: user, remember: false } }, { mergeWithLastSubmission: false });
    if (info.session?.accountId !== user || consenting.has(info.uid) || linkingUsers.has(user)) return res.sendStatus(403);
    const requested: Record<string, string[]> = info.prompt.details.missingResourceScopes ?? {};
    if (Object.keys(requested).some(resource => resource !== cfg.resource) ||
        Object.values(requested).flat().some(scope => !resourceScopes(cfg).includes(scope))) return res.sendStatus(403);
    const oidcScopes = info.prompt.details.missingOIDCScope ?? [];
    if (oidcScopes.some(scope => !['openid','offline_access'].includes(scope)) ||
        (info.prompt.details.missingOIDCClaims ?? []).length) return res.sendStatus(403);
    const grant = new provider.Grant({ accountId: user, clientId: info.params.client_id });
    if (oidcScopes.length) grant.addOIDCScope(oidcScopes.join(' '));
    const scopes = requested[cfg.resource] ?? [];
    if ((scopes.includes('beacon:atlas:write') && !scopes.includes(PERSONAL_SCOPES.atlas)) ||
        (scopes.includes('beacon:alerts:write') && !scopes.includes(PERSONAL_SCOPES.alerts))) return res.sendStatus(403);
    if (scopes.includes(SCOPE)) grant.addResourceScope(cfg.resource, scopes);
    else return res.sendStatus(403);
    consenting.add(info.uid);
    linkingUsers.add(user);
    let linked: NativeSession | undefined, grantId: string | undefined, saved = false;
    try {
      if (!(await vault.available(consenting.size - 1))) return res.sendStatus(503);
      if (database) {
        try { await (vault as DurableVault).claimConsent(info.uid, user); }
        catch { return res.status(409).type('text').send('Authorization already submitted or unavailable; restart the connection.'); }
      }
      if (database && client.clientIdMetadataDocument !== true) await database.promoteClient(info.params.client_id);
      grantId = await grant.save();
      linked = await beacon.link(session, user);
      if (!linked) { await grant.destroy(); return res.sendStatus(403); }
      await vault.put(grantId, linked);
      saved = true;
      return await provider.interactionFinished(req, res, { consent: { grantId } }, { mergeWithLastSubmission: true });
    } catch (error) {
      if (saved) await revoke(grantId);
      else if (linked && beacon.logout) await beacon.logout(linked.token).catch(() => {});
      if (grantId) await grant.destroy().catch(() => {});
      throw error;
    } finally {
      consenting.delete(info.uid);
      linkingUsers.delete(user);
    }
  });
  // Local readiness is not exposed by the documented public reverse proxy.
  router.get('/readyz', async (_req, res) => {
    try { if (database) await database.ready(); res.sendStatus(204); }
    catch { res.sendStatus(503); }
  });
  // Parse only DCR JSON here; the provider consumes req.body via its documented
  // upstream-body fallback and still performs all protocol validation.
  router.post('/reg', express.json({ limit: '12kb', strict: true }), (req, res, next) => {
    normalizeNative(req.body);
    if (!validRegistration(req.body)) return res.status(400).json({ error: 'invalid_client_metadata' });
    next();
  });
  // Separate bounded endpoint budget in addition to the listener-wide cap.
  // A single bucket is intentional: behind the TLS proxy the socket peer is
  // shared, and untrusted forwarding headers must not create new buckets.
  const delegatedLimiter = rateLimit({
    windowMs: 60000, limit: 240, keyGenerator: () => 'delegated',
    standardHeaders: 'draft-8', legacyHeaders: false,
    message: { error: 'rate_limited' },
  });
  let delegatedPending = 0;
  // Dedicated resource-server interface, not a generic HTTP proxy. Require
  // both the gateway credential and the user's actual OAuth access token.
  // Never accept a caller-selected user ID, grant ID, URL, method or headers.
  router.post('/delegated', security, delegatedLimiter, (req, res, next) => {
    if (!cfg.personal) return res.sendStatus(404);
    const expected = Buffer.from('Basic ' + Buffer.from(cfg.clientId + ':' + cfg.secret).toString('base64'));
    const supplied = Buffer.from(req.headers.authorization ?? '');
    if (supplied.length !== expected.length || !timingSafeEqual(supplied, expected)) return res.sendStatus(401);
    next();
  }, express.json({ limit: cfg.personalWrite ? '280kb' : '12kb', strict: true }), async (req, res) => {
    const input = req.body;
    if (!input || Array.isArray(input) ||
        !Object.hasOwn(input, 'operation') || !Object.hasOwn(input, 'token') ||
        typeof input.token !== 'string' || !/^[A-Za-z0-9._~+/-]{1,8192}={0,2}$/.test(input.token) ||
        typeof input.operation !== 'string') return res.status(400).json({ error: 'invalid_request' });
    const writing = Object.hasOwn(WRITE_SCOPES, input.operation);
    if (writing && !cfg.personalWrite) return res.sendStatus(404);
    if (!writing && !Object.hasOwn(PERSONAL_SCOPES, input.operation)) return res.status(400).json({ error: 'invalid_request' });
    if (Object.keys(input).length !== (writing ? 3 : 2) ||
        (writing && !Object.hasOwn(input,'arguments'))) return res.status(400).json({ error: 'invalid_request' });
    if (writing && !writeRequest(input.operation, input.arguments)) return res.status(400).json({ error: 'invalid_request' });
    const scope = writing ? WRITE_SCOPES[input.operation] : PERSONAL_SCOPES[input.operation];
    const required = [SCOPE, scope, ...(writing ? [scope.replace(':write', ':read')] : [])];
    if (delegatedPending >= 8) {
      res.set('Retry-After', '1');
      return res.status(429).json({ error: 'rate_limited' });
    }
    delegatedPending++;
    try {
      const authorized = async (): Promise<AuthResult | undefined> => {
        const token: AccessToken | undefined = await provider.AccessToken.find(input.token);
        if (!token?.isValid || token.kind !== 'AccessToken' || token.isSenderConstrained() ||
            !uuid(token.accountId) || !cfg.allowed(token.accountId) || !token.grantId ||
            token.clientId === cfg.clientId) return undefined;
        const audience = [token.aud].flat();
        if (audience.length !== 1 || audience[0] !== cfg.resource) return undefined;
        const grant: OAuthGrant | undefined = await provider.Grant.find(token.grantId);
        if (!grant || grant.isExpired || grant.clientId !== token.clientId || grant.accountId !== token.accountId ||
            !(await provider.Client.find(token.clientId))) return undefined;
        if (!required.every(s => hasScope(token.scope, s) && hasScope(grant.getResourceScope(cfg.resource), s))) {
          return { insufficient: true };
        }
        return { grantId: token.grantId, subject: token.accountId };
      };
      const auth = await authorized();
      if (!auth) return res.status(401).json({ error: 'invalid_token' });
      if (auth.insufficient) return res.status(403).json({ error: 'insufficient_scope' });
      if (writing) {
        // Revalidate immediately before dispatch. Revocation cannot recall
        // a write already accepted upstream.
        const sameAuthorization = async () => {
          const current = await authorized();
          return current && !current.insufficient && current.grantId === auth.grantId && current.subject === auth.subject;
        };
        const result = await (vault as DurableVault).personalWrite(auth.grantId, auth.subject, input.operation, input.arguments, sameAuthorization);
        if (!result) return res.status(401).json({ error: 'invalid_token' });
        if (!(await sameAuthorization())) return res.status(503).json({ error: 'write_outcome_unknown' });
        return res.status(result.status).json(result.status === 200 ? { data: result.data } : { error: result.error });
      }
      const result = await (vault as DurableVault).personalRead(auth.grantId, auth.subject, input.operation as PersonalOperation);
      if (!result) return res.status(401).json({ error: 'invalid_token' });
      const after = await authorized();
      if (!after || after.insufficient || after.grantId !== auth.grantId || after.subject !== auth.subject) {
        return res.status(401).json({ error: 'invalid_token' });
      }
      if (result.data === null) return res.status(404).json({ error: 'feature_unavailable' });
      return res.json({ data: result.data });
    } finally { delegatedPending--; }
  });
  router.use(provider.callback());
  app.use(PREFIX, router);
  app.use((_err, _req, res, _next) => {
    if (!res.headersSent) res.status(503).type('text').send('Authorization unavailable; restart the connection.');
    else res.end();
  });
  let windowStart = Date.now(), requests = 0, registrations = 0;
  const server = createServer({ requestTimeout: 10000, headersTimeout: 10000, maxHeaderSize: 16384 }, (req, res) => {
    if (req.headers.host !== new URL(cfg.beaconOrigin).host) {
      res.writeHead(403).end(); return;
    }
    if (Date.now() - windowStart >= 60000) {
      windowStart = Date.now(); requests = 0; registrations = 0;
    }
    const isRegistration = req.method === 'POST' && req.url?.split('?')[0] === PREFIX + '/reg';
    if (++requests > 1200 || (isRegistration && ++registrations > 30)) {
      res.writeHead(429, { 'Retry-After': '60', 'Cache-Control': 'no-store' }).end(); return;
    }
    delete req.headers['x-forwarded-host'];
    delete req.headers['x-forwarded-port'];
    req.headers['x-forwarded-proto'] = 'https';
    // RFC 8414 path issuer discovery is rooted before the issuer path.
    // Normalize before Express derives originalUrl and mountPath.
    if (req.url === '/.well-known/oauth-authorization-server' + PREFIX) {
      req.url = PREFIX + '/.well-known/oauth-authorization-server';
    }
    app(req, res);
  });
  if (database) {
    const sweep = () => { void (vault as DurableVault).cleanup().catch(() => console.warn('broker session cleanup failed')); };
    const timer = setInterval(sweep, 60000);
    timer.unref();
    server.once('listening', sweep);
    server.once('close', () => clearInterval(timer));
  }
  return server;
}

if (process.argv[1] && fileURLToPath(import.meta.url) === process.argv[1]) {
  const cfg = config(process.env);
  const bind = process.env.BROKER_BIND ?? '127.0.0.1';
  if (!['127.0.0.1', '0.0.0.0'].includes(bind)) throw new Error('Invalid BROKER_BIND');
  // No fallback to RAM if the mounted directory or encryption key is invalid.
  process.umask(0o077);
  const database = await openDatabase({ directory: required(process.env, 'BROKER_DATA_DIR'),
    key: readSecret(process.env, 'BROKER_STORAGE_KEY'), issuer: cfg.issuer, resource: cfg.resource });
  const server = build(cfg, new Beacon(cfg.beaconOrigin), database);
  server.listen(3001, bind, () => console.log('Beacon OAuth broker listening on port 3001'));
  for (const signal of ['SIGINT','SIGTERM']) process.once(signal, () => {
    server.close(async () => { await database.close(); });
  });
}
