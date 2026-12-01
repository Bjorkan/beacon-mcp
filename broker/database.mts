import { createClient } from '@libsql/client';
import { createCipheriv, createDecipheriv, createHmac, generateKeyPairSync, hkdfSync, randomBytes } from 'node:crypto';
import { mkdir, chmod, open, lstat, statfs } from 'node:fs/promises';
import { constants } from 'node:fs';
import { spawnSync } from 'node:child_process';
import { resolve, join, isAbsolute } from 'node:path';
import { pathToFileURL } from 'node:url';

import type { DatabaseOptions, BrokerDatabase, JsonRecord, DurableAdapter } from './types.mts';
const DAY = 86400000;
const CLIENT_TTL = 90 * DAY;
const LIMITS: Record<string, number> = {
  Client: 512, PendingClient: 32, RegistrationAccessToken: 512, Session: 512,
  Interaction: 1024, Grant: 512, AccessToken: 2048,
  RefreshToken: 2048, AuthorizationCode: 1024, ReplayDetection: 2048,
  BeaconGrant: 512, BrokerMeta: 4, Consent: 1024,
};
const SCHEMA = [
  'CREATE TABLE IF NOT EXISTS broker_meta (name TEXT PRIMARY KEY, value TEXT NOT NULL)',
  'CREATE TABLE IF NOT EXISTS oauth_records (model TEXT NOT NULL, id TEXT NOT NULL, payload TEXT NOT NULL, bytes INTEGER NOT NULL, expires INTEGER, uid TEXT, user_code TEXT, grant_key TEXT, PRIMARY KEY (model,id))',
  'CREATE INDEX IF NOT EXISTS oauth_expiry ON oauth_records(expires)',
  'CREATE INDEX IF NOT EXISTS oauth_uid ON oauth_records(model,uid)',
  'CREATE INDEX IF NOT EXISTS oauth_user_code ON oauth_records(model,user_code)',
  'CREATE INDEX IF NOT EXISTS oauth_grant ON oauth_records(model,grant_key)',
];

export function storageKey(value: unknown): Buffer {
  if (typeof value !== 'string' || !/^[A-Za-z0-9_-]{43}$/.test(value)) {
    throw new Error('BROKER_STORAGE_KEY must be 32 random bytes encoded as unpadded base64url');
  }
  const bytes = Buffer.from(value, 'base64url');
  if (bytes.length !== 32 || bytes.toString('base64url') !== value) {
    throw new Error('Invalid BROKER_STORAGE_KEY encoding');
  }
  return bytes;
}

