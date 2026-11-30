import test from 'node:test';
import assert from 'node:assert/strict';
import { memoryAdapter } from './store.mjs';

test('adapter isolates models, expires records and rejects over-capacity writes', async () => {
  let now = 100000;
  const adapter = memoryAdapter({ now: () => now, limits: { AccessToken: 1 } });
  const a = adapter('AccessToken'), b = adapter('RefreshToken');
  await a.upsert('token', { grantId: 'grant', extra: { x: 1 } }, 1);
  await b.upsert('token', { grantId: 'other' }, 60);
  await assert.rejects(a.upsert('second', {}, 1), /capacity/);
  const copy = await a.find('token');
  copy.extra.x = 2;
  assert.equal((await a.find('token')).extra.x, 1);
  now += 1000;
  assert.equal(await a.find('token'), undefined);
  assert.equal((await b.find('token')).grantId, 'other');
  await a.upsert('second', {}, 1);
});
test('adapter consumption is atomic and grant revocation is isolated', async () => {
  const adapter = memoryAdapter();
  const codes = adapter('AuthorizationCode');
  const tokens = adapter('AccessToken');
  await codes.upsert('code', { grantId: 'g' }, 60);
  await tokens.upsert('one', { grantId: 'g' }, 60);
  await tokens.upsert('two', { grantId: 'h' }, 60);
  const outcomes = await Promise.allSettled([codes.consume('code'), codes.consume('code')]);
  assert.equal(outcomes.filter(x => x.status === 'fulfilled').length, 1);
  assert.ok((await codes.find('code')).consumed);
  await tokens.revokeByGrantId('g');
  assert.equal(await tokens.find('one'), undefined);
  assert.ok(await tokens.find('two'));
  const sessions = adapter('Session');
  await sessions.upsert('s', { uid: 'uid' }, 60);
  assert.equal((await sessions.findByUid('uid')).uid, 'uid');
  await sessions.destroy('s');
  assert.equal(await sessions.findByUid('uid'), undefined);
});

test('aggregate byte budget spans models and releases on destroy', async () => {
  const adapter = memoryAdapter({ maxBytes: 32 });
  const a = adapter('Client'), b = adapter('Grant');
  await a.upsert('one', { data: '1234567890' });
  await assert.rejects(b.upsert('two', { data: '1234567890' }), /byte capacity/);
  await a.destroy('one');
  await b.upsert('two', { data: '1234567890' });
});

test('expired records in other models release the aggregate budget', async () => {
  let now = 100000;
  const adapter = memoryAdapter({ now: () => now, maxBytes: 32 });
  await adapter('Client').upsert('one', { data: '1234567890' }, 1);
  now += 1000;
  await adapter('Grant').upsert('two', { data: '1234567890' }, 60);
  assert.equal(await adapter('Client').find('one'), undefined);
});
