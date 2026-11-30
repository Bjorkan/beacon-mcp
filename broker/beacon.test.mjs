import test from 'node:test';
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { Beacon, Vault, browserSession } from './beacon.mjs';

const user = '123e4567-e89b-42d3-a456-426614174000';
const other = '123e4567-e89b-42d3-a456-426614174001';
const origin = 'https://beacon.example.org';
test('only a single Beacon session cookie is extracted', () => {
  assert.equal(browserSession('unrelated=secret; beacon_session=abc'), 'abc');
  assert.equal(browserSession('beacon_session=abc; beacon_session=def'), undefined);
  assert.equal(browserSession('beacon_session=a%20b'), undefined);
});
test('dedicated PKCE session is isolated from the browser cookie and revocable', async () => {
  let challenge, revoked = false;
  const beacon = new Beacon(origin, async (url, opts) => {
    assert.equal(opts.redirect, 'error');
    const path = new URL(url).pathname;
    const body = opts.body && JSON.parse(opts.body);
    if (path.endsWith('/me/sessions')) return Response.json({ sessions: [] });
    if (path.endsWith('/app/code')) {
      assert.equal(opts.headers.Cookie, 'beacon_session=browser');
      assert.equal(opts.headers['X-Beacon-CSRF'], '1');
      challenge = body.codeChallenge;
      return Response.json({ code: 'code', redirectUri: 'meshcorebeacon://auth' });
    }
    if (path.endsWith('/app/token')) {
      assert.equal(opts.headers.Cookie, undefined);
      assert.equal(createHash('sha256').update(body.codeVerifier).digest('base64url'), challenge);
      return Response.json({ token: 'dedicated', user: { id: user }, expiresAt: Date.now() + 60000 });
    }
    assert.equal(opts.headers.Authorization, 'Bearer dedicated');
    return revoked ? new Response(null, { status: 401 }) : Response.json({ user: { id: user } });
  });
  const linked = await beacon.link('browser', user);
  const vault = new Vault(beacon, 1);
  vault.put('grant', linked);
  assert.equal(vault.available(), false);
  assert.equal(await vault.valid('grant', other), false);
  assert.equal(await vault.valid('grant', user), true);
  revoked = true;
  assert.equal(await vault.valid('grant', user), false);
  assert.equal(await vault.valid('grant', user), false);
  assert.equal(vault.available(), true);
});
test('upstream outage is not interpreted as successful authentication', async () => {
  const beacon = new Beacon(origin, async () => new Response(null, { status: 503 }));
  await assert.rejects(beacon.user('token', true), /Beacon unavailable/);
});

test('does not request a new app session when Beacon has no free slots', async () => {
  const beacon = new Beacon(origin, async (url, opts) => {
    assert.equal(new URL(url).pathname, '/api/v1/me/sessions');
    assert.equal(opts.headers.Cookie, 'beacon_session=browser');
    return Response.json({ sessions: Array.from({ length: 10 }, () => ({ kind: 'app' })) });
  });
  assert.equal(await beacon.link('browser', user), undefined);
});
test('logout ends only the dedicated bearer session', async () => {
  const beacon = new Beacon(origin, async (url, opts) => {
    assert.equal(new URL(url).pathname, '/api/v1/auth/logout');
    assert.equal(opts.method, 'POST');
    assert.equal(opts.headers.Authorization, 'Bearer dedicated');
    assert.equal(opts.headers.Cookie, undefined);
    return new Response(null, { status: 204 });
  });
  assert.equal(await beacon.logout('dedicated'), true);
});

test('personal reads use only the fixed account routes and project pinned fields', async () => {
  const calls = [];
  const beacon = new Beacon(origin, async (url, opts) => {
    calls.push(new URL(url).pathname);
    assert.equal(opts.method, 'GET');
    assert.equal(opts.headers.Authorization, 'Bearer dedicated');
    assert.equal(opts.headers.Cookie, undefined);
    assert.equal(opts.redirect, 'error');
    if (url.endsWith('/me/atlas')) return Response.json({ revision: 2, range: '7d', limit: 20,
      token: 'unexpected', pins: [{ kind: 'node', name: 'Test', publicKey: 'a'.repeat(64), secret: 'unexpected' }] });
    return Response.json({ channels: { email: { available: false, enabled: false, reason: 'server_off', address: 'unexpected' },
      push: { available: true, enabled: true, hasDevice: true, pushToken: 'unexpected' } }, targets: [] });
  });
  const atlas = await beacon.personalRead('dedicated', 'atlas');
  assert.equal(atlas.pins[0].name, 'Test');
  assert.doesNotMatch(JSON.stringify(atlas), /unexpected/);
  const alerts = await beacon.personalRead('dedicated', 'alerts');
  assert.equal(alerts.channels.push.hasDevice, true);
  assert.doesNotMatch(JSON.stringify(alerts), /unexpected/);
  await assert.rejects(beacon.personalRead('dedicated', '../me'), /Invalid personal operation/);
  assert.deepEqual(calls, ['/api/v1/me/atlas', '/api/v1/me/alerts']);
});

test('personal mutations use only pinned methods and paths and do not retry', async () => {
  const calls = [];
  const beacon = new Beacon(origin, async (url, opts) => {
    calls.push([new URL(url).pathname, opts.method]);
    assert.equal(opts.headers.Authorization, 'Bearer dedicated');
    assert.equal(opts.headers.Cookie, undefined);
    assert.equal(opts.redirect,'error');
    if (url.endsWith('/me/atlas')) return new Response(null,{status:409});
    if (url.endsWith('/me/alerts/channels')) throw new Error('test outage');
    return new Response(null,{status:204});
  });
  assert.equal((await beacon.personalWrite('dedicated',{method:'PUT',path:'/me/atlas',body:{}})).error,'atlas_conflict');
  assert.equal((await beacon.personalWrite('dedicated',{method:'PUT',path:'/me/alerts/channels',body:{email:false}})).error,'write_outcome_unknown');
  assert.equal((await beacon.personalWrite('dedicated',{method:'DELETE',path:'/me/alerts/rules/'+user})).data.applied,true);
  await assert.rejects(beacon.personalWrite('dedicated',{method:'DELETE',path:'/me/devices'}),/Invalid personal operation/);
  assert.deepEqual(calls, [
    ['/api/v1/me/atlas','PUT'], ['/api/v1/me/alerts/channels','PUT'], ['/api/v1/me/alerts/rules/'+user,'DELETE'],
  ]);
});
