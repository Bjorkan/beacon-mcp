#!/bin/sh
# Offline CI fixture. Requires a built gateway, Node, OpenSSL and an isolated
# Linux runner. No production endpoints or credentials. Do not use on a host.
set -eu
root="$(CDPATH= cd -- "$(dirname -- "$0")/../.." && pwd)"
binary="$root/target/release/beacon-mcp"
test -x "$binary"
tmp="$(mktemp -d)"
ca="/usr/local/share/ca-certificates/beacon-mcp-ci-$(basename "$tmp").crt"
cleanup() {
  sudo rm -f "$ca"
  sudo update-ca-certificates >/dev/null
  rm -rf "$tmp"
}
trap cleanup EXIT
umask 077
openssl req -x509 -newkey rsa:2048 -nodes -days 1 -subj '/CN=Beacon MCP offline test CA' \
  -addext 'basicConstraints=critical,CA:TRUE' -addext 'keyUsage=critical,keyCertSign,cRLSign' \
  -keyout "$tmp/ca.key" -out "$tmp/ca.crt" >/dev/null 2>&1
openssl req -new -newkey rsa:2048 -nodes -subj '/CN=127.0.0.1' \
  -keyout "$tmp/server.key" -out "$tmp/server.csr" >/dev/null 2>&1
printf '%s\n' 'basicConstraints=critical,CA:FALSE' 'keyUsage=critical,digitalSignature,keyEncipherment' \
  'extendedKeyUsage=serverAuth' 'subjectAltName=IP:127.0.0.1' > "$tmp/extensions"
openssl x509 -req -in "$tmp/server.csr" -CA "$tmp/ca.crt" -CAkey "$tmp/ca.key" \
  -CAcreateserial -days 1 -extfile "$tmp/extensions" -out "$tmp/server.crt" >/dev/null 2>&1
# Real system trust; no insecure TLS flag or production configuration change.
sudo install -m 0644 "$tmp/ca.crt" "$ca"
sudo update-ca-certificates >/dev/null
export BEACON_MCP_INTEGRATION_BINARY="$binary"
export OAUTH_TEST_CERT="$tmp/server.crt"
export OAUTH_TEST_KEY="$tmp/server.key"
cd "$root/broker"
npm ci --ignore-scripts --no-audit --no-fund
node --experimental-strip-types --test --test-timeout=90000 server.test.mts
