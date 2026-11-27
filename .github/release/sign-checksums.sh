#!/usr/bin/env bash
# sign-checksums.sh <dist>: signs <dist>/SHA256SUMS with the release's ed25519 key,
# RELEASE_SIGNING_KEY (PEM), into SHA256SUMS.sig (the raw 64-byte signature), which install.sh
# checks with the public key in signing.pub, as Hex's installer checks its Linux signatures
# (Hex's sign-linux.sh). One signature covers every file, since SHA256SUMS names them all. The
# signature is checked against signing.pub first, so a mismatched key fails the run before
# anything publishes. Without a key and signing.pub the release is unsigned; with only one of
# them it fails, since install.sh would then refuse the release or not check it.
. "$(dirname "$0")/lib.sh"

dist=$(posix "$1")
public="$(cd "$(dirname "$0")" && pwd)/signing.pub"
if [ -z "${RELEASE_SIGNING_KEY:-}" ] && [ ! -f "$public" ]; then
  echo "SHA256SUMS is not signed: there is no RELEASE_SIGNING_KEY and no .github/release/signing.pub." >> "${GITHUB_STEP_SUMMARY:-/dev/stderr}"
  exit 0
fi
[ -n "${RELEASE_SIGNING_KEY:-}" ] || die "signing.pub is committed, so install.sh requires SHA256SUMS.sig; add RELEASE_SIGNING_KEY to the release environment."
[ -f "$public" ] || die "RELEASE_SIGNING_KEY is set but .github/release/signing.pub is missing; commit its public key."
temporary=$(mktemp -d)
trap 'rm -rf "$temporary"' EXIT
(umask 077 && printf '%s\n' "$RELEASE_SIGNING_KEY" > "$temporary/key.pem")
openssl pkeyutl -sign -rawin -inkey "$temporary/key.pem" -in "$dist/SHA256SUMS" -out "$dist/SHA256SUMS.sig" ||
  die "Could not sign SHA256SUMS with RELEASE_SIGNING_KEY."
[ "$(wc -c < "$dist/SHA256SUMS.sig" | tr -d ' ')" = 64 ] || die "The signature of SHA256SUMS is not 64 bytes."
openssl pkeyutl -verify -rawin -pubin -inkey "$public" -in "$dist/SHA256SUMS" -sigfile "$dist/SHA256SUMS.sig" > /dev/null ||
  die "RELEASE_SIGNING_KEY does not match signing.pub, the key install.sh trusts."
echo "Signed SHA256SUMS ($(sha256 "$dist/SHA256SUMS" | cut -c1-64))."
