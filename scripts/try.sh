#!/usr/bin/env bash
# Launch Skriv Desktop against a clean throw-away profile in %TEMP%\skriv-test
set -euo pipefail
cd "$(dirname "$0")/.."
DEST="$(scripts/win-dir.sh)"
WIN() { (cd /mnt/c && cmd.exe /c "echo $1" 2>/dev/null | tr -d '\r'); }
TEST="$(wslpath "$(WIN %TEMP%)")/skriv-test"
if [ "${1:-}" = "--reset" ]; then
  rm -rf "$TEST"
fi
mkdir -p "$TEST/data"

(cd /mnt/c && taskkill.exe /IM skriv.exe /F >/dev/null 2>&1) || true
sleep 0.3

export SKRIV_DATA_DIR="$TEST/data"
export WSLENV="SKRIV_DATA_DIR/p"
cd "$DEST"
exec ./skriv.exe
