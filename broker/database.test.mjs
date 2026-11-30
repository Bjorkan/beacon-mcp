import test from 'node:test';
import assert from 'node:assert/strict';
import { mkdtemp, rm, readdir, readFile } from 'node:fs/promises';
import { join } from 'node:path';
import { tmpdir } from 'node:os';
import { randomBytes } from 'node:crypto';
import { openDatabase } from './database.mjs';
import { DurableVault } from './durable-vault.mjs';

const user = '123e4567-e89b-42d3-a456-426614174000';
const other = '123e4567-e89b-42d3-a456-426614174001';
async function fixture(t) {
  const directory = await mkdtemp(join(tmpdir(), 'beacon-turso-'));
  t.after(() => rm(directory, { recursive: true, force: true }));
  return { directory, key: randomBytes(32).toString('base64url'),
    issuer: 'https://beacon.example.org/mcp-auth', resource: 'https://mcp.example.org' };
}

test('encrypted local database retains clients, tokens, cookies and signing key over restart', async t => {
  const opts = await fixture(t);
  const a = await openDatabase(opts);
  const key = a.cookieKey, kid = a.jwk.kid;
  const secret = 'unique-test-client-secret-should-not-be-on-disk';
  const token = 'unique-test-opaque-access-token-should-not-be-on-disk';
  await a.adapter('Client').upsert('client', { client_id: 'client', client_secret: secret });
  await a.promoteClient('client');
  await a.adapter('AccessToken').upsert(token, { jti: token, accountId: user, grantId: 'grant' }, 60);
  await a.adapter('Session').upsert('session', { uid: 'uid' }, 60);
  await a.close();
  for (const name of await readdir(opts.directory)) {
    const bytes = await readFile(join(opts.directory, name));
    assert.equal(bytes.includes(Buffer.from(secret)), false);
    assert.equal(bytes.includes(Buffer.from(token)), false);
    assert.equal(bytes.includes(Buffer.from(user)), false);
  }
  await assert.rejects(openDatabase({ ...opts, key: randomBytes(32).toString('base64url') }), /mismatch/);
  await assert.rejects(openDatabase({ ...opts, resource: 'https://wrong.example.org' }), /mismatch/);
  const b = await openDatabase(opts);
  try {
    assert.equal(b.cookieKey, key);
    assert.equal(b.jwk.kid, kid);
    assert.equal((await b.adapter('Client').find('client')).client_secret, secret);
    assert.equal((await b.adapter('AccessToken').find(token)).accountId, user);
    assert.equal((await b.adapter('Session').findByUid('uid')).uid, 'uid');
    await b.adapter('AccessToken').revokeByGrantId('grant');
    assert.equal(await b.adapter('AccessToken').find(token), undefined);
  } finally { await b.close(); }
});

test('transactional code consumption, model quota and expiration survive reopen', async t => {
  const opts = await fixture(t);
  let now = 100000;
  const a = await openDatabase({ ...opts, now: () => now, limits: { AuthorizationCode: 1 } });
  try {
    const codes = a.adapter('AuthorizationCode');
    await codes.upsert('code', { jti: 'code' }, 60);
    const outcomes = await Promise.allSettled([codes.consume('code'), codes.consume('code')]);
    assert.equal(outcomes.filter(x => x.status === 'fulfilled').length, 1);
    await assert.rejects(codes.upsert('two', {}, 60), /capacity/);
  } finally { await a.close(); }
  const b = await openDatabase({ ...opts, now: () => now, limits: { AuthorizationCode: 1 } });
  try {
    assert.ok((await b.adapter('AuthorizationCode').find('code')).consumed);
    await assert.rejects(b.adapter('AuthorizationCode').consume('code'), /consumed/);
    now += 60000;
    await b.adapter('AuthorizationCode').upsert('two', {}, 60);
    assert.equal(await b.adapter('AuthorizationCode').find('code'), undefined);
  } finally { await b.close(); }
});

