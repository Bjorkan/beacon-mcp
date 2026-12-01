import test from 'node:test';
import assert from 'node:assert/strict';
import { EventEmitter } from 'node:events';
import { validRegistration, metadataFetcher, safeRedirect, publicAddress, pinnedTarget, publicHttps, interactionRedirect, normalizeNative, isCimdId } from './client-policy.mjs';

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

test('metadata transport pins the checked address, verifies TLS and never follows redirects', async () => {
  const raw = 'https://agent.example.org/client.json';
  let resolves = 0, dials = 0;
  let status = 200, encoding, payload = '{}';
  const dns = async host => {
    assert.equal(host,'agent.example.org');
    resolves++;
    return ['8.8.8.8'];
  };
  const dial = (url, opts, callback) => {
    dials++;
    assert.equal(url.href,raw);
    assert.equal(opts.servername,'agent.example.org');
    assert.equal(opts.rejectUnauthorized,true);
    assert.equal(opts.agent,false);
    assert.equal(opts.autoSelectFamily,false);
    assert.equal(opts.family,4);
    assert.equal(opts.method,'GET');
    assert.deepEqual(opts.headers,{Accept:'application/json','Accept-Encoding':'identity'});
    // The TLS transport's lookup must not resolve the hostname a second time.
    opts.lookup('agent.example.org',{},(err,address,family)=>{
      assert.equal(err,null); assert.equal(address,'8.8.8.8'); assert.equal(family,4);
    });
    opts.lookup('agent.example.org',{all:true},(err,addresses)=>{
      assert.equal(err,null); assert.deepEqual(addresses,[{address:'8.8.8.8',family:4}]);
    });
    const req = new EventEmitter();
    req.end = () => {
      const res = new EventEmitter();
      res.statusCode=status;
      res.headers={'content-type':'application/json', location:'https://127.0.0.1/private',
        ...(encoding?{'content-encoding':encoding}:{})};
      res.destroy=()=>{};
      callback(res);
      if (status===200 && !encoding) {
        res.emit('data',Buffer.from(payload));
        res.emit('end');
      }
    };
    return req;
  };
  const run = () => publicHttps(raw,{signal:AbortSignal.timeout(1000)},dns,dial);
  assert.deepEqual(await (await run()).json(),{});
  assert.equal(resolves,1); assert.equal(dials,1);
  status=302;
  await assert.rejects(run(),/unavailable/);
  assert.equal(resolves,2); assert.equal(dials,2);
  status=200; encoding='gzip';
  await assert.rejects(run(),/unavailable/);
  encoding=undefined; payload='x'.repeat(32769);
  await assert.rejects(run(),/too large/);
  assert.equal(dials,4);
  await assert.rejects(publicHttps(raw,{signal:AbortSignal.timeout(1000)},
    async()=>['8.8.8.8','127.0.0.1'],dial),/not public/);
  assert.equal(dials,4);
  const controller = new AbortController();
  controller.abort();
  await assert.rejects(publicHttps(raw,{signal:controller.signal},dns,dial),/abort/i);
  assert.equal(dials,4);
});

test('metadata retrieval enforces a global concurrent and per-minute budget', async () => {
  const releases=[];
  const fetcher=metadataFetcher({},async()=>new Promise(resolve=>releases.push(resolve)));
  const request = i => fetcher('https://agent.example.org/client'+i+'.json',{method:'GET'});
  const running=Array.from({length:8},(_,i)=>request(i));
  await assert.rejects(request(8),/budget exhausted/);
  assert.equal(releases.length,8);
  for (const resolve of releases) resolve(Response.json({}));
  await Promise.all(running);
  const next=request(9);
  releases.at(-1)(Response.json({}));
  await next;
  let calls=0;
  const rate=metadataFetcher({},async()=>{calls++;return Response.json({});});
  for(let i=0;i<120;i++) await rate('https://agent.example.org/client.json',{method:'GET'});
  await assert.rejects(rate('https://other.example.org/client.json',{method:'GET'}),/budget exhausted/);
  assert.equal(calls,120);
});
