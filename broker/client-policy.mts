import { Resolver } from 'node:dns/promises';
import { request as httpsRequest } from 'node:https';
import type { RequestOptions } from 'node:https';
import { BlockList, isIP } from 'node:net';

import type { ClientMetadata, MetadataPolicy, JsonRecord, MetadataFetch, Resolver as ResolveAddresses, PinnedAddress } from './types.mts';
const LOOPBACK = new Set(['127.0.0.1','[::1]','localhost']);
const invalidRaw = /[\x00-\x20\x7f\\]/;
const reservedQuery = new Set(['code','state','iss','error','error_description','error_uri','response']);
function parseUrl(raw: unknown): URL | undefined {
  if (typeof raw !== 'string' || raw.length > 2048 || invalidRaw.test(raw) || raw.includes('#')) return;
  try {
    const url = new URL(raw);
    if (url.username || url.password || url.href !== raw) return;
    return url;
  } catch { return; }
}
export function safeRedirect(raw: unknown): boolean {
  const url = parseUrl(raw);
  return !!url && (url.protocol === 'https:' ||
    (url.protocol === 'http:' && LOOPBACK.has(url.hostname))) &&
    ![...url.searchParams.keys()].some(k => reservedQuery.has(k));
}
function loopbackIdentity(raw: string): string | undefined {
  if (!safeRedirect(raw)) return;
  const url = new URL(raw);
  if (url.protocol !== 'http:' || !LOOPBACK.has(url.hostname)) return;
  url.port = '';
  return url.href;
}
// The provider remains authoritative for exact redirect matching and the
// native-client port exception. No operator-maintained callback allowlist.
export function interactionRedirect(client: ClientMetadata | undefined, raw: string) {
  return !!client && safeRedirect(raw) && client.redirectUriAllowed(raw);
}

// Only canonical public DNS HTTPS URLs are eligible for outbound retrieval.
// This intentionally excludes IP literals, custom ports and local DNS names.
export function remoteUrl(raw: unknown, policy?: MetadataPolicy): URL | undefined {
  const url = parseUrl(raw);
  if (!url || url.protocol !== 'https:' || url.port || !url.hostname.includes('.') ||
      isIP(url.hostname.replace(/^\[|\]$/g,'')) ||
      /(?:^|\.)(?:localhost|local|internal|lan|home|test|invalid|onion|arpa)$/i.test(url.hostname) ||
      url.hostname.endsWith('.') || policy?.blockedOrigins?.has(url.origin)) return;
  return url;
}
export function isCimdId(id: string, policy?: MetadataPolicy) {
  const url = remoteUrl(id, policy);
  return !!url && url.pathname !== '/';
}
const methods = new Set(['none','client_secret_basic','client_secret_post']);
const disallowed = ['sector_identifier_uri','request_uris','backchannel_logout_uri',
  'backchannel_client_notification_endpoint','tls_client_certificate_bound_access_tokens',
  'post_logout_redirect_uris','require_pushed_authorization_requests'];
export function validRegistration(body: JsonRecord) {
  if (!body || typeof body !== 'object' || Array.isArray(body)) return false;
  const { redirect_uris, grant_types, response_types, token_endpoint_auth_method, application_type } = body;
  return Array.isArray(redirect_uris) && redirect_uris.length > 0 && redirect_uris.length <= 8 &&
    redirect_uris.every(safeRedirect) &&
    (!application_type || ['native','web'].includes(application_type)) &&
    (!grant_types || (Array.isArray(grant_types) && grant_types.every(g => ['authorization_code','refresh_token'].includes(g)))) &&
    (!response_types || (Array.isArray(response_types) && response_types.every(r => r === 'code'))) &&
    methods.has(token_endpoint_auth_method ?? 'client_secret_basic') &&
    ![...disallowed,'jwks_uri','jwks'].some(field => field in body);
}
// Native public clients often omit application_type in DCR. Supply the
// standards-compatible server default only for an all-loopback callback set.
export function normalizeNative(body: JsonRecord) {
  if (body && !body.application_type && body.token_endpoint_auth_method === 'none' &&
      Array.isArray(body.redirect_uris) && body.redirect_uris.length &&
      body.redirect_uris.every(uri => loopbackIdentity(uri))) body.application_type = 'native';
  return body;
}
export function validCimd(client: ClientMetadata, policy: MetadataPolicy) {
  return isCimdId(client.clientId, policy) && Array.isArray(client.redirectUris) &&
    client.redirectUris.length > 0 && client.redirectUris.length <= 8 &&
    client.redirectUris.every(safeRedirect) &&
    ['none','private_key_jwt'].includes(client.clientAuthMethod) &&
    !client.sectorIdentifierUri && (!client.jwksUri || !!remoteUrl(client.jwksUri, policy));
}

