import { secret } from './secrets.mjs';

// Outbound OAuth requests are allowed only to exact, operator-configured
// HTTPS URLs. Never infer network destinations from registered clients.
function urls(value, { httpsOnly = true } = {}) {
  const values = (value ?? '').split(',').map(s => s.trim()).filter(Boolean);
  if (values.length > 32) throw new Error('Too many client policy URLs');
  for (const raw of values) {
    const url = new URL(raw);
    const loopback = ['127.0.0.1','[::1]','localhost'].includes(url.hostname);
    if (url.username || url.password || url.hash || url.href !== raw ||
        (url.protocol !== 'https:' && (httpsOnly || url.protocol !== 'http:' || !loopback))) {
      throw new Error('Client policy requires exact HTTPS URLs (loopback HTTP callbacks permitted)');
    }
  }
  return new Set(values);
}
export function clientPolicy(env) {
  const redirects = urls(env.BROKER_ALLOWED_CALLBACKS, { httpsOnly: false });
  const metadata = urls(env.BROKER_CIMD_URLS);
  const jwks = urls(env.BROKER_CIMD_JWKS_URLS);
  const mode = env.BROKER_DCR_MODE ?? 'disabled';
  if (!['disabled','restricted','protected'].includes(mode)) throw new Error('Invalid BROKER_DCR_MODE');
  const initialToken = secret(env, 'BROKER_DCR_INITIAL_ACCESS_TOKEN');
  if (mode === 'protected' && (!initialToken || !/^[A-Za-z0-9._~-]{32,256}$/.test(initialToken))) {
    throw new Error('Protected DCR requires a random initial access token');
  }
  if ((mode !== 'disabled' || metadata.size) && !redirects.size) {
    throw new Error('BROKER_ALLOWED_CALLBACKS is required for client registration');
  }
  if (mode === 'disabled' && !metadata.size) throw new Error('Configure CIMD or opt in to restricted/protected DCR');
  return { redirects, metadata, jwks, mode, initialToken };
}
const methods = new Set(['none','client_secret_basic','client_secret_post']);
export function validRegistration(body, policy) {
  if (!body || typeof body !== 'object' || Array.isArray(body)) return false;
  const { redirect_uris, grant_types, response_types, token_endpoint_auth_method } = body;
  const disallowed = ['sector_identifier_uri','jwks_uri','jwks','request_uris','backchannel_logout_uri',
    'backchannel_client_notification_endpoint','tls_client_certificate_bound_access_tokens',
    'post_logout_redirect_uris','require_pushed_authorization_requests'];
  return Array.isArray(redirect_uris) && redirect_uris.length > 0 && redirect_uris.length <= 8 &&
    redirect_uris.every(uri => policy.redirects.has(uri)) &&
    (!grant_types || (Array.isArray(grant_types) && grant_types.every(g => ['authorization_code','refresh_token'].includes(g)))) &&
    (!response_types || (Array.isArray(response_types) && response_types.every(r => r === 'code'))) &&
    methods.has(token_endpoint_auth_method ?? 'client_secret_basic') &&
    !disallowed.some(field => field in body);
}
export function validCimd(client, policy) {
  return policy.metadata.has(client.clientId) && Array.isArray(client.redirectUris) &&
    client.redirectUris.length > 0 && client.redirectUris.every(uri => policy.redirects.has(uri)) &&
    ['none','private_key_jwt'].includes(client.clientAuthMethod) &&
    !client.sectorIdentifierUri && (!client.jwksUri || policy.jwks.has(client.jwksUri));
}
export function metadataFetcher(policy, fetcher = fetch) {
  return async (input, options = {}) => {
    const raw = typeof input === 'string' ? input : input.href;
    if ((!policy.metadata.has(raw) && !policy.jwks.has(raw)) || options.method !== 'GET') {
      throw new Error('Remote OAuth metadata not allowlisted');
    }
    const response = await fetcher(raw, { ...options, redirect: 'error', signal: AbortSignal.timeout(2500) });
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
  };
}
