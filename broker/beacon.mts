import { createHash, randomBytes } from 'node:crypto';

import type { NativeSession, BeaconRequest, PersonalMutation, MutationResult, PersonalOperation, JsonRecord } from './types.mts';

const UUID = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;
const TOKEN = /^[A-Za-z0-9._~+/-]{1,2048}={0,2}$/;
export function uuid(value: unknown): string | undefined {
  return typeof value === 'string' && UUID.test(value) ? value.toLowerCase() : undefined;
}

export function browserSession(cookie?: string): string | undefined {
  const values = (cookie ?? '').split(';').map(x => x.trim())
    .filter(x => x.startsWith('beacon_session='))
    .map(x => x.slice('beacon_session='.length));
  return values.length === 1 && TOKEN.test(values[0]) ? values[0] : undefined;
}

export class Beacon {
  #pending = 0;
  declare readonly origin: string;
  declare readonly fetcher: typeof fetch;
  constructor(origin: string, fetcher = fetch) {
    this.origin = origin;
    this.fetcher = fetcher;
  }

  async #request(path, { session, bearer, body, logout = false, personal = false }: BeaconRequest = {}) {
    if (this.#pending >= 32) throw new Error('Beacon unavailable');
    this.#pending++;
    try {
      const headers: Record<string, string> = { Accept: 'application/json' };
      if (session) headers.Cookie = 'beacon_session=' + session;
      if (bearer) headers.Authorization = 'Bearer ' + bearer;
      if (body) {
        headers['Content-Type'] = 'application/json';
        headers['X-Beacon-CSRF'] = '1';
        headers.Origin = this.origin;
      }
      const response = await this.fetcher(this.origin + '/api/v1' + path, {
        method: body ? 'POST' : 'GET', headers,
        body: body ? JSON.stringify(body) : undefined,
        redirect: 'error', signal: AbortSignal.timeout(5000),
      });
      if (response.status === 401) {
        await response.body?.cancel();
        return logout ? true : undefined;
      }
      if (logout && response.status === 204) return true;
      if (personal && response.status === 404) {
        await response.body?.cancel();
        return null;
      }
      if (!response.ok || !response.body) {
        await response.body?.cancel();
        throw new Error('Beacon unavailable');
      }
      const reader = response.body.getReader();
      const chunks = [];
      let size = 0;
      try {
        for (;;) {
          const { value, done } = await reader.read();
          if (done) break;
          size += value.length;
          if (size > (personal ? 1048576 : 16384)) throw new Error('Beacon response too large');
          chunks.push(value);
        }
      } finally {
        await reader.cancel().catch(() => {});
      }
      return JSON.parse(Buffer.concat(chunks).toString('utf8'));
    } catch {
      // Never include upstream response bodies, URLs or credentials in errors.
      throw new Error('Beacon unavailable');
    } finally {
      this.#pending--;
    }
  }

  async user(session: string | undefined, bearer = false): Promise<string | undefined> {
    if (!session || !TOKEN.test(session)) return undefined;
    const value = await this.#request('/me', bearer ? { bearer: session } : { session });
    return uuid(value?.user?.id);
  }

  async personalRead(token: string, operation: PersonalOperation): Promise<JsonRecord | null | undefined> {
    if (!token || !TOKEN.test(token)) return undefined;
    // Fixed method/path only. Never accept user IDs, URLs or arbitrary queries.
    const path = operation === 'atlas' ? '/me/atlas'
      : operation === 'alerts' ? '/me/alerts' : undefined;
    if (!path) throw new Error('Invalid personal operation');
    const data = await this.#request(path, { bearer: token, personal: true });
    if (data === undefined || data === null) return data;
    if (!data || typeof data !== 'object' || Array.isArray(data)) throw new Error('Invalid personal response');
    // Keep only the pinned response DTO's fields. Never expose an unexpected
    // top-level field or credential returned by an upstream.
    const pick = (value, fields) => {
      if (!value || typeof value !== 'object' || Array.isArray(value)) throw new Error('Invalid personal response');
      return Object.fromEntries(fields.filter(key => Object.hasOwn(value, key)).map(key => [key, value[key]]));
    };
    if (operation === 'atlas') {
      if (!Number.isSafeInteger(data.revision) || !Array.isArray(data.pins) ||
          !['24h','3d','7d'].includes(data.range)) throw new Error('Invalid Atlas response');
      return { revision: data.revision, range: data.range, limit: data.limit,
        pins: data.pins.map(pin => pick(pin, ['kind','publicKey','observerPublicKey','id','observerId','name','tiles','view','telemetryTiles'])) };
    }
    if (!Array.isArray(data.targets) || !data.channels) throw new Error('Invalid alerts response');
    return { channels: { email: pick(data.channels.email, ['available','enabled','reason']),
      push: pick(data.channels.push, ['available','enabled','hasDevice']) },
      targets: data.targets.map(target => ({
        ...pick(target, ['id','kind','publicKey','name','polled','available','unavailable','unavailableCodes']),
        rules: target.rules.map(rule => pick(rule, ['id','kind','threshold','thresholdHigh','enabled','state','stateChangedAt','lastSentAt'])),
      })) };
  }

