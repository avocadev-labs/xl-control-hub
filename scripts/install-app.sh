#!/bin/bash
# Replaces /Applications/XL Control Hub.app in place with the built bundle (one app, one copy) and
# starts it. Run scripts/build-app.sh first. A running copy is quit with SIGTERM first, which hands
# the controller back and frees hub.lock. Leaves no other copy behind.
set -euo pipefail
cd "$(dirname "$0")/.."
SRC="build/release/XL Control Hub.app"
DEST="/Applications/XL Control Hub.app"
BIN="Contents/MacOS/xl-control-hub-app"
[ -d "$SRC" ] || { echo "missing $SRC: run scripts/build-app.sh" >&2; exit 1; }

# Copy next to the destination first, then swap, so a failed copy leaves the old app in place.
NEW="$DEST.new"
rm -rf "$NEW"
ditto "$SRC" "$NEW"
if pkill -TERM -f "$DEST/$BIN"; then
  for _ in $(seq 1 50); do pgrep -f "$DEST/$BIN" > /dev/null || break; sleep 0.1; done
fi
rm -rf "$DEST"
mv "$NEW" "$DEST"
rm -rf "$SRC"
/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister -f "$DEST"
open "$DEST"
echo "installed $DEST"
