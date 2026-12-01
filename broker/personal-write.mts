// Pinned Beacon 2.3.4 account write contract. No caller-supplied path/method.
import { uuid } from './beacon.mts';
import type { JsonRecord, PersonalMutation } from './types.mts';
export const WRITE_SCOPES = Object.freeze({
  atlas_replace: 'beacon:atlas:write', alert_upsert: 'beacon:alerts:write',
  alert_delete: 'beacon:alerts:write', alert_channels: 'beacon:alerts:write',
});
const key = (v: unknown): v is string => typeof v === 'string' && /^[a-f0-9]{64}$/i.test(v);
const object = (v: unknown, keys: string[]): v is JsonRecord => v && typeof v === 'object' && !Array.isArray(v) && Object.keys(v).every(k => keys.includes(k));
const own = (v: object,k: string) => Object.hasOwn(v,k);
const kinds = ['gone_quiet','back_online','telemetry_stopped','clock','battery_low','battery_falling','rebooted','temperature','noise_high','observer_offline'];
const tiles = ['airtime','battery','uptime','types','packets','snr','rssi','noise','queue','errors'];
const telemetryTiles = ['battery','noise','uptime','airtime','temperature','packets','signal','errors','humidity','pressure','gas','power','current','sensorVoltage'];
const tileSet = (v: unknown, allowed: string[]) => Array.isArray(v) && v.length === 4 && new Set(v).size === 4 && v.every(x => allowed.includes(x));
function pin(v: unknown) {
  if (!object(v, ['kind','publicKey','observerPublicKey','name','tiles','view','telemetryTiles']) ||
      !['node','observer'].includes(v.kind) || typeof v.name !== 'string' ||
      Array.from(v.name).length > 160 || v.name.includes('\0')) return false;
  if (v.kind === 'node') {
    if (!key(v.publicKey) || own(v,'observerPublicKey')) return false;
    if (own(v,'view') && !['heard','observer','telemetry','poller'].includes(v.view)) return false;
    if (own(v,'telemetryTiles') && !tileSet(v.telemetryTiles, telemetryTiles)) return false;
  } else if (!key(v.observerPublicKey) || ['publicKey','view','telemetryTiles'].some(k => own(v,k))) return false;
  return !own(v,'tiles') || tileSet(v.tiles, tiles);
}
function threshold(v: JsonRecord) {
  const lo = v.threshold ?? null, hi = v.thresholdHigh ?? null;
  const between = (x,a,b) => Number.isSafeInteger(x) && x >= a && x <= b;
  if (v.kind === 'temperature') return (lo !== null || hi !== null) &&
    (lo === null || between(lo,-500,1500)) && (hi === null || between(hi,-500,1500)) &&
    (lo === null || hi === null || lo < hi);
  if (hi !== null) return false;
  switch (v.kind) {
    case 'back_online': case 'rebooted': return lo === null;
    case 'gone_quiet': case 'telemetry_stopped': return [3,6,12,24,48].includes(lo);
    case 'battery_low': return between(lo,2500,5000);
    case 'battery_falling': return [100,200,300].includes(lo);
    case 'clock': return [300,3600,86400].includes(lo);
    case 'observer_offline': return [30,60,180,360].includes(lo);
    case 'noise_high': return between(lo,-130,-50);
    default: return false;
  }
}
// Canonical identities from the pinned GET/PUT Atlas DTOs. Read-only
// resolved IDs never identify a removal; the radio public key does.
function pinIdentity(p: JsonRecord | undefined) {
  if (p?.kind === 'node' && key(p.publicKey)) return 'node:' + p.publicKey.toLowerCase();
  if (p?.kind === 'observer' && key(p.observerPublicKey)) return 'observer:' + p.observerPublicKey.toLowerCase();
}
function removalList(v: unknown): string[] | undefined {
  if (!Array.isArray(v) || v.length > 100 ||
      !v.every(x => typeof x === 'string' && /^(node|observer):[a-fA-F0-9]{64}$/.test(x))) return undefined;
  const normalized = v.map(x => x.toLowerCase());
  return new Set(normalized).size === normalized.length ? normalized : undefined;
}
// Compare against a fresh authenticated GET, not a document supplied by
// the model. The subsequent PUT still uses upstream's atomic revision check.
export function atlasPrecondition(current: JsonRecord, args: JsonRecord) {
  if (!current || !Number.isSafeInteger(current.revision) || !Array.isArray(current.pins)) return 'invalid_atlas';
  if (current.revision !== args.baseRevision) return 'atlas_conflict';
  const existing = current.pins.map(pinIdentity);
  const desired = args.pins.map(pinIdentity);
  if (existing.some(x => !x) || desired.some(x => !x) ||
      new Set(existing).size !== existing.length) return 'invalid_atlas';
  const acknowledged = removalList(args.removePins ?? []);
  if (!acknowledged) return 'atlas_removals_mismatch';
  const next = new Set(desired);
  const removed = existing.filter(id => !next.has(id));
  if (removed.length !== acknowledged.length || removed.some(id => !acknowledged.includes(id))) return 'atlas_removals_mismatch';
}
export function writeRequest(operation: string, v: JsonRecord): PersonalMutation | undefined {
  if (!v || v.confirm !== true) return undefined;
  if (operation === 'atlas_replace') {
    if (!object(v,['confirm','baseRevision','range','pins','removePins']) ||
        (own(v,'removePins') && !removalList(v.removePins)) || !Number.isSafeInteger(v.baseRevision) ||
        v.baseRevision < 0 || !['24h','3d','7d'].includes(v.range) ||
        !Array.isArray(v.pins) || v.pins.length > 100 || !v.pins.every(pin)) return undefined;
    const ids = v.pins.map(p => p.kind + ':' + (p.publicKey ?? p.observerPublicKey).toLowerCase());
    if (new Set(ids).size !== ids.length) return undefined;
    return { method:'PUT', path:'/me/atlas', body:{ baseRevision:v.baseRevision, range:v.range, pins:v.pins } };
  }
  if (operation === 'alert_upsert') {
    if (!object(v,['confirm','target','kind','threshold','thresholdHigh','enabled']) ||
        !object(v.target,['kind','publicKey']) || !['node','observer'].includes(v.target.kind) ||
        !key(v.target.publicKey) || !kinds.includes(v.kind) || typeof v.enabled !== 'boolean' || !threshold(v)) return undefined;
    const { confirm, ...body } = v;
    return { method:'PUT', path:'/me/alerts/rules', body };
  }
  if (operation === 'alert_delete') {
    if (!object(v,['confirm','id']) || !uuid(v.id)) return undefined;
    return { method:'DELETE', path:'/me/alerts/rules/' + uuid(v.id) };
  }
  if (operation === 'alert_channels') {
    if (!object(v,['confirm','email','push']) || !['email','push'].some(k => own(v,k)) ||
        ['email','push'].some(k => own(v,k) && typeof v[k] !== 'boolean')) return undefined;
    const { confirm, ...body } = v;
    return { method:'PUT', path:'/me/alerts/channels', body };
  }
}
