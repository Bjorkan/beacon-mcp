import test from 'node:test';
import assert from 'node:assert/strict';
import { validRegistration, metadataFetcher, safeRedirect, publicAddress, pinnedTarget, interactionRedirect, normalizeNative, isCimdId } from './client-policy.mjs';

test('DCR is callback-bound and blocks remote keys and request destinations', () => {
  const good = { redirect_uris: ['https://client.example.org/cb'], token_endpoint_auth_method: 'none' };
  assert.equal(validRegistration(good),true);
  assert.equal(validRegistration({...good,jwks_uri:'https://client.example.org/keys'}),false);
  assert.equal(validRegistration({...good,sector_identifier_uri:'https://client.example.org/sector'}),false);
  assert.equal(validRegistration({...good,grant_types:['client_credentials']}),false);
});
test('metadata fetch bounds the response body and rejects non-GET', async () => {
  let calls = 0;
  const f = metadataFetcher({}, async () => { calls++; return new Response('x'.repeat(32769)); });
  await assert.rejects(f('https://client.example.org/client.json',{method:'POST'}),/Unsafe/);
  assert.equal(calls,0);
  await assert.rejects(f('https://client.example.org/client.json',{method:'GET'}),/too large/);
  assert.equal(calls,1);
});
test('open policy accepts arbitrary registered HTTPS and native loopback callbacks, not arbitrary redirects', () => {
  const good = uri => ({redirect_uris:[uri],token_endpoint_auth_method:'none'});
  for (const uri of ['https://new-agent.example.org/cb','http://127.0.0.1:49152/cb','http://[::1]:49153/cb','http://localhost:49154/cb']) {
    assert.equal(validRegistration(good(uri)),true);
  }
  for (const uri of ['http://remote.example.org/cb','javascript:alert(1)','https://user:pass@example.org/cb',
    'https://example.org/cb#fragment','https://example.org/cb?code=wrong','http://127.0.0.2:49152/cb']) {
    assert.equal(safeRedirect(uri),false);
  }
  assert.equal(normalizeNative(good('http://127.0.0.1:49152/cb')).application_type,'native');
  assert.equal(normalizeNative(good('https://agent.example.org/cb')).application_type,undefined);
  assert.equal(interactionRedirect({applicationType:'web',redirectUriAllowed:()=>false},'https://agent.example.org/cb'),false);
  assert.equal(isCimdId('https://new-agent.example.org/client.json',{}),true);
  assert.equal(isCimdId('https://new-agent.example.org/',{}),false);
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
  const policy = {blockedOrigins:new Set(['https://beacon.example.org'])};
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
    await assert.rejects(f(url,{method:'GET'}),/Unsafe/);
  }
  assert.equal(calls,0);
  assert.equal((await f('https://arbitrary.example.org/client.json',{method:'GET',headers:{Authorization:'secret'}})).status,200);
  assert.equal(calls,1);
});
