# AGENTS.md — `atlifylabs/skriv`

Inherits global rules from [`../standards/AGENTS.md`](../standards/AGENTS.md) and visual tokens from [`../standards/DESIGN.md`](../standards/DESIGN.md).

## Build & Test
- Rust workspace: `cargo fmt --all -- --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` (or via `mbx`).
- Android FFI: pin `boltffi` `0.32.1` (`cd crates/skriv-ffi && boltffi pack android --release` with `ANDROID_NDK_HOME` and `aarch64-linux-android` + `x86_64-linux-android` installed on the repo's `rust-toolchain.toml` toolchain).
- Android tests: `cd android && gradle :skriv-ui:testReleaseUnitTest :app:testDebugUnitTest :app:assembleDebug`.

## Repo Invariants
- Android package ID is `com.atlify.skriv` (installs side-by-side with legacy `com.kongeskog.skriv`).
- Use `DemoActivity` (`--es screen list|chat|group|settings|sync --ez dark true|false`) for device verification and screenshots; never capture real SMS threads.
- Keep `BarPrimary` outlined (`2dp` border, `palette.canvas` fill), Settings as an open-line gear icon, and `QrCodeView` black-on-white inside a white quiet zone.
