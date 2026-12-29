#!/usr/bin/env bash
set -euo pipefail
TEXT="${1:-}"
HERE="$(cd "$(dirname "$0")" && pwd)"
EXTRA=()
[ "${2:-}" = enter ] && EXTRA=(-Enter)
cd /mnt/c
powershell.exe -NoProfile -ExecutionPolicy Bypass \
  -File "$(wslpath -w "$HERE/type.ps1")" -Text "$TEXT" "${EXTRA[@]}" | tr -d '\r'
