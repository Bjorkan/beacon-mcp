import test from 'node:test';
import assert from 'node:assert/strict';
import { once } from 'node:events';
import { request as httpRequest } from 'node:http';
import { createHash, randomBytes, generateKeyPairSync, sign } from 'node:crypto';
import { build, config } from './server.mts';
import { Beacon } from './beacon.mts';
import { prepareGateway } from './test-support/gateway-integration.mts';
import { openDatabase } from './database.mts';
import { mkdtemp, rm } from 'node:fs/promises';
import { join } from 'node:path';
import { tmpdir } from 'node:os';

const cfg = config({
  BROKER_BEACON_ORIGIN: 'https://beacon.example.org',
  MCP_PUBLIC_URL: 'https://mcp.example.org',
  MCP_OAUTH_CLIENT_ID: 'gateway',
  // Distinct random fixture secret, never a substring of a radio public key.
  MCP_OAUTH_CLIENT_SECRET: randomBytes(32).toString('base64url'),
  MCP_AUTH_ALLOW_ALL_USERS: 'true',
});
const user = '123e4567-e89b-42d3-a456-426614174000';
const defaultConfig = cfg;
const nativeToken = 'dedicated-native-fixture';
const radioKey = 'a'.repeat(64);
const ruleId = '123e4567-e89b-42d3-a456-426614174111';
const pin = {kind:'node',publicKey:radioKey,name:'Fixture node',view:'telemetry',
  telemetryTiles:['battery','noise','uptime','temperature']};

