import test from 'node:test';
import assert from 'node:assert/strict';
import { clientPolicy, validRegistration, metadataFetcher } from './client-policy.mjs';

test('registration is explicitly configured, callback-bound and blocks remote keys in DCR', () => {
  assert.throws(() => clientPolicy({}), /Configure CIMD/);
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
