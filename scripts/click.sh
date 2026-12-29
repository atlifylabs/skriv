#!/usr/bin/env bash
set -euo pipefail
X="${1:?usage: click.sh X Y [move]}"
Y="${2:?usage: click.sh X Y [move]}"
HERE="$(cd "$(dirname "$0")" && pwd)"
EXTRA=()
[ "${3:-}" = move ] && EXTRA=(-MoveOnly)
cd /mnt/c
powershell.exe -NoProfile -ExecutionPolicy Bypass \
  -File "$(wslpath -w "$HERE/click.ps1")" -X "$X" -Y "$Y" "${EXTRA[@]}" | tr -d '\r'
