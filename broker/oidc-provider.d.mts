// oidc-provider 9.15.1 does not publish TypeScript declarations. Its dynamic
// configuration/model interfaces are integrated at this boundary. Application
// claims, client metadata, grant and persistence contracts live in types.mts.
// The real provider integration tests exercise this adapter at runtime.
declare module 'oidc-provider' {
  const Provider: any;
  export default Provider;
  export const errors: { InvalidTarget: new () => Error };
}