test('durable Beacon credentials survive restart, remain isolated, and retry own session cleanup', async t => {
  const opts = await fixture(t);
  let now = 100000, attempts = 0;
  const beacon = {
    async user(token, bearer) { assert.equal(bearer, true); return token === 'dedicated' ? user : other; },
    async logout(token) { assert.equal(token, 'dedicated'); return ++attempts > 1; },
  };
  const a = await openDatabase({ ...opts, now: () => now });
  try {
    await a.adapter('Grant').upsert('grant', { accountId: user }, 300);
    const vault = new DurableVault(beacon, a, { now: () => now, ttl: 1000 });
    await vault.put('grant', { subject: user, token: 'dedicated', expires: now + 600000 });
    assert.equal(await vault.valid('grant', user), true);
    assert.equal(await vault.valid('grant', other), false);
  } finally { await a.close(); }
  const b = await openDatabase({ ...opts, now: () => now });
  try {
    const vault = new DurableVault(beacon, b, { now: () => now });
    assert.equal(await vault.valid('grant', user), true);
    now += 1000;
    assert.equal(await vault.valid('grant', user), false);
    await vault.cleanup();
    assert.equal(attempts, 1);
    assert.equal((await b.adapter('BeaconGrant').list()).length, 1);
    now += 60000;
    await vault.cleanup();
    assert.equal(attempts, 2);
    assert.equal((await b.adapter('BeaconGrant').list()).length, 0);
  } finally { await b.close(); }
});

test('exclusive data directory lock rejects a second process and releases on close', async t => {
  const opts = await fixture(t);
  const a = await openDatabase(opts);
  try { await assert.rejects(openDatabase(opts), /locked/); }
  finally { await a.close(); }
  const b = await openDatabase(opts);
  await b.close();
});

test('consumed refresh tokens have a separate quota and preserve replay detection', async t => {
  const opts = await fixture(t);
  const a = await openDatabase({ ...opts, limits: { RefreshToken: 1, RefreshReplay: 4 } });
  try {
    await a.adapter('Grant').upsert('g', { accountId: user }, 300);
    const refresh = a.adapter('RefreshToken');
    await refresh.upsert('old', { jti: 'old', grantId: 'g', accountId: user }, 300);
    await refresh.consume('old');
    await refresh.upsert('new', { jti: 'new', grantId: 'g', accountId: user }, 300);
    assert.ok((await refresh.find('old')).consumed);
    assert.equal((await refresh.find('old')).jti, 'old');
    assert.equal((await refresh.find('new')).consumed, undefined);
    await assert.rejects(refresh.consume('old'), /consumed/);
  } finally { await a.close(); }
});

test('consent claim survives restart and cannot be submitted twice', async t => {
  const opts = await fixture(t);
  const a = await openDatabase(opts);
  await new DurableVault({}, a).claimConsent('interaction', user);
  await a.close();
  const b = await openDatabase(opts);
  try { await assert.rejects(new DurableVault({}, b).claimConsent('interaction', user), /already exists/); }
  finally { await b.close(); }
});

test('unverified DCR registrations have isolated capacity and expire without displacing verified clients', async t => {
  const opts = await fixture(t);
  let now = 100000;
  const db = await openDatabase({ ...opts, now: () => now, limits: { Client: 1, PendingClient: 1 } });
  try {
    const clients = db.adapter('Client');
    await clients.upsert('legitimate', { client_id: 'legitimate' });
    await db.promoteClient('legitimate');
    await clients.upsert('unverified', { client_id: 'unverified' });
    await assert.rejects(clients.upsert('another', { client_id: 'another' }), /capacity/);
    await assert.rejects(db.promoteClient('unverified'), /capacity/);
    now += 86400000;
    assert.ok(await clients.find('legitimate'));
    assert.equal(await clients.find('unverified'), undefined);
    await clients.upsert('another', { client_id: 'another' });
  } finally { await db.close(); }
});

