#!/bin/bash
# Builds build/release/XL Control Hub.app (menu bar only, LSUIElement) from the xl-control-hub-app
# binary, with the icon rendered from packaging/AppIcon.svg. Signed with "Avocado Local Signing"
# when codesign can use it, else ad hoc (prints which). Install with scripts/install-app.sh.
set -euo pipefail
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
VERSION=$(awk -F'"' '/^\[workspace.package\]/{w=1} w && /^version/{print $2; exit}' Cargo.toml)
APP="build/release/XL Control Hub.app"

cargo build -q --release -p xl-control-hub-app

rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp target/release/xl-control-hub-app "$APP/Contents/MacOS/xl-control-hub-app"
strip -S "$APP/Contents/MacOS/xl-control-hub-app"
sed "s/@VERSION@/$VERSION/g" packaging/Info.plist > "$APP/Contents/Info.plist"

# Icon: SVG -> 1024 px PNG (Quick Look) -> iconset -> icns. Missing tools only cost the icon.
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT
if qlmanage -t -s 1024 -o "$TMP" packaging/AppIcon.svg > /dev/null 2>&1 && [ -f "$TMP/AppIcon.svg.png" ]; then
  mkdir "$TMP/AppIcon.iconset"
  for size in 16 32 128 256 512; do
    sips -z $size $size "$TMP/AppIcon.svg.png" --out "$TMP/AppIcon.iconset/icon_${size}x${size}.png" > /dev/null
    sips -z $((size * 2)) $((size * 2)) "$TMP/AppIcon.svg.png" --out "$TMP/AppIcon.iconset/icon_${size}x${size}@2x.png" > /dev/null
  done
  iconutil -c icns "$TMP/AppIcon.iconset" -o "$APP/Contents/Resources/AppIcon.icns"
else
  echo "note: could not render the icon; bundle has none" >&2
fi

IDENTITY="Avocado Local Signing"
# Try the identity directly: it is self-signed, so `security find-identity -v` hides it.
if codesign --force --sign "$IDENTITY" "$APP" 2>/dev/null; then
  echo "signed with \"$IDENTITY\"" >&2
else
  echo "note: \"$IDENTITY\" unusable; signed ad hoc" >&2
  codesign --force --sign - "$APP"
fi
codesign --verify --strict "$APP"
echo "$APP"
