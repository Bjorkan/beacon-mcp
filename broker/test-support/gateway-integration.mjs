// CI-only cross-service fixture. Never points at a real Beacon instance.
// No TLS verification bypass, production token, or outbound network dependency.
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { readFile } from 'node:fs/promises';
import { createServer as createHttpServer, request } from 'node:http';
import { createServer as createHttpsServer } from 'node:https';
import { setTimeout as delay } from 'node:timers/promises';

const fixtureNode = '123e4567-e89b-42d3-a456-426614174099';
const version = '2026-07-28';
const meta = {
  'io.modelcontextprotocol/protocolVersion': version,
  'io.modelcontextprotocol/clientInfo': { name: 'oauth-integration', version: '1' },
  'io.modelcontextprotocol/clientCapabilities': {},
};
async function start(server) {
  server.listen(0, '127.0.0.1');
  await once(server, 'listening');
  return server.address().port;
}
async function close(server) {
  if (!server.listening) return;
  await new Promise(resolve => {
    server.close(resolve);
    server.closeAllConnections();
  });
}
function open(port, path, headers, body, timeout = 10000) {
  return new Promise((resolve, reject) => {
    const req = request({ hostname: '127.0.0.1', port, path,
      method: body === undefined ? 'GET' : 'POST',
      headers: { ...headers, ...(body === undefined ? {} : { 'Content-Length': Buffer.byteLength(body) }) },
    }, resolve);
    req.on('error', reject);
    req.setTimeout(timeout, () => req.destroy(new Error('local HTTP timeout')));
    req.end(body);
  });
}
async function read(response) {
  const chunks = [];
  let size = 0;
  for await (const chunk of response) {
    size += chunk.length;
    assert.ok(size <= 1024 * 1024, 'bounded test HTTP response');
    chunks.push(chunk);
  }
  return { status: response.statusCode, headers: response.headers,
    text: Buffer.concat(chunks).toString('utf8') };
}
export async function prepareGateway(t, brokerPort) {
  const binary = process.env.BEACON_MCP_INTEGRATION_BINARY;
  if (!binary) return undefined;
  assert.ok(process.env.OAUTH_TEST_CERT && process.env.OAUTH_TEST_KEY,
    'integration mode requires local TLS fixture');
  const tls = { cert: await readFile(process.env.OAUTH_TEST_CERT),
    key: await readFile(process.env.OAUTH_TEST_KEY) };
  let reads = 0, leaked = false;
  const proxy = createHttpsServer(tls, (req, res) => {
    if (['/mcp-auth/token/introspection','/mcp-auth/delegated'].includes(req.url) && req.method === 'POST') {
      // Only the two fixed resource-server endpoints are proxied. The target is a
      // loopback port controlled by the test and changes on broker restart.
      const upstream = request({ hostname: '127.0.0.1', port: brokerPort(),
        path: req.url, method: 'POST',
        headers: { ...req.headers, host: '127.0.0.1:' + proxy.address().port },
      }, reply => { res.writeHead(reply.statusCode, reply.headers); reply.pipe(res); });
      upstream.setTimeout(5000, () => upstream.destroy());
      upstream.on('error', () => {
        if (!res.headersSent) res.writeHead(503);
        res.end();
      });
      res.on('close', () => upstream.destroy());
      req.pipe(upstream);
      return;
    }
    // Public REST operations must NEVER receive either OAuth credentials,
    // a browser cookie, or the broker's dedicated Beacon session credential.
    if (req.headers.authorization || req.headers.cookie) {
      leaked = true;
      res.writeHead(403).end();
      return;
    }
    if (req.method === 'GET' && req.url.split('?')[0] === '/api/v1/nodes') {
      reads++;
      res.writeHead(200, { 'Content-Type': 'application/json' });
      res.end(JSON.stringify({ items: [{ id: fixtureNode, name: 'OAuth fixture' }], hasMore: false }));
    } else {
      res.writeHead(404).end();
    }
  });
  const tlsPort = await start(proxy);
  t.after(() => close(proxy));
  const origin = 'https://127.0.0.1:' + tlsPort;
  return { origin, start: cfg => startGateway(t, cfg, origin, binary, () => reads, () => leaked) };
}

