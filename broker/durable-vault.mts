import { atlasPrecondition, writeRequest } from './personal-write.mts';
import type { Beacon } from './beacon.mts';
import type { BrokerDatabase, DurableAdapter, NativeSession, BeaconGrant, PersonalOperation, MutationResult, JsonRecord } from './types.mts';
// Beacon credentials are stored only as encrypted database records. Expiration
// disables authorization immediately; the credential remains in a bounded
// cleanup queue until its own upstream session has been ended.
export class DurableVault {
  #cleaning = false;
  declare readonly beacon: Pick<Beacon, 'user' | 'personalRead' | 'personalWrite' | 'logout'>;
  declare readonly records: DurableAdapter<BeaconGrant>;
  declare readonly grants: DurableAdapter<JsonRecord>;
  declare readonly consent: DurableAdapter<{subject: string}>;
  declare readonly now: () => number;
  declare readonly ttl: number;
  declare readonly limit: number;
  constructor(beacon: DurableVault['beacon'], database: BrokerDatabase, { now = Date.now, ttl = 86400000, limit = 512 } = {}) {
    this.beacon = beacon;
    this.records = database.adapter<BeaconGrant>('BeaconGrant');
    this.grants = database.adapter<JsonRecord>('Grant');
    this.consent = database.adapter<{subject: string}>('Consent');
    this.now = now;
    this.ttl = ttl;
    this.limit = limit;
  }
  async available(pending = 0) {
    return (await this.records.list()).length + pending < this.limit;
  }
  async claimConsent(uid: string, subject: string) {
    // A durable, one-use marker before any upstream side effect. A failed or
    // interrupted interaction must restart rather than mint a second session.
    await this.consent.insert(uid, { subject }, 900);
  }
  async put(grantId: string, link: NativeSession) {
    await this.records.insert(grantId, {
      grantId, subject: link.subject, token: link.token,
      expires: Math.min(link.expires, this.now() + this.ttl), upstreamExpires: link.expires,
    });
  }
  async remove(grantId: string) {
    await this.records.mutate(grantId, record => ({ ...record, revoked: true }));
  }
  async valid(grantId: string, subject: string) {
    if (typeof grantId !== 'string') return false;
    const record = await this.records.find(grantId);
    if (!record || record.revoked || record.expires <= this.now() || record.subject !== subject || !(await this.grants.find(grantId))) return false;
    const actual = await this.beacon.user(record.token, true);
    if (actual !== subject) {
      await this.remove(grantId);
      return false;
    }
    const current = await this.records.find(grantId);
    return !!current && !current.revoked && current.token === record.token &&
      current.subject === subject && current.expires > this.now();
  }
  async personalRead(grantId: string, subject: string, operation: PersonalOperation) {
    // The dedicated native credential never leaves the vault/broker. Validate
    // before reading and recheck durable authorization after the upstream read.
    if (!(await this.valid(grantId, subject))) return undefined;
    const record = await this.records.find(grantId);
    if (!record || record.revoked || record.expires <= this.now() || record.subject !== subject) return undefined;
    const data = await this.beacon.personalRead(record.token, operation);
    if (data === undefined) {
      await this.remove(grantId);
      return undefined;
    }
    const current = await this.records.find(grantId);
    if (!current || current.revoked || current.token !== record.token ||
        current.subject !== subject || current.expires <= this.now() ||
        !(await this.grants.find(grantId))) return undefined;
    return { data };
  }
  async personalWrite(grantId: string, subject: string, operation: string, args: JsonRecord, authorized: () => Promise<boolean>): Promise<MutationResult | undefined> {
    const mutation = writeRequest(operation, args);
    if (!mutation || !(await this.valid(grantId, subject))) return undefined;
    const record = await this.records.find(grantId);
    if (!record || record.revoked || record.expires <= this.now() || record.subject !== subject) return undefined;
    if (operation === 'atlas_replace') {
      const atlas = await this.beacon.personalRead(record.token, 'atlas');
      if (atlas === undefined) { await this.remove(grantId); return undefined; }
      if (atlas === null) return { status: 404, error: 'feature_unavailable' };
      const failure = atlasPrecondition(atlas, args);
      if (failure) return { status: failure === 'atlas_conflict' ? 409 :
        failure === 'atlas_removals_mismatch' ? 412 : 503, error: failure };
    }
    // Recheck after the preflight GET and immediately before dispatch.
    if (!(await authorized())) return undefined;
    const current = await this.records.find(grantId);
    if (!current || current.revoked || current.token !== record.token ||
        current.subject !== subject || current.expires <= this.now()) return undefined;
    const result = await this.beacon.personalWrite(record.token, mutation);
    if (!result) { await this.remove(grantId); return undefined; }
    return result;
  }
  async cleanup() {
    if (this.#cleaning) return;
    this.#cleaning = true;
    try {
      let attempted = 0;
      const records = (await this.records.list()).sort((a,b) => (a.lastAttempt ?? 0) - (b.lastAttempt ?? 0));
      for (const record of records) {
        if (record.lastAttempt && this.now() - record.lastAttempt < 60000) continue;
        if (!record.revoked && record.expires > this.now() && await this.grants.find(record.grantId)) continue;
        if (++attempted > 16) break;
        // Never send a web cookie or terminate any other device's session.
        await this.records.mutate(record.grantId, current => ({ ...current, revoked: true, lastAttempt: this.now() }));
        try {
          if (await this.beacon.logout(record.token)) await this.records.destroy(record.grantId);
        } catch { /* Retry a transient upstream failure on the next sweep. */ }
      }
    } finally { this.#cleaning = false; }
  }
}
