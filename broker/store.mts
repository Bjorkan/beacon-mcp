// Deliberately single-process and ephemeral. Bounded by model and item
// size, with no silent eviction of live grants or client registrations.
// The provider owns OAuth semantics; this implements its adapter contract.
import type { JsonRecord } from './types.mts';
type StoredRecord = { expires: number; bytes: number; payload: JsonRecord };
export function memoryAdapter({ now = Date.now, limits = {} as Record<string, number>, maxBytes = 32 * 1024 * 1024 } = {}) {
  const models = new Map<string, Map<string, StoredRecord>>();
  let usedBytes = 0;
  const pruneAll = () => {
    const current = now();
    for (const records of models.values()) {
      for (const [id, record] of records) {
        if (record.expires <= current) {
          usedBytes -= record.bytes;
          records.delete(id);
        }
      }
    }
  };
  const defaults: Record<string, number> = {
    Client: 512, RegistrationAccessToken: 512, Session: 512,
    Interaction: 1024, Grant: 512, AccessToken: 2048,
    RefreshToken: 2048, AuthorizationCode: 1024, ReplayDetection: 2048,
  };
  return (model: string) => {
    if (!models.has(model)) models.set(model, new Map());
    const records = models.get(model)!;
    const capacity = limits[model] ?? defaults[model] ?? 512;
    const remove = (id: string) => {
      const record = records.get(id);
      if (record) usedBytes -= record.bytes;
      records.delete(id);
    };
    const prune = () => {
      const current = now();
      for (const [id, record] of records) if (record.expires <= current) remove(id);
    };
    const get = (id: string) => {
      const record = records.get(id);
      if (record && record.expires <= now()) {
        remove(id);
        return undefined;
      }
      return record;
    };
    const lookup = (field: string, value: unknown) => {
      if (typeof value !== 'string' || !value) return undefined;
      prune();
      for (const record of records.values()) {
        if (record.payload[field] === value) return structuredClone(record.payload);
      }
      return undefined;
    };
    return {
      async upsert(id: string, payload: JsonRecord, expiresIn?: number) {
        pruneAll();
        const bytes = Buffer.byteLength(JSON.stringify(payload));
        if (typeof id !== 'string' || id.length > 2048 || bytes > 65536) {
          throw new Error('OAuth storage input too large');
        }
        const previous = records.get(id)?.bytes ?? 0;
        if (usedBytes - previous + bytes > maxBytes) throw new Error('OAuth storage byte capacity reached');
        if (!records.has(id) && records.size >= capacity) throw new Error('OAuth storage capacity reached');
        const expires = typeof expiresIn === 'number' && Number.isFinite(expiresIn)
          ? now() + Math.max(0, expiresIn) * 1000 : Infinity;
        const copy = structuredClone(payload);
        usedBytes += bytes - previous;
        records.set(id, { expires, bytes, payload: copy });
      },
      async find(id) {
        const record = get(id);
        return record ? structuredClone(record.payload) : undefined;
      },
      async findByUid(uid) { return lookup('uid', uid); },
      async findByUserCode(code) { return lookup('userCode', code); },
      async consume(id) {
        // Atomic within this process: a concurrent code or refresh-token
        // exchange cannot consume a second time even after a prior find().
        const record = get(id);
        if (!record || record.payload.consumed !== undefined) throw new Error('OAuth token already consumed');
        const consumed = Math.floor(now() / 1000);
        const bytes = Buffer.byteLength(JSON.stringify({ ...record.payload, consumed }));
        if (usedBytes - record.bytes + bytes > maxBytes) throw new Error('OAuth storage byte capacity reached');
        usedBytes += bytes - record.bytes;
        record.bytes = bytes;
        record.payload.consumed = consumed;
      },
      async destroy(id) { remove(id); },
      async revokeByGrantId(grantId) {
        for (const [id, record] of records) {
          if (record.payload.grantId === grantId) remove(id);
        }
      },
    };
  };
}
