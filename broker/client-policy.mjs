import { secret } from './secrets.mjs';
import { Resolver } from 'node:dns/promises';
import { request as httpsRequest } from 'node:https';
import { BlockList, isIP } from 'node:net';

const LOOPBACK = new Set(['127.0.0.1','[::1]','localhost']);
const invalidRaw = /[\x00-\x20\x7f\\]/;
const reservedQuery = new Set(['code','state','iss','error','error_description','error_uri','response']);
function parseUrl(raw) {
  if (typeof raw !== 'string' || raw.length > 2048 || invalidRaw.test(raw) || raw.includes('#')) return;
  try {
    const url = new URL(raw);
    if (url.username || url.password || url.href !== raw) return;
    return url;
  } catch { return; }
}
export function safeRedirect(raw) {
  const url = parseUrl(raw);
  return !!url && (url.protocol === 'https:' ||
    (url.protocol === 'http:' && LOOPBACK.has(url.hostname))) &&
    ![...url.searchParams.keys()].some(k => reservedQuery.has(k));
}
function loopbackIdentity(raw) {
  if (!safeRedirect(raw)) return;
  const url = new URL(raw);
  if (url.protocol !== 'http:' || !LOOPBACK.has(url.hostname)) return;
  url.port = '';
  return url.href;
}
function allowedRedirect(raw, policy, native = false) {
  if (!safeRedirect(raw)) return false;
  if (policy.open || policy.redirects.has(raw)) return true;
  const loop = native && loopbackIdentity(raw);
  return !!loop && [...policy.redirects].some(uri => loopbackIdentity(uri) === loop);
}
// The provider remains authoritative for exact redirect matching and the
// native-client port exception. Policy is an additional gate, not a bypass.
export function interactionRedirect(client, raw, policy) {
  return !!client && allowedRedirect(raw, policy, client.applicationType === 'native') &&
    client.redirectUriAllowed(raw);
}

// Only canonical public DNS HTTPS URLs are eligible for outbound retrieval.
// This intentionally excludes IP literals, custom ports and local DNS names.
export function remoteUrl(raw, policy) {
  const url = parseUrl(raw);
  if (!url || url.protocol !== 'https:' || url.port || !url.hostname.includes('.') ||
      isIP(url.hostname.replace(/^\[|\]$/g,'')) ||
      /(?:^|\.)(?:localhost|local|internal|lan|home|test|invalid|onion|arpa)$/i.test(url.hostname) ||
      url.hostname.endsWith('.') || policy?.blockedOrigins?.has(url.origin)) return;
  return url;
}
function urls(value, validator) {
  const values = (value ?? '').split(',').map(s => s.trim()).filter(Boolean);
  if (values.length > 32 || values.some(v => !validator(v))) throw new Error('Invalid client policy URLs');
  return new Set(values);
}
export function clientPolicy(env) {
  const redirects = urls(env.BROKER_ALLOWED_CALLBACKS, safeRedirect);
  const metadata = urls(env.BROKER_CIMD_URLS, remoteUrl);
  const jwks = urls(env.BROKER_CIMD_JWKS_URLS, remoteUrl);
  // Existing deployments with explicit allowlists retain their restrictions.
  const strategy = env.BROKER_CLIENT_POLICY ||
    (redirects.size || metadata.size || jwks.size || ['restricted','protected','disabled'].includes(env.BROKER_DCR_MODE) ? 'allowlist' : 'open');
  if (!['open','allowlist'].includes(strategy)) throw new Error('Invalid BROKER_CLIENT_POLICY');
  const open = strategy === 'open';
  const mode = env.BROKER_DCR_MODE || (open ? 'open' : 'disabled');
  if (!['disabled','open','restricted','protected'].includes(mode) ||
      (open && mode === 'restricted') || (!open && mode === 'open')) throw new Error('Invalid BROKER_DCR_MODE for client policy');
  if (open && (redirects.size || metadata.size || jwks.size)) throw new Error('Remove allowlists when selecting open client policy');
  const initialToken = secret(env, 'BROKER_DCR_INITIAL_ACCESS_TOKEN');
  if (mode === 'protected' && (!initialToken || !/^[A-Za-z0-9._~-]{32,256}$/.test(initialToken))) {
    throw new Error('Protected DCR requires a random initial access token');
  }
  const cimd = env.BROKER_CIMD_ENABLED || String(open || metadata.size > 0);
  if (!['true','false'].includes(cimd) || (cimd === 'true' && !open && !metadata.size)) throw new Error('Invalid BROKER_CIMD_ENABLED');
  if (!open && (mode !== 'disabled' || cimd === 'true') && !redirects.size) {
    throw new Error('BROKER_ALLOWED_CALLBACKS is required in allowlist mode');
  }
  if (mode === 'disabled' && cimd === 'false') throw new Error('Configure CIMD or enable DCR');
  return { open, redirects, metadata, jwks, mode, initialToken, cimd: cimd === 'true' };
}
export const cimdEnabled = policy => policy.cimd || policy.metadata.size > 0;
export function isCimdId(id, policy) {
  const url = remoteUrl(id, policy);
  return !!url && url.pathname !== '/' && (policy.open || policy.metadata.has(id));
}
const methods = new Set(['none','client_secret_basic','client_secret_post']);
const disallowed = ['sector_identifier_uri','request_uris','backchannel_logout_uri',
  'backchannel_client_notification_endpoint','tls_client_certificate_bound_access_tokens',
  'post_logout_redirect_uris','require_pushed_authorization_requests'];
