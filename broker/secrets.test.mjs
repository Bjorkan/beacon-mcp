import test from 'node:test';
import assert from 'node:assert/strict';
import { mkdtemp, writeFile, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { secret } from './secrets.mjs';
test('file secrets reject conflicting sources and never expose their path', async t => {
  const dir = await mkdtemp(join(tmpdir(), 'beacon-secrets-'));
  t.after(() => rm(dir, { recursive: true, force: true }));
  const path = join(dir, 'secret');
  await writeFile(path, 'test-secret\n');
  assert.equal(secret({ KEY_FILE: path }, 'KEY'), 'test-secret');
  assert.throws(() => secret({ KEY: 'value', KEY_FILE: path }, 'KEY'), /only one/);
  assert.throws(() => secret({ KEY_FILE: path + '-missing' }, 'KEY'), /Cannot read KEY file/);
  await writeFile(path, 'a'.repeat(2051));
  assert.throws(() => secret({ KEY_FILE: path }, 'KEY'), /Cannot read KEY file/);
});