export async function openDatabase({ directory, key, issuer, resource,
  now = Date.now, maxBytes = 32 * 1024 * 1024, replayBytes = 256 * 1024 * 1024, limits = {} }: DatabaseOptions): Promise<BrokerDatabase> {
  if (!directory || !isAbsolute(directory) || resolve(directory) === '/') {
    throw new Error('BROKER_DATA_DIR must be an absolute dedicated directory');
  }
  const root = storageKey(key);
  const context = issuer + '\0' + resource;
  const derive = purpose => Buffer.from(hkdfSync('sha256', root, Buffer.from(context),
    Buffer.from('beacon-mcp-storage-v1:' + purpose), 32));
  const encryption = derive('records'), index = derive('indexes');
  const hash = (purpose, value) => createHmac('sha256', index)
    .update(purpose + '\0' + value).digest('base64url');
  const cookieKey = derive('cookies').toString('base64url');
  await mkdir(directory, { recursive: true, mode: 0o700 });
  const stat = await lstat(directory);
  if (!stat.isDirectory() || (stat.mode & 0o077) !== 0) throw new Error('Broker data directory must be private (0700)');
  // Linux flock operates on the inherited open-file description. The parent
  // retains the descriptor for the DB lifetime; SIGKILL releases it too.
  const lock = await open(join(directory, 'broker.lock'), constants.O_CREAT | constants.O_RDWR | constants.O_NOFOLLOW, 0o600);
  const locked = spawnSync('flock', ['-n', '3'], { stdio: ['ignore', 'ignore', 'ignore', lock.fd] });
  if (locked.status !== 0) { await lock.close(); throw new Error('Broker data directory is locked or flock is unavailable'); }
  const path = join(directory, 'broker.db');
  let db;
  try {
    const existing = await lstat(path).catch(error => { if (error.code !== 'ENOENT') throw error; });
    if (existing && !existing.isFile()) throw new Error('Broker database must be a regular file');
    db = createClient({ url: pathToFileURL(path).href });
  } catch (error) { await lock.close(); throw error; }
  const sql = (executor, query: string, args: unknown[] = []) => executor.execute({ sql: query, args });
  let chain: Promise<unknown> = Promise.resolve(), queued = 0, closed = false;
  function enqueue<T>(task: () => Promise<T>): Promise<T> {
    if (closed || queued >= 128) return Promise.reject(new Error('OAuth storage unavailable'));
    queued++;
    const next = chain.then(task).finally(() => { queued--; });
    chain = next.catch(() => {});
    return next;
  }
  const transaction = <T,>(task: (tx: Awaited<ReturnType<ReturnType<typeof createClient>['transaction']>>) => Promise<T>): Promise<T> => enqueue(async () => {
    const tx = await db.transaction('write');
    try {
      const result = await task(tx);
      await tx.commit();
      return result;
    } catch (error) {
      await tx.rollback().catch(() => {});
      throw error;
    } finally { tx.close(); }
  });
  const aad = (model, id, expires) => Buffer.from(JSON.stringify([model, id, expires]));
  function seal(model, id, payload, expires) {
    const iv = randomBytes(12);
    const cipher = createCipheriv('aes-256-gcm', encryption, iv);
    cipher.setAAD(aad(model, id, expires));
    const data = Buffer.concat([cipher.update(JSON.stringify(payload), 'utf8'), cipher.final()]);
    return Buffer.concat([iv, cipher.getAuthTag(), data]).toString('base64url');
  }
  function unseal(model, row) {
    const bytes = Buffer.from(row.payload, 'base64url');
    const cipher = createDecipheriv('aes-256-gcm', encryption, bytes.subarray(0, 12));
    cipher.setAAD(aad(model, row.id, row.expires === null ? null : Number(row.expires)));
    cipher.setAuthTag(bytes.subarray(12, 28));
    return JSON.parse(Buffer.concat([cipher.update(bytes.subarray(28)), cipher.final()]).toString('utf8'));
  }
  const idFor = (model, id) => hash('id:' + model, id);
  const secondary = (kind, value) => typeof value === 'string' && value ? hash(kind, value) : null;
  const lookup = (executor, model, id) => sql(executor,
    'SELECT * FROM oauth_records WHERE model=? AND id=? AND (expires IS NULL OR expires>?)',
    [model, idFor(model, id), now()]).then(result => result.rows[0]);
  async function write(tx, model, id, payload, expires, insertOnly = false) {
    if (typeof id !== 'string' || !id || id.length > 2048) throw new Error('Invalid storage key');
    const keyHash = idFor(model, id);
    const plaintextBytes = Buffer.byteLength(JSON.stringify(payload));
    if (plaintextBytes > 65536) throw new Error('OAuth storage input too large');
    const encrypted = seal(model, keyHash, payload, expires);
    const bytes = Buffer.byteLength(encrypted);
    await sql(tx, 'DELETE FROM oauth_records WHERE expires IS NOT NULL AND expires<=?', [now()]);
    const old = (await sql(tx, 'SELECT bytes,consumed FROM oauth_records WHERE model=? AND id=?', [model, keyHash])).rows[0];
    const consumed = model === 'RefreshToken' && payload.consumed !== undefined ? 1 : 0;
    if (model === 'RefreshToken' && old?.consumed && !consumed) throw new Error('Cannot resurrect consumed refresh token');
    if (insertOnly && old) throw new Error('OAuth record already exists');
    const count = Number((await sql(tx, 'SELECT count(*) AS n FROM oauth_records WHERE model=? AND consumed=?', [model, consumed])).rows[0].n);
    const total = Number((await sql(tx, 'SELECT coalesce(sum(bytes),0) AS n FROM oauth_records WHERE consumed=?', [consumed])).rows[0].n);
    const samePool = old && Number(old.consumed) === consumed;
    const limit = consumed ? (limits.RefreshReplay ?? 524288) : (limits[model] ?? LIMITS[model] ?? 512);
    if ((!samePool && count >= limit) || total - (samePool ? Number(old.bytes) : 0) + bytes > (consumed ? replayBytes : maxBytes)) {
      throw new Error('OAuth storage capacity reached');
    }
    await sql(tx, 'INSERT INTO oauth_records(model,id,payload,bytes,expires,uid,user_code,grant_key,consumed) VALUES (?,?,?,?,?,?,?,?,?) ON CONFLICT(model,id) DO UPDATE SET payload=excluded.payload,bytes=excluded.bytes,expires=excluded.expires,uid=excluded.uid,user_code=excluded.user_code,grant_key=excluded.grant_key,consumed=excluded.consumed',
      [model, keyHash, encrypted, bytes, expires, secondary('uid', payload.uid),
        secondary('userCode', payload.userCode), secondary('grant', payload.grantId), consumed]);
  }
  function expiry(model: string, expiresIn?: number) {
    if (typeof expiresIn === 'number' && Number.isFinite(expiresIn)) return now() + Math.max(0, expiresIn) * 1000;
    if (model === 'PendingClient') return now() + DAY;
    return ['Client', 'RegistrationAccessToken'].includes(model) ? now() + CLIENT_TTL : null;
  }
  function adapter<T extends JsonRecord = JsonRecord>(model: string): DurableAdapter<T> {
    const read = (id: string) => enqueue(async () => {
      if (typeof id !== 'string' || !id) return undefined;
      let row = await lookup(db, model, id), storedModel = model;
      if (!row && model === 'Client') { storedModel = 'PendingClient'; row = await lookup(db, storedModel, id); }
      if (!row) return undefined;
      const payload = unseal(storedModel, row);
      if (model === 'RefreshToken' && payload.consumed !== undefined) payload.jti = id;
      return payload;
    });
    function findBy(column, kind, value) {
      if (typeof value !== 'string' || !value) return Promise.resolve(undefined);
      return enqueue(async () => {
        // column is a fixed internal literal, never a request parameter.
        const row = (await sql(db, 'SELECT * FROM oauth_records WHERE model=? AND ' + column +
          '=? AND (expires IS NULL OR expires>?) LIMIT 1', [model, secondary(kind, value), now()])).rows[0];
        return row ? unseal(model, row) : undefined;
      });
    }
    return {
      async upsert(id: string, payload: T, expiresIn?: number) {
        return transaction(async tx => {
          const storedModel = model === 'Client' && !(await lookup(tx, 'Client', id)) ? 'PendingClient' : model;
          return write(tx, storedModel, id, payload, expiry(storedModel, expiresIn), model === 'ReplayDetection');
        });
      },
      async insert(id: string, payload: T, expiresIn?: number) {
        return transaction(tx => write(tx, model, id, payload, expiry(model, expiresIn), true));
      },
      find: read,
      findByUid: uid => findBy('uid', 'uid', uid),
      findByUserCode: code => findBy('user_code', 'userCode', code),
      async list() {
        return enqueue(async () => (await sql(db,
          'SELECT * FROM oauth_records WHERE model=? AND (expires IS NULL OR expires>?)',
          [model, now()])).rows.map(row => unseal(model, row)));
      },
      async mutate(id: string, update: (record: T) => T) {
        return transaction(async tx => {
          const row = await lookup(tx, model, id);
          if (!row) return undefined;
          const payload = update(unseal(model, row));
          await write(tx, model, id, payload, row.expires === null ? null : Number(row.expires));
          return payload;
        });
      },
      async consume(id) {
        return transaction(async tx => {
          const row = await lookup(tx, model, id);
          if (!row) throw new Error('OAuth token unavailable');
          const payload = unseal(model, row);
          if (payload.consumed !== undefined) throw new Error('OAuth token already consumed');
          payload.consumed = Math.floor(now() / 1000);
          let expires = row.expires === null ? null : Number(row.expires);
          if (model === 'RefreshToken' && payload.grantId) {
            const grant = await lookup(tx, 'Grant', payload.grantId);
            if (!grant) throw new Error('OAuth grant unavailable');
            // Retain every consumed token until its grant expires, but never
            // longer. Replay detection remains intact across restarts.
            if (grant.expires !== null) expires = Math.min(expires ?? Infinity, Number(grant.expires));
            // The provider needs these fields before its consumed-token check.
            // Preserve all claims, but the raw token id need not be persisted twice.
            delete payload.jti;
          }
          await write(tx, model, id, payload, expires);
        });
      },
      async destroy(id) {
        return transaction(tx => sql(tx, 'DELETE FROM oauth_records WHERE model=? AND id=?', [model, idFor(model,id)]));
      },
      async revokeByGrantId(grantId) {
        return transaction(tx => sql(tx, 'DELETE FROM oauth_records WHERE model=? AND grant_key=?',
          [model, secondary('grant',grantId)]));
      },
    };
  }
  try {
    await db.batch(SCHEMA, 'write');
    const check = hash('database-check', 'v1');
    await sql(db, "INSERT OR IGNORE INTO broker_meta(name,value) VALUES ('key-check',?)", [check]);
    const existing = (await sql(db, "SELECT value FROM broker_meta WHERE name='key-check'")).rows[0];
    if (existing?.value !== check) throw new Error('Database key or deployment binding mismatch');
    // Schema migration is transactional and refuses a newer schema.
    await transaction(async tx => {
      const version = (await sql(tx, "SELECT value FROM broker_meta WHERE name='schema-version'")).rows[0]?.value ?? '1';
      if (!['1','2'].includes(version)) throw new Error('Unsupported broker schema version');
      if (version === '1') {
        const cols = (await sql(tx, 'PRAGMA table_info(oauth_records)')).rows;
        if (!cols.some(col => col.name === 'consumed')) await sql(tx, 'ALTER TABLE oauth_records ADD COLUMN consumed INTEGER NOT NULL DEFAULT 0');
        for (const row of (await sql(tx, "SELECT * FROM oauth_records WHERE model='RefreshToken'")).rows) {
          if (unseal('RefreshToken', row).consumed !== undefined) await sql(tx, 'UPDATE oauth_records SET consumed=1 WHERE model=? AND id=?', ['RefreshToken', row.id]);
        }
        await sql(tx, "INSERT OR REPLACE INTO broker_meta(name,value) VALUES ('schema-version','2')");
      }
      await sql(tx, 'CREATE INDEX IF NOT EXISTS oauth_pool ON oauth_records(consumed,model)');
    });
    // Refuse to open an unsupported database format before serving traffic.
    await chmod(path, 0o600);
    const meta = adapter('BrokerMeta');
    let keyRecord = await meta.find('signing-key');
    if (!keyRecord) {
      const { privateKey } = generateKeyPairSync('rsa', { modulusLength: 2048 });
      keyRecord = { jwk: { ...privateKey.export({ format: 'jwk' }), use: 'sig', alg: 'RS256',
        kid: randomBytes(16).toString('hex') } };
      await meta.insert('signing-key', keyRecord);
    }
    return { adapter, cookieKey, jwk: keyRecord.jwk,
      async status() { return enqueue(async () => {
        const groups = (await sql(db, 'SELECT model,consumed,count(*) AS records,coalesce(sum(bytes),0) AS bytes FROM oauth_records GROUP BY model,consumed')).rows;
        const disk = await statfs(directory);
        return { records: groups.map(row => ({ model: row.model, consumed: !!row.consumed,
          records: Number(row.records), bytes: Number(row.bytes) })),
          diskAvailableBytes: disk.bavail * disk.bsize };
      }); },
      async invalidateAuthorizations() { return transaction(async tx => {
        // Offline disaster recovery: never make OAuth tokens from an older
        // backup live again. Preserve encrypted upstream tokens for cleanup.
        for (const row of (await sql(tx, "SELECT * FROM oauth_records WHERE model='BeaconGrant'")).rows) {
          const record = unseal('BeaconGrant', row);
          const payload = { ...record, revoked: true };
          const encrypted = seal('BeaconGrant', row.id, payload, null);
          await sql(tx, 'UPDATE oauth_records SET payload=?,bytes=? WHERE model=? AND id=?',
            [encrypted, Buffer.byteLength(encrypted), 'BeaconGrant', row.id]);
        }
        await sql(tx, "DELETE FROM oauth_records WHERE model NOT IN ('BeaconGrant','BrokerMeta')");
      }); },
      async promoteClient(id: string) { return transaction(async tx => {
        const existing = await lookup(tx, 'Client', id);
        if (existing) return; // Do not renew a client's registration on every request.
        const pending = await lookup(tx, 'PendingClient', id);
        if (!pending) throw new Error('OAuth client registration unavailable');
        const payload = unseal('PendingClient', pending);
        await sql(tx, 'DELETE FROM oauth_records WHERE model=? AND id=?', ['PendingClient', pending.id]);
        await write(tx, 'Client', id, payload, expiry('Client'), true);
      }); },
      async ready() { return transaction(async tx => {
        const row = await lookup(tx, 'BrokerMeta', 'signing-key');
        if (!row || !unseal('BrokerMeta', row).jwk) throw new Error('OAuth storage unavailable');
        await sql(tx, 'DELETE FROM oauth_records WHERE expires IS NOT NULL AND expires<=?', [now()]);
        const disk = await statfs(directory);
        if (disk.bavail * disk.bsize < 16 * 1024 * 1024) throw new Error('OAuth storage disk space low');
        const totals = (await sql(tx, 'SELECT consumed,coalesce(sum(bytes),0) AS n FROM oauth_records GROUP BY consumed')).rows;
        if (totals.some(row => Number(row.n) >= (Number(row.consumed) ? replayBytes : maxBytes))) throw new Error('OAuth storage capacity reached');
        return true;
      }); },
      async close() { if (closed) return; closed = true; await chain; try { db.close(); } finally { await lock.close(); } } };
  } catch (error) {
    try { db.close(); } finally { await lock.close(); }
    throw error;
  }
}
