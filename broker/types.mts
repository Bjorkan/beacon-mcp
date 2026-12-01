// Application-owned contracts. OAuth library payloads and projected upstream
// JSON are dynamic at the trust boundary; runtime validators remain mandatory.
export type JsonRecord = Record<string, any>;
export interface NativeSession { subject: string; token: string; expires: number }
export interface BeaconGrant extends NativeSession { grantId: string; upstreamExpires: number; revoked?: boolean; lastAttempt?: number }
export interface BeaconRequest { session?: string; bearer?: string; body?: JsonRecord; logout?: boolean; personal?: boolean }
export type PersonalOperation = 'atlas' | 'alerts';
export type PersonalMutation = { method: 'PUT'; path: '/me/atlas' | '/me/alerts/rules' | '/me/alerts/channels'; body: JsonRecord } |
  { method: 'DELETE'; path: string; body?: never };
export type MutationResult = { status: 200; data: { applied: boolean }; error?: never } |
  { status: 403 | 404 | 409 | 412 | 422 | 429 | 503; error: string; data?: never };
export interface MetadataPolicy { blockedOrigins?: ReadonlySet<string> }
export interface ClientMetadata { clientId: string; redirectUris: string[]; applicationType?: string; clientAuthMethod: string;
  sectorIdentifierUri?: string; jwksUri?: string; clientIdMetadataDocument?: boolean; clientName?: string;
  redirectUriAllowed(value: string): boolean }
export type MetadataFetch = (url: string, options: { method: 'GET'; headers: Record<string,string>; redirect: 'error'; signal: AbortSignal }) => Promise<Response>;
export type Resolver = (host: string) => Promise<string[]>;
export interface PinnedAddress { address: string; family: 4 | 6 }
export interface BrokerConfig { beaconOrigin: string; issuer: string; resource: string; clientId: string; secret: string;
  grantDays: number; personal: boolean; personalWrite: boolean; policy: MetadataPolicy; allowed(id: string): boolean }
export interface DatabaseOptions { directory: string | undefined; key: string | undefined; issuer: string; resource: string;
  now?: () => number; maxBytes?: number; replayBytes?: number; limits?: Record<string, number> }
export interface DurableAdapter<T extends JsonRecord> {
  upsert(id: string, payload: T, expiresIn?: number): Promise<void>;
  insert(id: string, payload: T, expiresIn?: number): Promise<void>;
  find(id: string): Promise<T | undefined>; findByUid(uid: string): Promise<T | undefined>; findByUserCode(code: string): Promise<T | undefined>;
  list(): Promise<T[]>; mutate(id: string, update: (record: T) => T): Promise<T | undefined>;
  consume(id: string): Promise<void>; destroy(id: string): Promise<unknown>; revokeByGrantId(grantId: string): Promise<unknown>;
}
export interface BrokerDatabase {
  adapter<T extends JsonRecord = JsonRecord>(model: string): DurableAdapter<T>;
  cookieKey: string; jwk: JsonRecord;
  status(): Promise<unknown>; invalidateAuthorizations(): Promise<void>; promoteClient(id: string): Promise<void>;
  ready(): Promise<boolean>; close(): Promise<void>;
}
export interface AccessToken { isValid: boolean; kind: string; accountId: string; grantId: string; clientId: string;
  aud: string | string[]; scope: string; isSenderConstrained(): boolean }
export interface OAuthGrant { isExpired: boolean; clientId: string; accountId: string; getResourceScope(resource: string): string }
export type AuthResult = { insufficient: true; grantId?: never; subject?: never } | { insufficient?: false; grantId: string; subject: string };