export function validRegistration(body, policy) {
  if (!body || typeof body !== 'object' || Array.isArray(body)) return false;
  const { redirect_uris, grant_types, response_types, token_endpoint_auth_method, application_type } = body;
  return Array.isArray(redirect_uris) && redirect_uris.length > 0 && redirect_uris.length <= 8 &&
    redirect_uris.every(uri => allowedRedirect(uri, policy, application_type === 'native')) &&
    (!application_type || ['native','web'].includes(application_type)) &&
    (!grant_types || (Array.isArray(grant_types) && grant_types.every(g => ['authorization_code','refresh_token'].includes(g)))) &&
    (!response_types || (Array.isArray(response_types) && response_types.every(r => r === 'code'))) &&
    methods.has(token_endpoint_auth_method ?? 'client_secret_basic') &&
    ![...disallowed,'jwks_uri','jwks'].some(field => field in body);
}
// Native public clients often omit application_type in DCR. Supply the
// standards-compatible server default only for an all-loopback callback set.
export function normalizeNative(body) {
  if (body && !body.application_type && body.token_endpoint_auth_method === 'none' &&
      Array.isArray(body.redirect_uris) && body.redirect_uris.length &&
      body.redirect_uris.every(uri => loopbackIdentity(uri))) body.application_type = 'native';
  return body;
}
export function validCimd(client, policy) {
  return isCimdId(client.clientId, policy) && Array.isArray(client.redirectUris) &&
    client.redirectUris.length > 0 && client.redirectUris.length <= 8 &&
    client.redirectUris.every(uri => allowedRedirect(uri, policy, client.applicationType === 'native')) &&
    ['none','private_key_jwt'].includes(client.clientAuthMethod) &&
    !client.sectorIdentifierUri && (!client.jwksUri ||
      (!!remoteUrl(client.jwksUri, policy) && (policy.open || policy.jwks.has(client.jwksUri))));
}

