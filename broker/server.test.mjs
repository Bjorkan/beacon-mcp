import test from 'node:test';
import assert from 'node:assert/strict';
import { once } from 'node:events';
import { build, config } from './server.mjs';

const cfg = config({
  BROKER_BEACON_ORIGIN: 'https://beacon.example.org',
  MCP_PUBLIC_URL: 'https://mcp.example.org',
  MCP_OAUTH_CLIENT_ID: 'gateway',
  MCP_OAUTH_CLIENT_SECRET: 'a'.repeat(48),
  MCP_AUTH_ALLOW_ALL_USERS: 'true',
});
test('broker publishes path-issuer OAuth discovery and requires a trusted Host', async t => {
  const server = build(cfg);
  server.listen(0, '127.0.0.1');
  await once(server, 'listening');
  t.after(() => server.close());
  const base = 'http://127.0.0.1:' + server.address().port;
  const request = path => fetch(base + path, { headers: { Host: 'beacon.example.org' } });
  const response = await request('/.well-known/oauth-authorization-server/mcp-auth');
  assert.equal(response.status, 200);
  const metadata = await response.json();
  assert.equal(metadata.issuer, cfg.issuer);
  assert.ok(metadata.authorization_endpoint.startsWith(cfg.issuer + '/'));
  assert.ok(metadata.token_endpoint.startsWith(cfg.issuer + '/'));
  assert.ok(metadata.registration_endpoint);
  assert.ok(metadata.code_challenge_methods_supported.includes('S256'));
  assert.equal((await fetch(base + '/mcp-auth/.well-known/oauth-authorization-server')).status, 403);
});
