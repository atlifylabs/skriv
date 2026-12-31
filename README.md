# Skriv

> **Write** (*skriv*) · Minimal E-Ink SMS and MMS for the Mudita Kompakt, paired peer-to-peer over Iroh 1.7 to a native GPUI desktop client with live Loro CRDT draft sync.

[atlify.com/skriv](https://atlify.com/skriv) · [Releases](https://github.com/atlifylabs/skriv/releases/latest) · [Relay Status](https://atlify.com/status) · `Apache-2.0`

---

## Architecture

| Component | Stack | Responsibility |
|---|---|---|
| `crates/skriv-proto` | Rust + Postcard | Wire protocol (`/atlify/skriv/sync/1`), MMS PDU codec, SMS reaction folding |
| `crates/skriv-store` | Rust + SQLite + Loro 1.21 | Local message/attachment store, FTS5 search, CRDT draft sync |
| `crates/skriv-sync` | Rust + `atlify-net` + Iroh 1.7 | Encrypted P2P sync server/client, QR pairing, offline outbox |
| `crates/skriv-ffi` | Rust + BoltFFI 0.32 | JNI bindings bridging `skriv-sync` into Android |
| `crates/skriv-desktop` | Rust + `atlify-gpui` + `atlify-updater` | Native Windows, macOS, and Linux desktop client |
| `android/` | Kotlin + Compose + MMD | Default SMS/MMS app (`com.atlify.skriv`, Android 12+) |

## Quickstart

Local Rust builds use [`mr-boxington`](https://github.com/jdx/mr-boxington) (`mbx`) to share compiled artifacts across Atlify repositories. Standard `cargo` works as well.

```bash
# Rust tests (includes live Iroh + Loro CRDT sync tests)
mbx test --workspace
mbx clippy --workspace --all-targets -- -D warnings

# Desktop release binary
mbx build --release -p skriv-desktop

# Android APK (requires Android NDK 27, BoltFFI CLI, Gradle)
./scripts/pack-android.sh
(cd android && gradle testReleaseUnitTest)
```

## Technical Notes

- **Relays & Direct mode:** Official builds connect to `relay-us-west.atlify.com` and `relay-eu-central.atlify.com` using `ATLIFY_RELAY_TOKEN` for NAT discovery before upgrading to direct QUIC. Enabling **Local / Direct only** disables relays completely; source builds without a token fall back to Iroh's public default relays.
- **MuditaOS DuraSpeed:** For reliable background SMS delivery on Mudita Kompakt, allow Skriv under **Settings > Background delivery > Open DuraSpeed**.
- **macOS unsigned builds:** Release DMGs are ad-hoc signed. If Gatekeeper flags first launch, allow it in **System Settings > Privacy & Security** or run `xattr -cr /Applications/Skriv.app`.
- **Local SDK linking:** Run `../standards/scripts/link-local.sh on` to develop against a sibling `../sdk` checkout (`off` before committing).
- **Screenshots:** Stored under `docs/screenshots/` for [atlify.com/skriv](https://atlify.com/skriv).

## License

Apache-2.0. See [LICENSE](./LICENSE).
