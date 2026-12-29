#!/usr/bin/env bash
set -euo pipefail
X="${1:?usage: hittest.sh X Y}"
Y="${2:?usage: hittest.sh X Y}"
HERE="$(cd "$(dirname "$0")" && pwd)"
cd /mnt/c
powershell.exe -NoProfile -ExecutionPolicy Bypass \
  -File "$(wslpath -w "$HERE/hittest.ps1")" -X "$X" -Y "$Y" | tr -d '\r'
