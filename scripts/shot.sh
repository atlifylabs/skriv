#!/usr/bin/env bash
set -euo pipefail
OUT="${1:?usage: shot.sh OUT.png}"
HERE="$(cd "$(dirname "$0")" && pwd)"
mkdir -p "$(dirname "$OUT")"
touch "$OUT"
cd /mnt/c
powershell.exe -NoProfile -ExecutionPolicy Bypass \
  -File "$(wslpath -w "$HERE/shot.ps1")" -Out "$(wslpath -w "$OUT")" | tr -d '\r'
