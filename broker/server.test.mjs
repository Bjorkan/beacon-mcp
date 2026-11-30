import test from 'node:test';
import assert from 'node:assert/strict';
import { once } from 'node:events';
import { request as httpRequest } from 'node:http';
import { createHash, randomBytes } from 'node:crypto';
import { build, config } from './server.mjs';
import { openDatabase } from './database.mjs';
import { mkdtemp, rm } from 'node:fs/promises';
import { join } from 'node:path';
import { tmpdir } from 'node:os';

const cfg = config({
  BROKER_BEACON_ORIGIN: 'https://beacon.example.org',
  MCP_PUBLIC_URL: 'https://mcp.example.org',
  MCP_OAUTH_CLIENT_ID: 'gateway',
  MCP_OAUTH_CLIENT_SECRET: 'a'.repeat(48),
  MCP_AUTH_ALLOW_ALL_USERS: 'true',
  BROKER_DCR_MODE: 'restricted',
  BROKER_ALLOWED_CALLBACKS: 'https://client.example.org/callback',
});
const user = '123e4567-e89b-42d3-a456-426614174000';

async function setup(t, beacon, database, configOverride = cfg, metadataFetch) {
  const server = build(configOverride, beacon, database, metadataFetch);
  server.listen(0, '127.0.0.1');
  await once(server, 'listening');
  const close = () => new Promise(resolve => server.close(() => resolve()));
  t.after(close);
  // Raw HTTP is intentional: Node fetch normalizes the Host header in newer
  // Node/Undici releases. Emulate the reverse proxy without weakening checks.
  const call = (path, { method = 'GET', headers = {}, body } = {}) => new Promise((resolve, reject) => {
    const req = httpRequest({ hostname: '127.0.0.1', port: server.address().port,
      path, method, headers: { Host: 'beacon.example.org', ...headers } }, res => {
      const chunks = [];
      res.on('data', chunk => chunks.push(chunk));
      res.on('end', () => {
        const text = Buffer.concat(chunks).toString();
        resolve({ status: res.statusCode, headers: res.headers, text, json: () => JSON.parse(text) });
      });
      res.on('error', reject);
    });
    req.setTimeout(5000, () => req.destroy(new Error('request timeout')));
    req.on('error', reject);
    req.end(body);
  });
  call.close = close;
  return call;
}

test('broker publishes path-issuer OAuth discovery and requires a trusted Host', async t => {
  const call = await setup(t);
  const response = await call('/.well-known/oauth-authorization-server/mcp-auth');
  assert.equal(response.status, 200);
  const metadata = response.json();
  assert.equal(metadata.issuer, cfg.issuer);
  assert.ok(!metadata.dpop_signing_alg_values_supported);
  assert.ok(metadata.authorization_endpoint.startsWith(cfg.issuer + '/'));
  assert.ok(metadata.token_endpoint.startsWith(cfg.issuer + '/'));
  assert.ok(metadata.registration_endpoint);
  assert.ok(metadata.code_challenge_methods_supported.includes('S256'));
  assert.equal((await call('/mcp-auth/.well-known/oauth-authorization-server', {
    headers: { Host: 'wrong.example.org' },
  })).status, 403);
});

