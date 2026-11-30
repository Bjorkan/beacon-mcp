# OAuth Phase 4 — personal account end-to-end gate

This stack follows #186 (reads), #187 (writes) and incorporates #185's
independent broker/gateway TLS verification. The purpose is to verify the
actual feature: using a user's OAuth grant to manage Atlas and Alerts.

The release binary calls the actual provider-backed broker through a
loopback HTTPS proxy. A disposable CA is installed only on the CI runner.
The broker's real Beacon HTTP adapter calls a stateful simulated upstream,
which validates the fixed HTTP method, path, native bearer credential and
absence of cookies. Browser identity/session creation uses a fixture; actual
Beacon account login, external reverse proxy and ChatGPT remain live
acceptance tasks.

The required release quality job runs public-only, personal-read and
personal-write grants via both DCR and signed CIMD, checking tool discovery,
scope isolation, real mutations, read-back, Atlas revision conflict,
refresh/restart/revocation, denied public/refresh/native tokens and credential
isolation. Public-only grants still expose exactly 14 tools. No real user
credentials or production writes are involved. The previous SSE gate remains.

Run on a disposable runner using `sh tests/oauth/run.sh` after building the
release binary. Ordinary broker tests also exercise the real native adapter
against the stateful fixture without starting Rust. The test gate can be reverted independently of the compatibility fix.

Additional durable-vault tests use two distinct account grants in the same
encrypted database to verify cross-account rejection, isolated mutations,
revocation before dispatch and discarding reads revoked in flight.

A separate signed CIMD grant with all five resource scopes (public plus four
personal scopes) must expose exactly 20 tools and manage both API families
with the same token. The test renames an Atlas pin, checks the corresponding
Alerts target name, rejects a stale revision and verifies both API families
remain accessible after refresh and broker restart.

## MCP client compatibility

Personal tool success results now provide the same bounded account envelope
as structuredContent and JSON text content. A text-only MCP client otherwise
received only a generic success sentence and could not read pins, revisions
or rule IDs safely. Both representations carry the same already-authorized
and projected DTO; there is no added access, cache or upstream request. This
is a deliberate personal-tool exception to the compact public text fallback.
The integration suite verifies exact parity and credential exclusion.

Atlas replacement additionally verifies the exact explicit removal list against
the authenticated current Atlas. Stale revisions and implicit removals are
rejected before dispatch, while upstream still enforces the atomic revision
check. Broker and gateway tests cover accepted explicit removal, denied
implicit removal and stale revision without mutation.
