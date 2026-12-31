# Skriv

Minimal E-Ink SMS and MMS for the Mudita Kompakt, paired peer-to-peer over Iroh 1.7 to a native GPUI desktop client for Windows, macOS, and Linux.

- **Website & screenshots:** [atlify.com/skriv](https://atlify.com/skriv)
- **Releases:** [github.com/atlifylabs/skriv/releases](https://github.com/atlifylabs/skriv/releases/latest)
- **Relay status:** [status.atlify.com](https://status.atlify.com)
- **License:** Apache-2.0

Screenshot assets are stored under `docs/screenshots/` for the website and release notes.

## Architecture

| Component | Stack | Role |
|---|---|---|
| `crates/skriv-proto` | Rust + Postcard | Wire protocol (`/atlify/skriv/sync/1`), MMS PDU codec, SMS reaction folding |
| `crates/skriv-store` | Rust + SQLite + Loro 1.21 | Local message and attachment store, FTS5 search, CRDT draft sync |
| `crates/skriv-sync` | Rust + `atlify-net` + Iroh 1.7 | Encrypted P2P sync server/client, QR pairing, offline outbox |
| `crates/skriv-ffi` | Rust + BoltFFI 0.32 | JNI bindings bridging `skriv-sync` into Android |
| `crates/skriv-desktop` | Rust + `atlify-gpui` + `atlify-updater` | Native Windows, macOS, and Linux desktop client |
| `android/` | Kotlin + Compose + MMD | Default SMS/MMS app (`com.atlify.skriv`, Android 12+) |

## Build & Test

Local builds use [`mr-boxington`](https://github.com/jdx/mr-boxington) (`mbx`) to share compiled Rust artifacts across Atlify repositories. Standard `cargo` works as well.

```bash
# Rust workspace tests (includes live Iroh + Loro CRDT sync tests)
mbx test --workspace

# Lint
mbx clippy --workspace --all-targets -- -D warnings

# Desktop release binary
mbx build --release -p skriv-desktop

# Android APK (requires Android NDK 27, BoltFFI CLI, Gradle)
./scripts/pack-android.sh

# Android release unit tests
(cd android && gradle testReleaseUnitTest)
```

### Linking local `atlifylabs/sdk`

To develop against a sibling `../sdk` checkout, run `../standards/scripts/link-local.sh on` (and `off` before committing).

## Relays & Direct Mode

Official builds connect to the dual-region Atlify Iroh 1.7 relays (`relay-us-west.atlify.com`, `relay-eu-central.atlify.com`) using `ATLIFY_RELAY_TOKEN` for NAT traversal and encrypted fallback before upgrading to direct QUIC.

- Enabling **Local / Direct only** in Settings disables relays completely.
- Source builds without `ATLIFY_RELAY_TOKEN` fall back cleanly to Iroh's public default relays (or custom `ATLIFY_RELAYS`).

## Platform Notes

- **MuditaOS DuraSpeed:** For reliable background SMS delivery on Mudita Kompakt, allow Skriv in **Settings > Background delivery > Open DuraSpeed**.
- **macOS unsigned builds:** Release DMGs are ad-hoc signed. If Gatekeeper flags the app on first launch, allow it in **System Settings > Privacy & Security** or run `xattr -cr /Applications/Skriv.app`.

## License

Apache-2.0. See [LICENSE](LICENSE).
