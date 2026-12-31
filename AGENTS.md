# Skriv — Repository Agent Rules

Follow [`atlifylabs/standards`](https://github.com/atlifylabs/standards) (`AGENTS.md`, `VERSIONING.md`, `design/EINK.md`, `design/DESKTOP-GPUI.md`, `rfcs/RFC-0001..0003`).

## Quick Facts
- **License:** Apache-2.0
- **Android `applicationId`:** `com.atlify.skriv` (deterministic `versionCode = MAJOR*1_000_000 + MINOR*1_000 + PATCH`)
- **Shared Platform:** Consumes `atlifylabs/sdk` (`atlify-net`, `atlify-gpui`, `atlify-updater`) and supports local live-linking via `../standards/scripts/link-local.sh on` and Gradle composite build (`../../android`).
- **Build & Test:** `mbx test --workspace` (Rust) and `cd android && gradle testReleaseUnitTest` (Android).
- **Privacy:** Commit strictly as `kongeskog <330192975+kongeskog@users.noreply.github.com>`. Never log SMS/MMS message bodies, phone numbers, or contact names. Never commit `.env.local`, `release.keystore`, or `ATLIFY_RELAY_TOKEN`.