// Reject special-use/non-global ranges, including IPv4-mapped IPv6, NAT64,
// documentation, transition and multicast addresses. Only ordinary global
// unicast IPv6 (2000::/3) is permitted.
const blocked = new BlockList();
for (const [ip,prefix] of [['0.0.0.0',8],['10.0.0.0',8],['100.64.0.0',10],['127.0.0.0',8],
  ['169.254.0.0',16],['172.16.0.0',12],['192.0.0.0',24],['192.0.2.0',24],['192.88.99.0',24],
  ['192.168.0.0',16],['198.18.0.0',15],['198.51.100.0',24],['203.0.113.0',24],['224.0.0.0',3]]) {
  blocked.addSubnet(ip,prefix,'ipv4');
}
const globalV6 = new BlockList();
globalV6.addSubnet('2000::',3,'ipv6');
for (const [ip,prefix] of [['2001::',23],['2001:db8::',32],['2002::',16],['3fff::',20]]) {
  blocked.addSubnet(ip,prefix,'ipv6');
}
export function publicAddress(ip) {
  const family = isIP(ip);
  return family === 4 ? !blocked.check(ip,'ipv4') :
    family === 6 && globalV6.check(ip,'ipv6') && !blocked.check(ip,'ipv6');
}
async function resolvePublic(host) {
  // c-ares resolution has its own short deadline, not an unbounded OS lookup.
  const resolver = new Resolver({timeout:1000,tries:1});
  const resolve = async family => {
    try { return await (family === 4 ? resolver.resolve4(host) : resolver.resolve6(host)); }
    catch (e) { if (['ENODATA','ENOTFOUND'].includes(e.code)) return []; throw e; }
  };
  return (await Promise.all([resolve(4),resolve(6)])).flat();
}
export async function pinnedTarget(host, resolve = resolvePublic) {
  const ips = await resolve(host);
  if (!Array.isArray(ips) || !ips.length || ips.length > 32 || !ips.every(publicAddress)) {
    throw new Error('OAuth metadata address is not public');
  }
  return { address:ips[0], family:isIP(ips[0]) };
}
// Connect to the checked address without a second DNS lookup. TLS still
// verifies the original DNS hostname. No redirects, forwarded credentials,
// custom proxy, compressed response or connection reuse.
async function publicHttps(raw, {signal}) {
  const url = new URL(raw);
  const target = await pinnedTarget(url.hostname);
  signal.throwIfAborted();
  return new Promise((resolve,reject) => {
    const req = httpsRequest(url, {
      method:'GET', agent:false, family:target.family, autoSelectFamily:false,
      lookup:(_hostname, options, cb) => options.all ? cb(null,[target]) : cb(null,target.address,target.family),
      servername:url.hostname, rejectUnauthorized:true, signal, maxHeaderSize:8192,
      headers:{Accept:'application/json','Accept-Encoding':'identity'},
    }, res => {
      if (res.statusCode !== 200 || (res.headers['content-encoding'] && res.headers['content-encoding'] !== 'identity')) {
        res.destroy(); reject(new Error('OAuth metadata unavailable')); return;
      }
      const chunks = [];
      let size = 0;
      res.on('data', chunk => {
        size += chunk.length;
        if (size > 32768) { res.destroy(); reject(new Error('OAuth metadata too large')); }
        else chunks.push(chunk);
      });
      res.on('error',reject);
      res.on('aborted',() => reject(new Error('OAuth metadata interrupted')));
      res.on('end',() => resolve(new Response(Buffer.concat(chunks), {
        status:200, headers:{'content-type':res.headers['content-type'] ?? 'application/json',
          'cache-control':res.headers['cache-control'] ?? 'no-store'},
      })));
    });
    req.on('error',reject);
    req.end();
  });
}
export function metadataFetcher(policy, fetcher = publicHttps) {
  let pending = 0, attempts = 0, started = Date.now();
  return async (input, options = {}) => {
    const raw = typeof input === 'string' ? input : input.href;
    if (!remoteUrl(raw,policy) || (!policy.open && !policy.metadata.has(raw) && !policy.jwks.has(raw)) || options.method !== 'GET') {
      throw new Error('Remote OAuth metadata not allowlisted or unsafe');
    }
    if (Date.now() - started >= 60000) { started = Date.now(); attempts = 0; }
    if (++attempts > 120 || pending >= 8) throw new Error('OAuth metadata fetch budget exhausted');
    pending++;
    try {
      const response = await fetcher(raw, {method:'GET',headers:{Accept:'application/json'},redirect:'error',signal:AbortSignal.timeout(3500)});
      if (response.status !== 200 || !response.body) {
        await response.body?.cancel();
        throw new Error('Remote OAuth metadata unavailable');
      }
      const chunks = [];
      let size = 0;
      const reader = response.body.getReader();
      try {
        for (;;) {
          const { value, done } = await reader.read();
          if (done) break;
          size += value.length;
          if (size > 32768) throw new Error('Remote OAuth metadata too large');
          chunks.push(value);
        }
      } finally { await reader.cancel().catch(() => {}); }
      return new Response(Buffer.concat(chunks), { status: 200, headers: response.headers });
    } finally { pending--; }
  };
}
