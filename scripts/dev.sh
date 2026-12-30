#!/usr/bin/env bash
# Cross-compile Skriv Desktop for Windows from WSL2 via cargo xwin, copy to Windows, and optionally launch.
#   scripts/dev.sh [debug|release] [run|no-run]
set -euo pipefail
cd "$(dirname "$0")/.."

if [ -f .env.local ]; then
  set -a
  # shellcheck disable=SC1091
  source .env.local
  set +a
fi

PROFILE="${1:-debug}"
RUN="${2:-run}"
TARGET=x86_64-pc-windows-msvc

export PATH="/usr/lib/llvm-18/bin:$PATH"

if [ "$PROFILE" = release ]; then
  cargo xwin build --release --target "$TARGET" -p skriv-desktop
else
  cargo xwin build --target "$TARGET" -p skriv-desktop
fi

DEST="$(scripts/win-dir.sh)"
mkdir -p "$DEST"

taskkill.exe /IM skriv.exe /F >/dev/null 2>&1 || true
sleep 0.3
cp "target/$TARGET/$PROFILE/skriv-desktop.exe" "$DEST/skriv.exe"
echo "Installed to $DEST/skriv.exe"

if [ "$RUN" = run ]; then
  cd "$DEST"
  exec ./skriv.exe
fi
