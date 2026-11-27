#!/usr/bin/env bash
# render-install.sh <out>: writes the install script (install.sh beside this) with the product's
# names, its GitHub repository (GITHUB_REPOSITORY, else the origin remote) and, when
# .github/release/signing.pub exists, the release key it checks SHA256SUMS.sig with.
. "$(dirname "$0")/lib.sh"

release=$(cd "$(dirname "$0")" && pwd)
repo=${GITHUB_REPOSITORY:-$(git -C "$release_root" remote get-url origin 2> /dev/null | sed -E 's#^(git@|https://)github\.com[:/]##; s#\.git$##')}
[[ "$repo" =~ ^[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+$ ]] || die "Set GITHUB_REPOSITORY to owner/name, not '$repo'."
key=
if [ -f "$release/signing.pub" ]; then
  key=$(grep -v -- '-----' "$release/signing.pub" | tr -d '\r\n ')
  [[ "$key" =~ ^[A-Za-z0-9+/=]+$ ]] || die "signing.pub is not a PEM public key."
fi
sed -e "s|@NAME@|$NAME|g" -e "s|@ID@|$ID|g" -e "s|@CLI@|$CLI|g" -e "s|@REPO@|$repo|g" -e "s|@SIGNING_KEY@|$key|g" \
  "$release/install.sh" > "$1.next"
chmod 755 "$1.next"
mv "$1.next" "$1"