test('DCR, PKCE, consent, refresh across database restart and revoked Beacon session through real provider', async t => {
  let revoked = false, linked = 0;
  const beacon = {
    async user(token, bearer) {
      return (bearer ? token === 'dedicated' && !revoked : token === 'browser') ? user : undefined;
    },
    async link(token, expected) {
      assert.equal(token, 'browser');
      assert.equal(expected, user);
      linked++;
      return { subject: user, token: 'dedicated', expires: Date.now() + 3600000 };
    },
  };
  const directory = await mkdtemp(join(tmpdir(), 'beacon-oauth-restart-'));
  const opts = { directory, key: randomBytes(32).toString('base64url'), issuer: cfg.issuer, resource: cfg.resource };
  let database = await openDatabase(opts);
  let call = await setup(t, beacon, database);
  t.after(async () => { await call.close(); await database.close(); await rm(directory, { recursive: true, force: true }); });
  const metadata = (await call('/.well-known/oauth-authorization-server/mcp-auth')).json();
  const path = url => new URL(url).pathname + new URL(url).search;
  const redirectUri = 'https://client.example.org/callback';
  const registration = await call(path(metadata.registration_endpoint), {
    method: 'POST', headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ redirect_uris: [redirectUri], grant_types: ['authorization_code', 'refresh_token'],
      response_types: ['code'], token_endpoint_auth_method: 'none', client_name: 'Offline test' }),
  });
  assert.equal(registration.status, 201, registration.text);
  const client = registration.json().client_id;
  const unsafe = await call(path(metadata.registration_endpoint), {
    method: 'POST', headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ redirect_uris: [redirectUri], grant_types: ['authorization_code'],
      response_types: ['code'], token_endpoint_auth_method: 'none',
      sector_identifier_uri: 'https://127.0.0.1/internal' }),
  });
  assert.ok(unsafe.status >= 400, 'remote registration metadata must be rejected');
  const verifier = randomBytes(32).toString('base64url');
  const challenge = createHash('sha256').update(verifier).digest('base64url');
  const state = randomBytes(24).toString('base64url');
  const authorization = new URL(metadata.authorization_endpoint);
  authorization.search = new URLSearchParams({ client_id: client, redirect_uri: redirectUri,
    response_type: 'code', scope: 'beacon:read', resource: cfg.resource, state,
    code_challenge: challenge, code_challenge_method: 'S256' });
  const jar = new Map([['beacon_session', 'browser']]);
  const browser = async (url, opts = {}) => {
    assert.equal(new URL(url, cfg.issuer).origin, cfg.beaconOrigin);
    const response = await call(path(new URL(url, cfg.issuer)), {
      ...opts, headers: { Cookie: [...jar].map(([k,v]) => k + '=' + v).join('; '), ...opts.headers },
    });
    for (const raw of response.headers['set-cookie'] ?? []) {
      const [pair] = raw.split(';');
      const split = pair.indexOf('=');
      const key = pair.slice(0, split), value = pair.slice(split + 1);
      if (!value) jar.delete(key); else jar.set(key, value);
    }
    return response;
  };
  let next = authorization.href;
  let code;
  for (let i = 0; i < 12; i++) {
    let reply = await browser(next);
    if (reply.status === 200) {
      assert.match(reply.text, /Continue with Beacon|Authorize Beacon MCP/);
      const crossOrigin = await browser(next, { method: 'POST', headers: {
        Origin: 'https://evil.example.org', 'Content-Type': 'application/x-www-form-urlencoded',
      }, body: 'decision=allow' });
      assert.equal(crossOrigin.status, 403);
      reply = await browser(next, { method: 'POST', headers: {
        Origin: cfg.beaconOrigin, 'Content-Type': 'application/x-www-form-urlencoded',
      }, body: 'decision=allow' });
    }
    assert.ok([302,303].includes(reply.status), 'Unexpected OAuth response: ' + reply.status + ' ' + reply.text);
    next = new URL(reply.headers.location, next).href;
    if (next.startsWith(redirectUri)) {
      const result = new URL(next);
      assert.equal(result.searchParams.get('state'), state);
      assert.equal(result.searchParams.get('error'), null);
      code = result.searchParams.get('code');
      break;
    }
  }
  assert.ok(code, 'No authorization code returned');
  assert.equal(linked, 1);
  const form = (url, params, basic) => call(path(url), {
    method: 'POST', headers: { 'Content-Type': 'application/x-www-form-urlencoded',
      ...(basic ? { Authorization: 'Basic ' + Buffer.from(cfg.clientId + ':' + cfg.secret).toString('base64') } : {}) },
    body: new URLSearchParams(params).toString(),
  });
  const exchange = await form(metadata.token_endpoint, {
    grant_type: 'authorization_code', client_id: client, code, redirect_uri: redirectUri,
    code_verifier: verifier, resource: cfg.resource,
  });
  assert.equal(exchange.status, 200, exchange.text);
  const tokens = exchange.json();
  assert.ok(tokens.access_token && tokens.refresh_token);
  const introspect = token => form(metadata.introspection_endpoint, { token, token_type_hint: 'access_token' }, true);
  const active = (await introspect(tokens.access_token)).json();
  assert.equal(active.active, true);
  assert.equal(active.sub, user);
  assert.equal(active.iss, cfg.issuer);
  assert.deepEqual([active.aud].flat(), [cfg.resource]);
  assert.equal(active.scope, 'beacon:read');
  assert.equal((await introspect(tokens.refresh_token)).json().active, false);
  assert.ok(!JSON.stringify(active).includes('dedicated'));
  await call.close();
  await database.close();
  database = await openDatabase(opts);
  call = await setup(t, beacon, database);
  assert.equal((await introspect(tokens.access_token)).json().active, true);
  const refresh = await form(metadata.token_endpoint, { grant_type: 'refresh_token',
    client_id: client, refresh_token: tokens.refresh_token, resource: cfg.resource });
  assert.equal(refresh.status, 200, refresh.text);
  const rotated = refresh.json();
  assert.ok(rotated.access_token && rotated.refresh_token);
  revoked = true;
  assert.equal((await introspect(rotated.access_token)).json().active, false);
  const blocked = await form(metadata.token_endpoint, { grant_type: 'refresh_token',
    client_id: client, refresh_token: rotated.refresh_token, resource: cfg.resource });
  assert.notEqual(blocked.status, 200);
});

test('CIMD discovery is opt-in and only exact configured URLs and callbacks are accepted', async t => {
  const id = 'https://client.example.org/client.json';
  const callback = 'https://client.example.org/callback';
  const policy = { ...cfg.policy, mode: 'disabled', metadata: new Set([id]), jwks: new Set() };
  let fetches = 0;
  const call = await setup(t, undefined, undefined, { ...cfg, policy }, async (url, options) => {
    assert.equal(url, id);
    assert.equal(options.redirect, 'error');
    fetches++;
    return Response.json({ client_id: id, client_name: 'Allowed CIMD',
      redirect_uris: [callback], grant_types: ['authorization_code','refresh_token'],
      response_types: ['code'], token_endpoint_auth_method: 'none' });
  });
  const metadata = (await call('/.well-known/oauth-authorization-server/mcp-auth')).json();
  assert.equal(metadata.client_id_metadata_document_supported, true);
  assert.equal(metadata.registration_endpoint, undefined);
  const verifier = randomBytes(32).toString('base64url');
  const query = client_id => new URLSearchParams({ client_id, redirect_uri: callback, response_type: 'code',
    scope: 'beacon:read', resource: cfg.resource, state: 'test-state',
    code_challenge_method: 'S256', code_challenge: createHash('sha256').update(verifier).digest('base64url') }).toString();
  const auth = new URL(metadata.authorization_endpoint).pathname;
  const allowed = await call(auth + '?' + query(id));
  assert.equal(allowed.status, 303, allowed.text);
  assert.equal(fetches, 1);
  const denied = await call(auth + '?' + query('https://127.0.0.1/private'));
  assert.ok(denied.status >= 400, denied.text);
  assert.equal(fetches, 1);
});