  async personalWrite(token: string, mutation: PersonalMutation): Promise<MutationResult | undefined> {
    if (!token || !TOKEN.test(token)) return undefined;
    // Defense in depth: no generic method/path even at the adapter boundary.
    if (!(mutation.method === 'PUT' && ['/me/atlas','/me/alerts/rules','/me/alerts/channels'].includes(mutation.path)) &&
        !(mutation.method === 'DELETE' && /^\/me\/alerts\/rules\/[a-f0-9-]{36}$/.test(mutation.path) &&
          uuid(mutation.path.split('/').at(-1)))) throw new Error('Invalid personal operation');
    if (this.#pending >= 32) return { status: 503, error: 'write_outcome_unknown' };
    this.#pending++;
    try {
      const response = await this.fetcher(this.origin + '/api/v1' + mutation.path, {
        method: mutation.method,
        headers: { Accept: 'application/json', Authorization: 'Bearer ' + token,
          'Content-Type': 'application/json', 'X-Beacon-CSRF': '1', Origin: this.origin },
        body: mutation.body === undefined ? undefined : JSON.stringify(mutation.body),
        redirect: 'error', signal: AbortSignal.timeout(5000),
      });
      // Never pass upstream error messages or private response bodies through
      // a mutation result. Clients re-read to verify the committed state.
      await response.body?.cancel();
      if (response.status === 401) return undefined;
      if ([200,204].includes(response.status)) return { status: 200, data: { applied: true } };
      if (response.status === 409) return { status: 409, error: mutation.path === '/me/atlas' ? 'atlas_conflict' : 'not_on_atlas' };
      if ([400,413,415,422].includes(response.status)) return { status: 422, error: 'invalid_input' };
      if (response.status === 404) return { status: 404, error: 'not_found_or_disabled' };
      if (response.status === 403) return { status: 403, error: 'forbidden' };
      if (response.status === 429) return { status: 429, error: 'rate_limited' };
      return { status: 503, error: 'write_outcome_unknown' };
    } catch { return { status: 503, error: 'write_outcome_unknown' }; }
    finally { this.#pending--; }
  }

  async logout(token: string): Promise<boolean> {
    if (!token || !TOKEN.test(token)) return false;
    return (await this.#request('/auth/logout', { bearer: token, body: {}, logout: true })) === true;
  }

  async link(session: string | undefined, expected: string): Promise<NativeSession | undefined> {
    if (!session || !TOKEN.test(session) || !uuid(expected)) return undefined;
    // Beacon v2.3.4 ends the oldest app session at the 11th login. Refuse
    // to create a new session when all 10 slots are already occupied.
    const sessions = await this.#request('/me/sessions', { session });
    if (!Array.isArray(sessions?.sessions) || sessions.sessions.filter(s => s.kind === 'app').length >= 10) return undefined;
    const verifier = randomBytes(32).toString('base64url');
    const challenge = createHash('sha256').update(verifier).digest('base64url');
    const state = randomBytes(24).toString('base64url');
    const code = await this.#request('/auth/app/code', {
      session, body: { codeChallenge: challenge, state, deviceLabel: 'Beacon MCP' },
    });
    if (!code || code.redirectUri !== 'meshcorebeacon://auth' || !TOKEN.test(code.code ?? '')) {
      return undefined;
    }
    const result = await this.#request('/auth/app/token', {
      body: { code: code.code, codeVerifier: verifier, deviceLabel: 'Beacon MCP' },
    });
    if (uuid(result?.user?.id) !== expected || !TOKEN.test(result?.token ?? '') ||
        !Number.isSafeInteger(result?.expiresAt) || result.expiresAt <= Date.now()) {
      return undefined;
    }
    return { subject: expected, token: result.token, expires: result.expiresAt };
  }
}

// Single-replica, bounded, ephemeral grant vault. A restart invalidates all
// grants. Never persist or expose these broader Beacon session credentials.
export class Vault {
  #grants = new Map<string, NativeSession>();
  declare readonly beacon: Pick<Beacon, 'user'>;
  declare readonly limit: number;
  declare readonly ttl: number;
  constructor(beacon: Pick<Beacon, 'user'>, limit = 512, ttl = 86400000) {
    this.beacon = beacon;
    this.limit = limit;
    this.ttl = ttl;
  }
  #prune() {
    const now = Date.now();
    for (const [id, grant] of this.#grants) {
      if (grant.expires <= now) this.#grants.delete(id);
    }
  }
  available(_pending?: number) {
    this.#prune();
    return this.#grants.size < this.limit;
  }
  put(id: string, link: NativeSession) {
    if (!this.available() || this.#grants.has(id)) throw new Error('Grant capacity reached');
    this.#grants.set(id, { ...link, expires: Math.min(link.expires, Date.now() + this.ttl) });
  }
  remove(id: string) { this.#grants.delete(id); }
  async valid(id: string, subject: string) {
    this.#prune();
    const grant = this.#grants.get(id);
    if (!grant || grant.subject !== subject) return false;
    const actual = await this.beacon.user(grant.token, true);
    if (actual !== subject) {
      this.#grants.delete(id);
      return false;
    }
    return this.#grants.get(id) === grant && grant.expires > Date.now();
  }
}