async function startGateway(t, cfg, localOrigin, binary, publicReads, credentialLeaked) {
  // Reserve a loopback port; the child binds it immediately after release.
  const reservation = createHttpServer();
  const gatewayPort = await start(reservation);
  await close(reservation);
  const child = spawn(binary, [], {
    stdio: 'ignore',
    env: { ...process.env,
      HOST: '127.0.0.1', PORT: String(gatewayPort), LOG_LEVEL: 'silent',
      BEACON_BASE_URL: localOrigin, BEACON_WS_URL: localOrigin.replace('https:', 'wss:') + '/ws',
      BEACON_SUBSCRIPTIONS_ENABLED: 'true', BEACON_SUBSCRIPTIONS_TRAFFIC_ENABLED: 'false',
      MCP_AUTH_MODE: 'oauth', MCP_OAUTH_SUBSCRIPTIONS_ENABLED: 'true',
      MCP_OAUTH_PERSONAL_ENABLED: String(!!cfg.personal),
      MCP_OAUTH_PERSONAL_WRITE_ENABLED: String(!!cfg.personalWrite),
      MCP_PUBLIC_URL: cfg.resource, MCP_OAUTH_ISSUER: cfg.issuer,
      MCP_OAUTH_INTROSPECTION_URL: localOrigin + '/mcp-auth/token/introspection',
      MCP_OAUTH_CLIENT_ID: cfg.clientId, MCP_OAUTH_CLIENT_SECRET: cfg.secret,
      MCP_OAUTH_CLIENT_SECRET_FILE: '', MCP_AUTH_ALLOWED_USERS: '',
      MCP_AUTH_ALLOW_ALL_USERS: 'true',
      NO_PROXY: '127.0.0.1,localhost', no_proxy: '127.0.0.1,localhost',
    },
  });
  let exited = false;
  let spawnError;
  child.once('error', error => { spawnError = error; });
  child.once('exit', () => { exited = true; });
  t.after(async () => {
    if (exited || spawnError) return;
    child.kill('SIGTERM');
    for (let i = 0; i < 30 && !exited; i++) await delay(100);
    if (!exited) {
      child.kill('SIGKILL');
      for (let i = 0; i < 10 && !exited; i++) await delay(100);
    }
    assert.ok(exited, 'gateway process stopped');
  });
  const host = new URL(cfg.resource).host;
  const get = async path => read(await open(gatewayPort, path, { Host: host }));
  let ready = false;
  for (let i = 0; i < 100; i++) {
    if (spawnError) throw spawnError;
    assert.ok(!exited, 'gateway exited during startup');
    try {
      if ((await get('/healthz')).status === 200) { ready = true; break; }
    } catch { /* listener not yet ready */ }
    await delay(50);
  }
  assert.ok(ready, 'gateway startup deadline');
  assert.equal((await get('/readyz')).status, 200, 'TLS introspection readiness');
  const discovery = await get('/.well-known/oauth-protected-resource');
  assert.equal(discovery.status, 200);
  assert.equal(JSON.parse(discovery.text).resource, cfg.resource);
  assert.deepEqual(JSON.parse(discovery.text).authorization_servers, [cfg.issuer]);
  const scopes = ['beacon:read', ...(cfg.personal ? ['beacon:atlas:read','beacon:alerts:read'] : []),
    ...(cfg.personalWrite ? ['beacon:atlas:write','beacon:alerts:write'] : [])];
  assert.deepEqual(new Set(JSON.parse(discovery.text).scopes_supported), new Set(scopes));

  function rpc(token, method, params, timeout) {
    return open(gatewayPort, '/', {
      Host: host, Accept: 'application/json, text/event-stream',
      'Content-Type': 'application/json', 'MCP-Protocol-Version': version,
      'Mcp-Method': method,
      ...(method === 'tools/call' ? { 'Mcp-Name': params.name } : {}),
      ...(token ? { Authorization: 'Bearer ' + token } : {}),
    }, JSON.stringify({ jsonrpc: '2.0', id: 1, method, params: { ...params, _meta: meta } }), timeout);
  }
  async function search(token, status = 200) {
    const before = publicReads();
    const response = await read(await rpc(token, 'tools/call', { name: 'beacon_search', arguments: { limit: 1 } }));
    assert.equal(response.status, status);
    assert.equal(credentialLeaked(), false, 'credential crossed public data boundary');
    if (status === 200) {
      const result = JSON.parse(response.text).result;
      assert.equal(result.isError, false);
      assert.equal(result.structuredContent.data.items[0].id, fixtureNode);
      assert.ok(publicReads() > before, 'authenticated call reached public upstream');
    } else {
      assert.equal(publicReads(), before, 'denied call reached upstream');
      if (status === 401) assert.match(response.headers['www-authenticate'], /resource_metadata=/);
    }
  }
  async function listen(token) {
    const response = await rpc(token, 'subscriptions/listen', {
      notifications: { resourceSubscriptions: ['beacon://nodes/' + fixtureNode] },
    }, 45000);
    assert.equal(response.statusCode, 200);
    assert.match(response.headers['content-type'], /text\/event-stream/);
    const iterator = response[Symbol.asyncIterator]();
    let text = '';
    // A real SSE acknowledgement proves the OAuth token admitted the stream.
    while (!text.includes('acknowledged')) {
      const chunk = await iterator.next();
      assert.equal(chunk.done, false);
      text += chunk.value.toString();
      assert.ok(text.length <= 65536, 'bounded acknowledgement');
    }
    t.after(() => response.destroy());
    return {
      async expectClosed() {
        // The production revalidation interval is deliberately not shortened.
        // A 45 s socket timeout fails the test if revocation does not close it.
        for (;;) {
          const chunk = await iterator.next();
          if (chunk.done) break;
        }
        assert.equal(response.complete, true, 'expected clean SSE EOF');
      },
    };
  }
  async function tools(token, expected) {
    const response = await read(await rpc(token, 'tools/list', {}));
    assert.equal(response.status, 200);
    assert.equal(response.headers['cache-control'], 'no-store');
    const result = JSON.parse(response.text).result;
    const personal = result.tools.filter(tool => /^beacon_(atlas|alert)/.test(tool.name));
    assert.deepEqual(new Set(personal.map(tool => tool.name)), new Set(expected));
    assert.equal(result.tools.length, 14 + expected.length);
    for (const tool of personal.filter(tool => !['beacon_atlas','beacon_alerts'].includes(tool.name))) {
      assert.equal(tool.annotations.readOnlyHint, false);
      assert.equal(tool.annotations.destructiveHint, true);
    }
  }
  async function callTool(token, name, args = {}, code) {
    const before = publicReads();
    const response = await read(await rpc(token, 'tools/call', { name, arguments: args }));
    assert.equal(response.status, 200);
    assert.equal(response.headers['cache-control'], 'no-store');
    assert.equal(publicReads(), before, 'account operation used public data endpoint');
    assert.equal(credentialLeaked(), false, 'credential crossed public data boundary');
    assert.ok(!response.text.includes(token), 'OAuth token in tool result');
    assert.ok(!response.text.includes(cfg.secret), 'gateway credential in tool result');
    assert.ok(!response.text.includes(Buffer.from(cfg.clientId + ':' + cfg.secret).toString('base64')), 'encoded gateway credential in tool result');
    assert.ok(!response.text.includes('dedicated-native-fixture'), 'native credential in tool result');
    const result = JSON.parse(response.text).result;
    assert.equal(result.isError, !!code, JSON.stringify(result));
    if (code && code !== 'any') assert.equal(result.structuredContent.error.code, code);
    if (!code) {
      // Text-only clients must have every pin, revision and rule they need
      // to safely construct the next mutation, not just a success sentence.
      assert.equal(result.content[0].type,'text');
      assert.deepEqual(JSON.parse(result.content[0].text),result.structuredContent);
    }
    return result.structuredContent?.data;
  }
  return { search, listen, tools, callTool, ready: async expected => assert.equal((await get('/readyz')).status, expected) };
}
