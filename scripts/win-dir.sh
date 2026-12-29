#!/usr/bin/env bash
set -euo pipefail
WIN_LOCAL="$(cmd.exe /c echo %LOCALAPPDATA% 2>/dev/null | tr -d '\r')"
echo "$(wslpath -u "$WIN_LOCAL")/Programs/Skriv"
