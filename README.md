# <picture><source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/atlifylabs/standards/main/assets/logos/skriv-dark.svg"><img src="https://raw.githubusercontent.com/atlifylabs/standards/main/assets/logos/skriv-light.svg" width="40" height="40" align="center" alt=""></picture> Skriv

> **Write** (*skriv*) · Minimal E-Ink SMS and MMS for the Mudita Kompakt, paired peer-to-peer over Iroh 1.7 to a native GPUI desktop client with live Loro CRDT draft sync.

[atlify.com/skriv](https://atlify.com/skriv) · [Releases](https://github.com/atlifylabs/skriv/releases/latest) · [Relay Status](https://atlify.com/status) · `Apache-2.0`

---

## Install

For Linux x86_64 and Apple Silicon. [Review the installer](https://www.atlify.com/skriv.sh) or [download a release](https://github.com/atlifylabs/skriv/releases/latest).

```bash
curl -fsSL https://www.atlify.com/skriv.sh | bash
```

## Architecture

| Component | Stack | Responsibility |
|---|---|---|
| `crates/skriv-proto` | Rust + Postcard | Wire protocol (`/kongeskog/skriv/1`), MMS PDU codec, SMS reaction folding |
| `crates/skriv-store` | Rust + SQLite + Loro 1.21 | Local message/attachment store, FTS5 search, CRDT draft sync |
| `crates/skriv-sync` | Rust + `atlify-net` + Iroh 1.7 | Encrypted P2P sync server/client, QR pairing, offline outbox |
| `crates/skriv-ffi` | Rust + BoltFFI 0.32 | JNI bindings bridging `skriv-sync` into Android |
| `crates/skriv-desktop` | Rust + `atlify-gpui` + `atlify-updater` | Native Windows, macOS, and Linux desktop client |
| `android/` | Kotlin + Compose + MMD | Default SMS/MMS app (`com.atlify.skriv`, Android 12+) |

## Direct-only sync

Direct-only mode disables Iroh relays and public address publishing and lookup for
Skriv sync. Pair while the devices can reach one another directly. If their addresses
change and the saved connection no longer works, pair again on the same network.

## Desktop updates

Skriv verifies the [signed manifest](https://releases.atlify.com/skriv/latest.json)
and the installer against the [public key](release/minisign.pub) embedded in the app.
For manual downloads, verify `SHA256SUMS.txt.minisig` with this key before using
`SHA256SUMS.txt` to check the downloaded file.

## Quickstart

Local Rust builds use [`mr-boxington`](https://github.com/jdx/mr-boxington) (`mbx`) to share compiled artifacts across Atlify repositories. Standard `cargo` works as well.

```bash
# Rust tests (includes live Iroh + Loro CRDT sync tests)
mbx test --workspace
mbx clippy --workspace --all-targets -- -D warnings

# Desktop release binary
mbx build --release -p skriv-desktop

# Android APK with Android NDK 27.1.12297006, boltffi_cli 0.32.1 and Gradle
# The script packs the native libraries, runs release unit tests and assembles the APK.
./scripts/pack-android.sh
```

## Pairing compatibility

Skriv reads `skriv-pair:` tickets and negotiates `/kongeskog/skriv/pair/1` or `/kongeskog/skriv/rpair/1`. Retain those wire identifiers across package and brand changes. The generic SDK ticket and Heim replica protocol use different formats.

## Technical Notes

- **Relays & Direct mode:** Official builds connect to `relay-us-west.atlify.com` and `relay-eu-central.atlify.com` using `ATLIFY_RELAY_TOKEN` for NAT discovery before upgrading to direct QUIC. Enabling **Local / Direct only** disables relays completely; source builds without a token fall back to Iroh's public default relays.
- **MuditaOS DuraSpeed:** For reliable background SMS delivery on Mudita Kompakt, allow Skriv under **Settings > Background delivery > Open DuraSpeed**.
- **macOS unsigned builds:** Release DMGs are ad-hoc signed. If Gatekeeper flags first launch, allow it in **System Settings > Privacy & Security** or run `xattr -cr /Applications/Skriv.app`.
- **Local SDK linking:** Run `../standards/scripts/link-local.sh on` to develop against a sibling `../sdk` checkout (`off` before committing).
- **Screenshots:** The standalone preview uses light and dark pairs in `docs/screenshots/`. Keep both themes and every draft frame in sync with [the website captures](https://github.com/atlifylabs/web/tree/main/public/media/skriv).

## License

Apache-2.0. See [LICENSE](./LICENSE).
