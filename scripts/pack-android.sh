#!/usr/bin/env bash
# Rebuild Rust BoltFFI native libraries for Android and assemble release APK.
set -euo pipefail
cd "$(dirname "$0")/.."

if [ -f .env.local ]; then
  set -a
  # shellcheck disable=SC1091
  source .env.local
  set +a
fi

if [ -z "${ANDROID_NDK_HOME:-}" ]; then
  if [ -n "${ANDROID_HOME:-}" ] && [ -d "$ANDROID_HOME/ndk/27.1.12297006" ]; then
    export ANDROID_NDK_HOME="$ANDROID_HOME/ndk/27.1.12297006"
  elif [ -d "$HOME/.local/opt/android-sdk/ndk/27.1.12297006" ]; then
    export ANDROID_NDK_HOME="$HOME/.local/opt/android-sdk/ndk/27.1.12297006"
  fi
fi
BOLTFFI_BIN="boltffi"
if [ -x "$HOME/.local/opt/boltffi-0.32.1/bin/boltffi" ]; then
  BOLTFFI_BIN="$HOME/.local/opt/boltffi-0.32.1/bin/boltffi"
fi
(cd crates/skriv-ffi && "$BOLTFFI_BIN" pack android --release)
GRADLE_BIN=$(command -v gradle || echo "$HOME/.local/bin/gradle")
(cd android && "$GRADLE_BIN" testReleaseUnitTest assembleRelease)
echo "APK: $(pwd)/android/app/build/outputs/apk/release/app-release.apk"