// Reject special-use/non-global ranges, including IPv4-mapped IPv6, NAT64,
// documentation, transition and multicast addresses. Only ordinary global
// unicast IPv6 (2000::/3) is permitted.
const blocked = new BlockList();
for (const [ip,prefix] of [['0.0.0.0',8],['10.0.0.0',8],['100.64.0.0',10],['127.0.0.0',8],
  ['169.254.0.0',16],['172.16.0.0',12],['192.0.0.0',24],['192.0.2.0',24],['192.88.99.0',24],
  ['192.168.0.0',16],['198.18.0.0',15],['198.51.100.0',24],['203.0.113.0',24],['224.0.0.0',3]] as const) {
  blocked.addSubnet(ip,prefix,'ipv4');
}
const globalV6 = new BlockList();
globalV6.addSubnet('2000::',3,'ipv6');
for (const [ip,prefix] of [['2001::',23],['2001:db8::',32],['2002::',16],['3fff::',20]] as const) {
  blocked.addSubnet(ip,prefix,'ipv6');
}
export function publicAddress(ip: string): boolean {
  const family = isIP(ip);
  return family === 4 ? !blocked.check(ip,'ipv4') :
    family === 6 && globalV6.check(ip,'ipv6') && !blocked.check(ip,'ipv6');
}
async function resolvePublic(host: string): Promise<string[]> {
  // c-ares resolution has its own short deadline, not an unbounded OS lookup.
  const resolver = new Resolver({timeout:1000,tries:1});
  const resolve = async family => {
    try { return await (family === 4 ? resolver.resolve4(host) : resolver.resolve6(host)); }
    catch (e) { if (['ENODATA','ENOTFOUND'].includes(e.code)) return []; throw e; }
  };
  return (await Promise.all([resolve(4),resolve(6)])).flat();
}
export async function pinnedTarget(host: string, resolve: ResolveAddresses = resolvePublic): Promise<PinnedAddress> {
  const ips = await resolve(host);
  if (!Array.isArray(ips) || !ips.length || ips.length > 32 || !ips.every(publicAddress)) {
    throw new Error('OAuth metadata address is not public');
  }
  return { address:ips[0], family:isIP(ips[0]) as 4 | 6 };
}
// Connect to the checked address without a second DNS lookup. TLS still
// verifies the original DNS hostname. No redirects, forwarded credentials,
// custom proxy, compressed response or connection reuse.
// The resolver and dialer parameters are solely for deterministic offline tests;
// the production caller uses the fixed defaults.
export async function publicHttps(raw: string, {signal}: {signal: AbortSignal}, resolve: ResolveAddresses = resolvePublic, dial = httpsRequest): Promise<Response> {
  const url = new URL(raw);
  const target = await pinnedTarget(url.hostname, resolve);
  signal.throwIfAborted();
  return new Promise((resolve,reject) => {
    // Node's HTTPS implementation accepts the net connection options even
    // though RequestOptions does not declare autoSelectFamily.
    const requestOptions: RequestOptions & { autoSelectFamily: boolean } = {
      method:'GET', agent:false, family:target.family, autoSelectFamily:false,
      lookup:(_hostname, options, cb) => options.all ? cb(null,[target]) : cb(null,target.address,target.family),
      servername:url.hostname, rejectUnauthorized:true, signal, maxHeaderSize:8192,
      headers:{Accept:'application/json','Accept-Encoding':'identity'},
    };
    const req = dial(url, requestOptions, res => {
      if (res.statusCode !== 200 || (res.headers['content-encoding'] && res.headers['content-encoding'] !== 'identity')) {
        res.destroy(); reject(new Error('OAuth metadata unavailable')); return;
      }
      const chunks = [];
      let size = 0;
      res.on('data', chunk => {
        size += chunk.length;
        if (size > 32768) { res.destroy(); reject(new Error('OAuth metadata too large')); }
        else chunks.push(chunk);
      });
      res.on('error',reject);
      res.on('aborted',() => reject(new Error('OAuth metadata interrupted')));
      res.on('end',() => resolve(new Response(Buffer.concat(chunks), {
        status:200, headers:{'content-type':res.headers['content-type'] ?? 'application/json',
          'cache-control':res.headers['cache-control'] ?? 'no-store'},
      })));
    });
    req.on('error',reject);
    req.end();
  });
}
export function metadataFetcher(policy: MetadataPolicy, fetcher: MetadataFetch = publicHttps) {
  let pending = 0, attempts = 0, started = Date.now();
  return async (input: string | URL, options: RequestInit = {}): Promise<Response> => {
    const raw = typeof input === 'string' ? input : input.href;
    if (!remoteUrl(raw,policy) || options.method !== 'GET') {
      throw new Error('Unsafe remote OAuth metadata URL or method');
    }
    if (Date.now() - started >= 60000) { started = Date.now(); attempts = 0; }
    if (++attempts > 120 || pending >= 8) throw new Error('OAuth metadata fetch budget exhausted');
    pending++;
    try {
      const response = await fetcher(raw, {method:'GET',headers:{Accept:'application/json'},redirect:'error',signal:AbortSignal.timeout(3500)});
      if (response.status !== 200 || !response.body) {
        await response.body?.cancel();
        throw new Error('Remote OAuth metadata unavailable');
      }
      const chunks = [];
      let size = 0;
      const reader = response.body.getReader();
      try {
        for (;;) {
          const { value, done } = await reader.read();
          if (done) break;
          size += value.length;
          if (size > 32768) throw new Error('Remote OAuth metadata too large');
          chunks.push(value);
        }
      } finally { await reader.cancel().catch(() => {}); }
      return new Response(Buffer.concat(chunks), { status: 200, headers: response.headers });
    } finally { pending--; }
  };
}
