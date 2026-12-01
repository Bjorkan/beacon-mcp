import test from 'node:test';
import assert from 'node:assert/strict';
import { clientPolicy, validRegistration, metadataFetcher, safeRedirect, publicAddress, pinnedTarget, interactionRedirect, normalizeNative, isCimdId } from './client-policy.mjs';

test('registration is explicitly configured, callback-bound and blocks remote keys in DCR', () => {
  assert.equal(clientPolicy({}).mode, 'open');
  assert.equal(clientPolicy({}).cimd,true);
  const p = clientPolicy({ BROKER_DCR_MODE: 'restricted', BROKER_ALLOWED_CALLBACKS: 'https://client.example.org/cb' });
  const good = { redirect_uris: ['https://client.example.org/cb'], token_endpoint_auth_method: 'none' };
  assert.equal(validRegistration(good, p), true);
  assert.equal(validRegistration({ ...good, redirect_uris: ['https://client.example.org/other'] }, p), false);
  assert.equal(validRegistration({ ...good, jwks_uri: 'https://client.example.org/keys' }, p), false);
  assert.throws(() => clientPolicy({ BROKER_DCR_MODE: 'protected', BROKER_ALLOWED_CALLBACKS: 'https://client.example.org/cb' }), /initial access token/);
});

test('metadata fetch refuses unlisted URLs and bounds the response body', async () => {
  const url = 'https://client.example.org/client.json';
  const p = clientPolicy({ BROKER_CIMD_URLS: url, BROKER_ALLOWED_CALLBACKS: 'https://client.example.org/cb' });
  let calls = 0;
  const f = metadataFetcher(p, async () => { calls++; return new Response('x'.repeat(32769)); });
  await assert.rejects(f('https://client.example.org/other', { method: 'GET' }), /allowlisted/);
  assert.equal(calls, 0);
  await assert.rejects(f(url, { method: 'GET' }), /too large/);
  assert.equal(calls, 1);
});

test('open policy accepts arbitrary registered HTTPS and native loopback callbacks, not arbitrary redirects', () => {
  const p = clientPolicy({});
  const good = uri => ({redirect_uris:[uri],token_endpoint_auth_method:'none'});
  for (const uri of ['https://new-agent.example.org/cb','http://127.0.0.1:49152/cb','http://[::1]:49153/cb','http://localhost:49154/cb']) {
    assert.equal(validRegistration(good(uri),p),true);
  }
  for (const uri of ['http://remote.example.org/cb','javascript:alert(1)','https://user:pass@example.org/cb',
    'https://example.org/cb#fragment','https://example.org/cb?code=wrong','http://127.0.0.2:49152/cb']) {
    assert.equal(safeRedirect(uri),false);
  }
  assert.equal(normalizeNative(good('http://127.0.0.1:49152/cb')).application_type,'native');
  assert.equal(normalizeNative(good('https://agent.example.org/cb')).application_type,undefined);
  assert.equal(interactionRedirect({applicationType:'web',redirectUriAllowed:()=>false},'https://agent.example.org/cb',p),false);
  assert.equal(isCimdId('https://new-agent.example.org/client.json',p),true);
  assert.equal(isCimdId('https://new-agent.example.org/',p),false);
  assert.throws(()=>clientPolicy({BROKER_CLIENT_POLICY:'open',BROKER_ALLOWED_CALLBACKS:'https://old.example.org/cb'}),/Remove allowlists/);
});

test('outbound metadata addresses fail closed before any network transport', async () => {
  for (const ip of ['0.0.0.0','10.1.2.3','100.64.1.2','127.0.0.1','169.254.169.254','172.16.0.1',
    '192.168.1.1','192.0.2.1','198.18.0.1','198.51.100.1','203.0.113.1','224.0.0.1','255.255.255.255',
    '::','::1','::ffff:8.8.8.8','64:ff9b::a00:1','fc00::1','fe80::1','ff00::1','2001:db8::1','2002:a00:1::1','3fff::1']) {
    assert.equal(publicAddress(ip),false,ip);
  }
  assert.equal(publicAddress('8.8.8.8'),true);
  assert.equal(publicAddress('2606:4700:4700::1111'),true);
  await assert.rejects(pinnedTarget('mixed.example.org',async()=>['8.8.8.8','10.0.0.1']),/not public/);
  await assert.rejects(pinnedTarget('empty.example.org',async()=>[]),/not public/);
  assert.deepEqual(await pinnedTarget('public.example.org',async()=>['8.8.8.8']),{address:'8.8.8.8',family:4});
  const policy = {...clientPolicy({}),blockedOrigins:new Set(['https://beacon.example.org'])};
  let calls = 0;
  const f = metadataFetcher(policy,async (_url,opts)=>{
    calls++;
    assert.equal(opts.redirect,'error');
    assert.equal(opts.headers.Authorization,undefined);
    return Response.json({});
  });
  for (const url of ['https://127.0.0.1/a','https://[::1]/a','https://localhost/a','https://foo.internal/a',
    'http://remote.example.org/a','https://remote.example.org:8443/a','https://beacon.example.org/a',
    'https://user:pass@remote.example.org/a','https://169.254.169.254/a']) {
    await assert.rejects(f(url,{method:'GET'}),/unsafe/);
  }
  assert.equal(calls,0);
  assert.equal((await f('https://arbitrary.example.org/client.json',{method:'GET',headers:{Authorization:'secret'}})).status,200);
  assert.equal(calls,1);
});