async function setup(t, beacon, database, configOverride = cfg, metadataFetch) {
  const server = build(configOverride, beacon, database, metadataFetch);
  server.listen(0, '127.0.0.1');
  await once(server, 'listening');
  const port = server.address().port;
  const close = () => new Promise(resolve => server.close(() => resolve()));
  t.after(close);
  // Raw HTTP is intentional: Node fetch normalizes the Host header in newer
  // Node/Undici releases. Emulate the reverse proxy without weakening checks.
  const call = (path, { method = 'GET', headers = {}, body } = {}) => new Promise((resolve, reject) => {
    const req = httpRequest({ hostname: '127.0.0.1', port,
      path, method, headers: { Host: new URL(configOverride.beaconOrigin).host, ...headers } }, res => {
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
  call.port = port;
  return call;
}

test('broker publishes path-issuer OAuth discovery and requires a trusted Host', async t => {
  const call = await setup(t);
  const response = await call('/.well-known/oauth-authorization-server/mcp-auth');
  assert.equal(response.status, 200);
  const metadata = response.json();
  assert.equal(metadata.issuer, cfg.issuer);
  assert.ok(metadata.scopes_supported.includes('beacon:read'));
  assert.ok(!metadata.scopes_supported.includes('beacon:atlas:read'));
  assert.ok(!metadata.scopes_supported.includes('beacon:alerts:write'));
  assert.ok(!metadata.dpop_signing_alg_values_supported);
  assert.ok(metadata.authorization_endpoint.startsWith(cfg.issuer + '/'));
  assert.ok(metadata.token_endpoint.startsWith(cfg.issuer + '/'));
  assert.ok(metadata.registration_endpoint);
  assert.ok(metadata.code_challenge_methods_supported.includes('S256'));
  assert.equal((await call('/mcp-auth/.well-known/oauth-authorization-server', {
    headers: { Host: 'wrong.example.org' },
  })).status, 403);
});

for (const mode of ['DCR', 'CIMD private_key_jwt', 'DCR personal', 'CIMD personal', 'DCR write', 'CIMD write', 'CIMD all write', 'DCR open write', 'CIMD open write', 'DCR loopback write']) test(mode + ': PKCE, consent, refresh across database restart and revocation through real provider', async t => {
  let revoked = false, linked = 0, personalReads = 0, mutations = [];
  let call;
  const integration = await prepareGateway(t, () => call.port);
  const cfg = integration ? {...defaultConfig, beaconOrigin: integration.origin, issuer: integration.origin + '/mcp-auth'} : defaultConfig;
  const combined = mode === 'CIMD all write';
  const open = mode.includes('open') || mode.includes('loopback');
  const loopback = mode.includes('loopback');
  const writing = mode.endsWith('write');
  const personal = writing || mode.endsWith('personal');
  let atlas = { revision: 1, range:'24h', limit:20, pins:[pin] };
  let channels = { email:{available:true,enabled:false,reason:''}, push:{available:true,enabled:false,hasDevice:false} };
  let rule;
  // Real Beacon HTTP adapter; the fetch implementation is a stateful,
  // deterministic upstream fixture. Check the exact native credential and
  // request method/path rather than accepting a generic account proxy.
  const native = new Beacon(cfg.beaconOrigin, async (url, opts) => {
    const target = new URL(url);
    assert.equal(target.origin, cfg.beaconOrigin);
    assert.equal(opts.headers.Authorization, 'Bearer ' + nativeToken);
    assert.equal(opts.headers.Cookie, undefined);
    assert.equal(opts.redirect, 'error');
    assert.equal(target.search, '');
    if (opts.method === 'GET') {
      personalReads++;
      if (target.pathname === '/api/v1/me/atlas') return Response.json(atlas);
      assert.equal(target.pathname, '/api/v1/me/alerts');
      return Response.json({channels,targets:atlas.pins.map(p => ({
        id:null,kind:p.kind,publicKey:p.publicKey,name:p.name,polled:true,available:['battery_low'],
        unavailable:{},unavailableCodes:{},rules:rule?[rule]:[],
      }))});
    }
    const body = opts.body === undefined ? undefined : JSON.parse(opts.body);
    mutations.push({method:opts.method,path:target.pathname,body});
    if (target.pathname === '/api/v1/me/atlas' && opts.method === 'PUT') {
      if (body.baseRevision !== atlas.revision) return Response.json({error:{code:'atlas_conflict'},current:atlas},{status:409});
      atlas = {...atlas,revision:atlas.revision+1,range:body.range,pins:body.pins};
      if (!atlas.pins.length) rule = undefined;
      return Response.json(atlas);
    }
    if (target.pathname === '/api/v1/me/alerts/channels' && opts.method === 'PUT') {
      for (const k of ['email','push']) if (Object.hasOwn(body,k)) channels[k].enabled = body[k];
      return Response.json(channels);
    }
    if (target.pathname === '/api/v1/me/alerts/rules' && opts.method === 'PUT') {
      if (!atlas.pins.some(p => p.publicKey === body.target.publicKey)) return Response.json({error:{code:'not_on_atlas'}},{status:409});
      rule = {id:ruleId,kind:body.kind,threshold:body.threshold??null,thresholdHigh:body.thresholdHigh??null,
        enabled:body.enabled,state:'ok',stateChangedAt:1,lastSentAt:null};
      return Response.json(rule);
    }
    assert.equal(opts.method,'DELETE');
    assert.equal(target.pathname,'/api/v1/me/alerts/rules/'+ruleId);
    if (!rule) return new Response(null,{status:404});
    rule = undefined;
    return new Response(null,{status:204});
  });
  const beacon = {
    async user(token, bearer) {
      return (bearer ? token === nativeToken && !revoked : token === 'browser') ? user : undefined;
    },
    personalRead: (token, operation) => native.personalRead(token, operation),
    personalWrite: (token, mutation) => native.personalWrite(token, mutation),
    async link(token, expected) {
      assert.equal(token, 'browser');
      assert.equal(expected, user);
      linked++;
      return { subject: user, token: nativeToken, expires: Date.now() + 3600000 };
    },
  };
  const directory = await mkdtemp(join(tmpdir(), 'beacon-oauth-restart-'));
  const opts = { directory, key: randomBytes(32).toString('base64url'), issuer: cfg.issuer, resource: cfg.resource };
  const isCimd = mode.startsWith('CIMD');
  const scope = combined ? 'beacon:read beacon:atlas:read beacon:alerts:read beacon:atlas:write beacon:alerts:write' :
    personal ? 'beacon:read ' + (isCimd ? 'beacon:alerts:read' : 'beacon:atlas:read') +
    (writing ? (isCimd ? ' beacon:alerts:write' : ' beacon:atlas:write') : '') : 'beacon:read';
  const operation = isCimd ? 'alerts' : 'atlas';
  const otherOperation = isCimd ? 'atlas' : 'alerts';
  const clientMetadata = 'https://client.example.org/client.json';
  const keysUrl = 'https://client.example.org/jwks.json';
  const redirectUri = loopback ? 'http://127.0.0.1:49152/callback' : open ? 'https://arbitrary-agent.example.org/callback' : 'https://client.example.org/callback';
  const registeredRedirect = loopback ? 'http://127.0.0.1:49151/callback' : redirectUri;
  const pair = generateKeyPairSync('rsa', { modulusLength: 2048 });
  const publicJwk = { ...pair.publicKey.export({ format: 'jwk' }), kid: 'test-key', use: 'sig', alg: 'RS256' };
  const effective = { ...cfg, personal, personalWrite: personal };
  const remote = async url => {
    if (url === keysUrl) return Response.json({ keys: [publicJwk] });
    assert.equal(url, clientMetadata);
    // Mirrors the current ChatGPT CIMD shape, including an unsupported grant
    // type that the provider must filter instead of advertising as available.
    return Response.json({ client_id: clientMetadata, redirect_uris: [redirectUri],
      // Draft-03 must select private_key_jwt even when the singular field
      // and the first advertised alternative prefer none.
      token_endpoint_auth_method: 'none', token_endpoint_auth_methods_supported: ['none','private_key_jwt'],
      token_endpoint_auth_signing_alg: 'RS256', jwks_uri: keysUrl, client_name: 'Offline CIMD',
      grant_types: ['authorization_code','refresh_token','urn:ietf:params:oauth:grant-type:jwt-bearer'], response_types: ['code'] });
  };
  let database = await openDatabase(opts);
  call = await setup(t, beacon, database, effective, remote);
  const gateway = await integration?.start(effective);
  t.after(async () => { await call.close(); await database.close(); await rm(directory, { recursive: true, force: true }); });
  const metadata = (await call('/.well-known/oauth-authorization-server/mcp-auth')).json();
  const advertised = ['beacon:read', ...(personal ? ['beacon:atlas:read','beacon:alerts:read','beacon:atlas:write','beacon:alerts:write'] : [])];
  assert.deepEqual(new Set(metadata.scopes_supported.filter(scope => scope.startsWith('beacon:'))), new Set(advertised));
  const path = url => new URL(url).pathname + new URL(url).search;
  let client = clientMetadata;
  if (!isCimd) {
  const registration = await call(path(metadata.registration_endpoint), {
    method: 'POST', headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ redirect_uris: [registeredRedirect], grant_types: ['authorization_code', 'refresh_token'],
      response_types: ['code'], token_endpoint_auth_method: 'none', client_name: 'Offline test' }),
  });
  assert.equal(registration.status, 201, registration.text);
  client = registration.json().client_id;
  const unsafe = await call(path(metadata.registration_endpoint), {
    method: 'POST', headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ redirect_uris: [redirectUri], grant_types: ['authorization_code'],
      response_types: ['code'], token_endpoint_auth_method: 'none',
      sector_identifier_uri: 'https://127.0.0.1/internal' }),
  });
  assert.ok(unsafe.status >= 400, 'remote registration metadata must be rejected');
  } else {
    assert.equal(metadata.client_id_metadata_document_supported, true);
    assert.ok(metadata.registration_endpoint);
  }
  const verifier = randomBytes(32).toString('base64url');
  const challenge = createHash('sha256').update(verifier).digest('base64url');
  const state = randomBytes(24).toString('base64url');
  const authorization = new URL(metadata.authorization_endpoint);
  authorization.search = new URLSearchParams({ client_id: client, redirect_uri: redirectUri,
    response_type: 'code', scope, resource: cfg.resource, state,
    code_challenge: challenge, code_challenge_method: 'S256' });
  if (open) {
    // The provider must reject both an unregistered destination and missing PKCE.
    const noPkce = new URL(authorization);
    noPkce.searchParams.delete('code_challenge');
    noPkce.searchParams.delete('code_challenge_method');
    const missing = await call(path(noPkce));
    assert.ok(missing.status >= 400 || new URL(missing.headers.location,redirectUri).searchParams.has('error'),missing.text);
    const bad = new URL(authorization);
    bad.searchParams.set('redirect_uri', loopback ? 'http://127.0.0.1:49152/other' : 'https://wrong-agent.example.org/callback');
    const denied = await call(path(bad));
    assert.ok(denied.status >= 400, denied.text);
    assert.equal(denied.headers.location,undefined,'must not redirect to an unregistered callback');
  }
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
      if (isCimd) assert.match(reply.text, /Client metadata host: client\.example\.org/);
      else assert.match(reply.text,/Unverified dynamically registered client/);
      const crossOrigin = await browser(next, { method: 'POST', headers: {
        Origin: 'https://evil.example.org', 'Content-Type': 'application/x-www-form-urlencoded',
      }, body: 'decision=allow' });
      assert.equal(crossOrigin.status, 403);
      const isConsent = reply.text.includes('Authorize Beacon MCP');
      if (personal && isConsent) {
        assert.match(reply.text, isCimd ? /Read your personal alert rules/ : /Read your personal Atlas/);
        if (combined) {
          assert.match(reply.text, /Read your personal Atlas/);
          assert.match(reply.text, /Change or remove your Atlas/);
          assert.match(reply.text, /Create, change or delete alert rules/);
        } else assert.doesNotMatch(reply.text, isCimd ? /Read your personal Atlas/ : /Read your personal alert rules/);
        const writeLabel = isCimd ? /Create, change or delete alert rules/ : /Change or remove your Atlas/;
        if (writing) assert.match(reply.text, writeLabel);
        else assert.doesNotMatch(reply.text, writeLabel);
      }
      reply = await browser(next, { method: 'POST', headers: {
        Origin: cfg.beaconOrigin, 'Content-Type': 'application/x-www-form-urlencoded',
      }, body: 'decision=allow' });
      if (isConsent) {
        const duplicate = await browser(next, { method: 'POST', headers: {
          Origin: cfg.beaconOrigin, 'Content-Type': 'application/x-www-form-urlencoded',
        }, body: 'decision=allow' });
        assert.ok(duplicate.status >= 400, duplicate.text);
        assert.equal(linked, 1);
      }
    }
    assert.ok([302,303].includes(reply.status), 'Unexpected OAuth response: ' + reply.status + ' ' + reply.text);
    next = new URL(reply.headers.location, next).href;
    if (next.startsWith(redirectUri)) {
      const result = new URL(next);
      assert.equal(result.searchParams.get('state'), state);
      if (metadata.authorization_response_iss_parameter_supported) assert.equal(result.searchParams.get('iss'), cfg.issuer);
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
  const credentials = () => {
    if (!isCimd) return {};
    const now = Math.floor(Date.now()/1000);
    const encode = v => Buffer.from(JSON.stringify(v)).toString('base64url');
    const input = encode({ alg: 'RS256', kid: 'test-key' }) + '.' + encode({ iss: client, sub: client,
      aud: metadata.token_endpoint, iat: now, exp: now + 60, jti: randomBytes(24).toString('base64url') });
    return { client_assertion_type: 'urn:ietf:params:oauth:client-assertion-type:jwt-bearer',
      client_assertion: input + '.' + sign('RSA-SHA256', Buffer.from(input), pair.privateKey).toString('base64url') };
  };
  const codeRequest = { grant_type: 'authorization_code', client_id: client, code,
    redirect_uri: redirectUri, code_verifier: verifier, resource: cfg.resource };
  if (isCimd) {
    const unsigned = await form(metadata.token_endpoint, codeRequest);
    assert.ok(unsigned.status >= 400, 'CIMD must not downgrade to none');
  }
  const exchange = await form(metadata.token_endpoint, { ...codeRequest, ...credentials() });
  assert.equal(exchange.status, 200, exchange.text);
  const tokens = exchange.json();
  assert.ok(tokens.access_token && tokens.refresh_token);
  const introspect = token => form(metadata.introspection_endpoint, { token, token_type_hint: 'access_token' }, true);
  const active = (await introspect(tokens.access_token)).json();
  assert.equal(active.active, true);
  assert.equal(active.sub, user);
  assert.equal(active.iss, cfg.issuer);
  assert.deepEqual([active.aud].flat(), [cfg.resource]);
  assert.deepEqual(new Set(active.scope.split(' ')), new Set(scope.split(' ')));
  const delegated = (token, operation, extra = {}, authorized = true) => call('/mcp-auth/delegated', {
    method: 'POST', headers: { 'Content-Type': 'application/json',
      ...(authorized ? { Authorization: 'Basic ' + Buffer.from(cfg.clientId + ':' + cfg.secret).toString('base64') } : {}) },
    body: JSON.stringify({ token, operation, ...extra }),
  });
  const atlasArgs = { confirm: true, baseRevision: 1, range: '24h', pins: [pin] };
  const alertArgs = { confirm: true, email: false };
  const writeOperation = isCimd ? 'alert_channels' : 'atlas_replace';
  const writeArgs = isCimd ? alertArgs : atlasArgs;
  if (personal) {
    assert.equal((await delegated(tokens.access_token, operation, {}, false)).status, 401);
    if (!combined) assert.equal((await delegated(tokens.access_token, otherOperation)).status, 403);
    assert.equal((await delegated(tokens.refresh_token, operation)).status, 401);
    assert.equal((await delegated('dedicated', operation)).status, 401);
    assert.equal((await delegated(tokens.access_token, operation, { userId: user })).status, 400);
    assert.equal((await delegated(tokens.access_token, '../me')).status, 400);
    assert.equal(personalReads, 0);
    const result = await delegated(tokens.access_token, operation);
    assert.equal(result.status, 200);
    if (isCimd) assert.equal(result.json().data.targets[0].publicKey, radioKey);
    else assert.equal(result.json().data.revision, 1);
    assert.equal(personalReads, 1);
    const mutate = (op, args, token = tokens.access_token) => delegated(token, op, { arguments: args });
    assert.equal((await mutate(writeOperation, { ...writeArgs, confirm: false })).status, 400);
    assert.equal((await mutate(writeOperation, { ...writeArgs, userId: user })).status, 400);
    assert.equal((await mutate(writeOperation, writeArgs, tokens.refresh_token)).status, 401);
    if (!combined) assert.equal((await mutate(isCimd ? 'atlas_replace' : 'alert_channels', isCimd ? atlasArgs : alertArgs)).status, 403);
    assert.equal(mutations.length, 0);
    const updated = await mutate(writeOperation, writeArgs);
    assert.equal(updated.status, writing ? 200 : 403);
    if (writing) {
      assert.equal(updated.json().data.applied, true);
      assert.equal(mutations.length, 1);
      if (isCimd) {
        const rule = { confirm:true, target:{kind:'node',publicKey:'a'.repeat(64)},kind:'battery_low',threshold:3500,enabled:true };
        assert.equal((await mutate('alert_upsert', {...rule,threshold:3})).status, 400);
        assert.equal((await mutate('alert_upsert', rule)).status, 200);
        assert.equal((await mutate('alert_delete', {confirm:true,id:ruleId})).status, 200);
        assert.equal(mutations.length, 3);
      } else {
        const conflict = await mutate('atlas_replace', {...atlasArgs,baseRevision:0});
        assert.equal(conflict.status,409);
        assert.equal(conflict.json().error,'atlas_conflict');
        // A stale revision and an unacknowledged removal must not dispatch.
        assert.equal(mutations.length,1);
        const remove = {...atlasArgs,baseRevision:atlas.revision,pins:[]};
        const denied = await mutate('atlas_replace',remove);
        assert.equal(denied.status,412);
        assert.equal(denied.json().error,'atlas_removals_mismatch');
        assert.equal(mutations.length,1);
        assert.equal((await mutate('atlas_replace',{...remove,removePins:['node:'+radioKey]})).status,200);
        assert.deepEqual(atlas.pins,[]);
        assert.equal((await mutate('atlas_replace',{...atlasArgs,baseRevision:atlas.revision})).status,200);
        assert.deepEqual(atlas.pins,[pin]);
        assert.equal(mutations.length,3);
      }
    } else assert.equal(mutations.length, 0);
  } else {
    assert.equal((await delegated(tokens.access_token, 'atlas')).status, 404);
  }
  assert.equal((await introspect(tokens.refresh_token)).json().active, false);
  assert.ok(!JSON.stringify(active).includes(nativeToken));
  const readTool = isCimd ? 'beacon_alerts' : 'beacon_atlas';
  const otherTool = isCimd ? 'beacon_atlas' : 'beacon_alerts';
  const allowedTools = combined ? ['beacon_atlas','beacon_alerts','beacon_atlas_replace','beacon_alert_upsert','beacon_alert_delete','beacon_alert_channels'] :
    personal ? [readTool, ...(writing ? (isCimd ?
    ['beacon_alert_upsert','beacon_alert_delete','beacon_alert_channels'] : ['beacon_atlas_replace']) : [])] : [];
  if (gateway) {
    await gateway.search(undefined,401);
    await gateway.search('not-an-issued-token',401);
    await gateway.search(nativeToken,401);
    await gateway.search(tokens.refresh_token,401);
    await gateway.search(tokens.access_token);
    await gateway.tools(tokens.access_token,allowedTools);
    const before = mutations.length;
    if (!combined) await gateway.callTool(tokens.access_token,otherTool,{},'any');
    if (!personal) await gateway.callTool(tokens.access_token,readTool,{},'any');
    if (personal) {
      const current = await gateway.callTool(tokens.access_token,readTool);
      assert.deepEqual(current,isCimd ? {channels,targets:atlas.pins.map(p=>({id:null,kind:p.kind,publicKey:p.publicKey,name:p.name,
        polled:true,available:['battery_low'],unavailable:{},unavailableCodes:{},rules:rule?[rule]:[]}))} : atlas);
      if (!writing) {
        await gateway.callTool(tokens.access_token,isCimd?'beacon_alert_channels':'beacon_atlas_replace',writeArgs,'INSUFFICIENT_SCOPE');
      } else if (isCimd) {
        await gateway.callTool(tokens.access_token,'beacon_alert_channels',{confirm:true,email:true});
        assert.equal((await gateway.callTool(tokens.access_token,readTool)).channels.email.enabled,true);
        const args = {confirm:true,target:{kind:'node',publicKey:radioKey},kind:'battery_low',threshold:3500,enabled:true};
        await gateway.callTool(tokens.access_token,'beacon_alert_upsert',args);
        assert.equal((await gateway.callTool(tokens.access_token,readTool)).targets[0].rules[0].threshold,3500);
        await gateway.callTool(tokens.access_token,'beacon_alert_delete',{confirm:true,id:ruleId});
        assert.deepEqual((await gateway.callTool(tokens.access_token,readTool)).targets[0].rules,[]);
        assert.equal(mutations.length,before+3);
        if (combined) {
          // Same actual OAuth grant, same user, both API families.
          const currentAtlas = await gateway.callTool(tokens.access_token,'beacon_atlas');
          assert.deepEqual(currentAtlas.pins,[pin]);
          const replace = {confirm:true,baseRevision:currentAtlas.revision,range:'7d',pins:[{...pin,name:'Renamed fixture'}]};
          await gateway.callTool(tokens.access_token,'beacon_atlas_replace',replace);
          const updatedAtlas = await gateway.callTool(tokens.access_token,'beacon_atlas');
          assert.equal(updatedAtlas.revision,currentAtlas.revision+1);
          assert.equal(updatedAtlas.pins[0].name,'Renamed fixture');
          assert.equal((await gateway.callTool(tokens.access_token,'beacon_alerts')).targets[0].name,'Renamed fixture');
          await gateway.callTool(tokens.access_token,'beacon_atlas_replace',replace,'CONFLICT');
          await gateway.callTool(tokens.access_token,'beacon_atlas_replace',
            {...replace,baseRevision:updatedAtlas.revision,pins:[]},'ATLAS_REMOVAL_MISMATCH');
          assert.equal((await gateway.callTool(tokens.access_token,'beacon_atlas')).pins[0].name,'Renamed fixture');
          assert.equal(mutations.length,before+4);
        }
      } else {
        const args = {confirm:true,baseRevision:current.revision,range:'7d',pins:[pin]};
        await gateway.callTool(tokens.access_token,'beacon_atlas_replace',args);
        const nextAtlas = await gateway.callTool(tokens.access_token,readTool);
        assert.equal(nextAtlas.revision,current.revision+1);
        assert.deepEqual(nextAtlas.pins,[pin]);
        await gateway.callTool(tokens.access_token,'beacon_atlas_replace',args,'CONFLICT');
        assert.equal((await gateway.callTool(tokens.access_token,readTool)).revision,nextAtlas.revision);
        assert.equal(mutations.length,before+1);
      }
    }
    if (!writing) assert.equal(mutations.length,before);
  }
  await call.close();
  if (gateway) {
    await gateway.ready(503);
    await gateway.search(tokens.access_token,503);
  }
  await database.close();
  database = await openDatabase(opts);
  call = await setup(t, beacon, database, effective, remote);
  assert.equal((await introspect(tokens.access_token)).json().active, true);
  if (gateway) {
    await gateway.ready(200);
    await gateway.search(tokens.access_token);
    await gateway.tools(tokens.access_token,allowedTools);
    if (personal) await gateway.callTool(tokens.access_token,readTool);
  }
  const refresh = await form(metadata.token_endpoint, { grant_type: 'refresh_token',
    client_id: client, refresh_token: tokens.refresh_token, resource: cfg.resource, ...credentials() });
  assert.equal(refresh.status, 200, refresh.text);
  const rotated = refresh.json();
  assert.ok(rotated.access_token && rotated.refresh_token);
  if (gateway) {
    await gateway.search(rotated.access_token);
    await gateway.tools(rotated.access_token,allowedTools);
    if (personal) await gateway.callTool(rotated.access_token,readTool);
    if (combined) {
      assert.equal((await gateway.callTool(rotated.access_token,'beacon_atlas')).pins[0].name,'Renamed fixture');
      assert.equal((await gateway.callTool(rotated.access_token,'beacon_alerts')).channels.email.enabled,true);
    }
  }
  const stream = gateway && mode === 'CIMD private_key_jwt' ? await gateway.listen(rotated.access_token) : undefined;
  const readsBeforeRevocation = personalReads;
  if (isCimd) {
    // Verify actual RFC 7009 revocation, not only an upstream mock returning 401.
    const result = await form(metadata.revocation_endpoint, { token: rotated.access_token,
      token_type_hint: 'access_token', client_id: client, ...credentials() });
    assert.equal(result.status, 200, result.text);
  } else {
    revoked = true;
  }
  assert.equal((await introspect(rotated.access_token)).json().active, false);
  if (gateway) {
    await gateway.search(rotated.access_token,401);
    await gateway.search(rotated.refresh_token,401);
  }
  if (stream) await stream.expectClosed();
  if (personal) {
    assert.equal((await delegated(rotated.access_token, operation)).status, 401);
    const before = mutations.length;
    // A read-only token is rejected at the scope gate even if its native
    // session was revoked. Neither rejection dispatches a mutation.
    const rejected = await delegated(rotated.access_token, writeOperation, { arguments: writeArgs });
    assert.equal(rejected.status, !isCimd && !writing ? 403 : 401);
    assert.equal(mutations.length,before);
    assert.equal(personalReads, readsBeforeRevocation);
  }
  const blocked = await form(metadata.token_endpoint, { grant_type: 'refresh_token',
    client_id: client, refresh_token: rotated.refresh_token, resource: cfg.resource, ...credentials() });
  assert.notEqual(blocked.status, 200);
  if (mode === 'DCR personal') {
    // All delegated attempts, including bad credentials, share one bounded
    // route bucket. Spoofed forwarding headers cannot reset that budget.
    let limited = false;
    for (let i = 0; i <= 240; i++) {
      const response = await call('/mcp-auth/delegated', {
        method: 'POST', headers: { 'X-Forwarded-For': '192.0.2.' + (i % 250 + 1) },
      });
      if (response.status === 429) {
        assert.ok(response.headers['retry-after']);
        assert.equal(response.headers['cache-control'], 'no-store');
        limited = true;
        break;
      }
      assert.equal(response.status, 401);
    }
    assert.ok(limited, 'delegated requests must have an independent rate limit');
    assert.equal((await delegated(rotated.access_token, operation)).status, 429);
    assert.equal(personalReads, readsBeforeRevocation);
  }
});