test('offline recovery invalidates old authorizations and keeps dedicated sessions for cleanup', async t => {
  const opts = await fixture(t);
  const a = await openDatabase(opts);
  try {
    await a.adapter('Grant').upsert('g', { accountId: user }, 300);
    await a.adapter('AccessToken').upsert('token', { grantId: 'g' }, 300);
    await a.adapter('Client').upsert('client', { client_id: 'client' });
    await a.promoteClient('client');
    await new DurableVault({}, a).put('g', { subject: user, token: 'dedicated', expires: Date.now() + 300000 });
    await a.invalidateAuthorizations();
    assert.equal(await a.adapter('Grant').find('g'), undefined);
    assert.equal(await a.adapter('AccessToken').find('token'), undefined);
    assert.equal(await a.adapter('Client').find('client'), undefined);
    assert.equal((await a.adapter('BeaconGrant').find('g')).revoked, true);
    assert.ok(await a.ready());
    const report = await a.status();
    assert.ok(report.diskAvailableBytes > 0);
    assert.ok(!JSON.stringify(report).includes('dedicated'));
  } finally { await a.close(); }
});

test('concurrent client JWT assertion replay writes cannot both succeed', async t => {
  const opts = await fixture(t);
  const a = await openDatabase(opts);
  try {
    const replay = a.adapter('ReplayDetection');
    const attempts = await Promise.allSettled([replay.upsert('assertion', { iss: 'client' }, 60),
      replay.upsert('assertion', { iss: 'client' }, 60)]);
    assert.equal(attempts.filter(x => x.status === 'fulfilled').length, 1);
  } finally { await a.close(); }
});

test('personal reads and writes never cross durable account grants', async t => {
  const db = await openDatabase(await fixture(t));
  const calls = [];
  const tokens = { first: user, second: other };
  const enabled = { first: false, second: false };
  const beacon = {
    async user(token, bearer) { assert.equal(bearer,true); return tokens[token]; },
    async personalRead(token, operation) { calls.push([token,operation]); return { enabled:enabled[token] }; },
    async personalWrite(token, mutation) {
      calls.push([token,mutation.path]); enabled[token] = mutation.body.email;
      return { status:200,data:{applied:true} };
    },
  };
  try {
    const vault = new DurableVault(beacon,db);
    for (const [id,subject,token] of [['g1',user,'first'],['g2',other,'second']]) {
      await db.adapter('Grant').upsert(id,{accountId:subject},300);
      await vault.put(id,{subject,token,expires:Date.now()+300000});
    }
    const args = {confirm:true,email:true};
    assert.equal(await vault.personalRead('g1',other,'alerts'),undefined);
    assert.equal(await vault.personalWrite('g2',user,'alert_channels',args,async()=>true),undefined);
    assert.deepEqual(calls,[]);
    assert.deepEqual(await vault.personalRead('g1',user,'alerts'),{data:{enabled:false}});
    assert.deepEqual(await vault.personalWrite('g2',other,'alert_channels',args,async()=>true),{status:200,data:{applied:true}});
    assert.deepEqual(await vault.personalRead('g1',user,'alerts'),{data:{enabled:false}});
    assert.deepEqual(await vault.personalRead('g2',other,'alerts'),{data:{enabled:true}});
    assert.deepEqual(calls,[['first','alerts'],['second','/me/alerts/channels'],['first','alerts'],['second','alerts']]);
    // The OAuth authorization can change while the native identity is being
    // checked. A revocation before dispatch must never mutate account state.
    assert.equal(await vault.personalWrite('g1',user,'alert_channels',args,async()=>{
      await vault.remove('g1'); return true;
    }),undefined);
    assert.equal(calls.length,4);
    assert.equal(enabled.first,false);
    assert.equal(await vault.valid('g1',user),false);
    assert.equal(await vault.valid('g2',other),true);
  } finally { await db.close(); }
});

test('personal read discards account data when authorization is revoked in flight', async t => {
  const db = await openDatabase(await fixture(t));
  let vault;
  const beacon = {
    async user() { return user; },
    async personalRead() { await vault.remove('g'); return {private:'must not escape'}; },
  };
  try {
    vault = new DurableVault(beacon,db);
    await db.adapter('Grant').upsert('g',{accountId:user},300);
    await vault.put('g',{subject:user,token:'first',expires:Date.now()+300000});
    assert.equal(await vault.personalRead('g',user,'atlas'),undefined);
  } finally { await db.close(); }
});
