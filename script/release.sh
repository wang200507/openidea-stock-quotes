#!/usr/bin/env bash
#
# Build, verify and sign a release package.
#
# The point of this script is the check in the middle. `openidea-plugin pack`
# reads dist/plugin.wasm, while a plain `cargo build --target wasm32-wasip2`
# only writes target/. Running the two out of order silently ships the previous
# binary — that is exactly how 0.2.2 and the first 0.2.3 ended up with a 0.2.0
# component inside. This script refuses to pack in that case.
#
#   OPENIDEA_PLUGIN_KEY=/path/to/publisher.key ./script/release.sh
#
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

KEY="${OPENIDEA_PLUGIN_KEY:-}"
if [ -z "$KEY" ]; then
  echo "OPENIDEA_PLUGIN_KEY is not set (path to the publisher private key)." >&2
  exit 2
fi
if [ ! -f "$KEY" ]; then
  echo "key not found: $KEY" >&2
  exit 2
fi

manifest_value() {
  sed -n "s/^$1 *= *\"\(.*\)\"/\1/p" plugin.toml | head -1
}

ID="$(manifest_value id)"
VERSION="$(manifest_value version)"
WASM_REL="$(manifest_value wasm)"
PUBLISHER="${OPENIDEA_PUBLISHER:-${ID%%.*}}"
TARGET="target/wasm32-wasip2/release/$(grep -m1 '^name' Cargo.toml | sed 's/.*"\(.*\)"/\1/' | tr '-' '_').wasm"

if [ -z "$ID" ] || [ -z "$VERSION" ]; then
  echo "cannot read id/version from plugin.toml" >&2
  exit 1
fi

echo "==> build (writes $WASM_REL)"
openidea-plugin build .

echo "==> verify the packed binary is the freshest build"
if [ ! -f "$TARGET" ]; then
  echo "refusing to pack: $TARGET is missing, run cargo build first" >&2
  exit 1
fi
fresh="$(sha256sum "$TARGET" | cut -d' ' -f1)"
built="$(sha256sum "$WASM_REL" | cut -d' ' -f1)"
if [ "$fresh" != "$built" ]; then
  echo "refusing to pack: $WASM_REL does not match the build output" >&2
  echo "  build: $fresh" >&2
  echo "  dist : $built" >&2
  echo "run 'openidea-plugin build .' and try again" >&2
  exit 1
fi
echo "    ok $built"

echo "==> sign $ID $VERSION"
OUT="dist/$ID-$VERSION.oiplugin"
openidea-plugin pack . --key "$KEY" --publisher "$PUBLISHER" --out "$OUT"

echo "==> verify the package carries the same binary and its view files"
inner="$(unzip -p "$OUT" "$WASM_REL" | sha256sum | cut -d' ' -f1)"
if [ "$inner" != "$built" ]; then
  echo "package wasm does not match the build: $inner" >&2
  exit 1
fi
listing="$(unzip -l "$OUT")"
while read -r page; do
  [ -z "$page" ] && continue
  if ! printf '%s\n' "$listing" | grep -q " $page\$"; then
    echo "package is missing the view file $page" >&2
    exit 1
  fi
done < <(sed -n 's/^web *= *"\(.*\)"/\1/p' plugin.toml)

openidea-plugin check "$OUT" > /dev/null
echo "    ok"

printf '\nversion %s\nfile    %s\nbytes   %s\nsha256  %s\n' \
  "$VERSION" "$OUT" "$(stat -c%s "$OUT")" "$(sha256sum "$OUT" | cut -d' ' -f1)"