test('automatic CIMD discovery rejects unsafe identities and shared-secret methods', async t => {
  const id = 'https://client.example.org/client.json';
  const callback = 'https://client.example.org/callback';
  const sharedSecretId = 'https://client.example.org/shared-secret.json';
  let fetches = 0;
  const call = await setup(t, undefined, undefined, cfg, async (url, options) => {
    assert.ok([id,sharedSecretId].includes(url));
    assert.equal(options.redirect, 'error');
    fetches++;
    return Response.json({ client_id: url, client_name: 'Allowed CIMD',
      redirect_uris: [callback], grant_types: ['authorization_code','refresh_token'],
      response_types: ['code'], ...(url === sharedSecretId
        ? { token_endpoint_auth_methods_supported: ['none','client_secret_basic'] }
        : {}) });
  });
  const metadata = (await call('/.well-known/oauth-authorization-server/mcp-auth')).json();
  assert.equal(metadata.client_id_metadata_document_supported, true);
  assert.ok(metadata.registration_endpoint);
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
  const sharedSecret = await call(auth + '?' + query(sharedSecretId));
  assert.ok(sharedSecret.status >= 400, sharedSecret.text);
  assert.equal(sharedSecret.headers.location, undefined, 'invalid metadata must not redirect');
  assert.ok(fetches >= 2);
});

test('automatic registration needs no client configuration', async t => {
  const call = await setup(t);
  const metadata = (await call('/.well-known/oauth-authorization-server/mcp-auth')).json();
  assert.ok(metadata.registration_endpoint);
  assert.equal(metadata.client_id_metadata_document_supported,true);
  const verifier = randomBytes(32).toString('base64url');
  for (const id of ['https://client.example.org/', cfg.issuer, cfg.resource + '/', 'https://127.0.0.1/private']) {
    const params = new URLSearchParams({ client_id:id, redirect_uri:'https://client.example.org/callback',
      response_type:'code', scope:'beacon:read', resource:cfg.resource, state:'test',
      code_challenge_method:'S256', code_challenge:createHash('sha256').update(verifier).digest('base64url') });
    const denied = await call(new URL(metadata.authorization_endpoint).pathname+'?'+params);
    assert.ok(denied.status >= 400, denied.text);
    assert.equal(denied.headers.location,undefined);
  }
});
