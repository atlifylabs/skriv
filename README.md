# <picture><source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/atlifylabs/standards/main/assets/logos/skriv-dark.svg"><img src="https://raw.githubusercontent.com/atlifylabs/standards/main/assets/logos/skriv-light.svg" width="40" height="40" align="center" alt=""></picture> Skriv (Write)

> Read and send SMS and MMS on an E-Ink phone or your computer. Peer-to-peer sync lets you start a draft on one device and finish it on the other.

[atlify.com/skriv](https://atlify.com/skriv) · [Releases](https://github.com/atlifylabs/skriv/releases/latest) · [Relay Status](https://atlify.com/status) · `Apache-2.0`

---

## Install

For Linux x86_64 and Apple Silicon. [Review the installer](https://www.atlify.com/skriv.sh) or [download a release](https://github.com/atlifylabs/skriv/releases/latest).

```bash
curl -fsSL https://www.atlify.com/skriv.sh | bash
```

## Heim (Home) preview

Resume a text draft after your phone and computer have been offline at different times. Pair them directly first. Heim synchronizes **draft text and its edit history**, including earlier text in modified or cleared drafts. Both sides must already know the same phone, conversation number and participants. Drafts with any attachment history stay on the direct path. Heim neither sends messages nor copies the SMS inbox or outbox.

Heim is optional and starts off. Use matching development builds and a test profile for the [Atlify Home preview](https://github.com/atlifylabs/heim/tree/feat/atlify-home#atlify-home-preview). The public release installer above doesn’t include this flow.

Set up your home in [Heim on Android](https://github.com/atlifylabs/heim/blob/feat/atlify-home/clients/README.md). On this phone, open **Settings → Heim → Connect to Heim** in Skriv and approve its request in Heim. On Windows, open **Heim → Connect apps** and select Skriv. Check the permissions and verification code in **Heim → Add computer** on Android. You can also request just this app from its Windows settings. Either side can join first.

Pair Skriv directly once and start Desktop Sync on the phone. Enable sync separately on each side. Manage access and save a recovery kit in Heim on Android. Windows Heim can check storage and revoke other approvals. Both managers can close between changes. Keep separate backups.

### Older v1 nodes

On Android, start Desktop Sync first. Import the same private file in **Settings → Heim → Import setup file** on both devices, authorize the two displayed IDs individually on your home, then enable sync. Pause keeps pending changes on this device. A successful upload confirms storage on Heim. Another device still needs to check in.

Create a separate setup file for each app on a trusted computer with the [SDK preview](https://github.com/atlifylabs/sdk/pull/3). Supply a fresh pairing ticket from a verified test home and a direct UDP address reachable by both clients.

```sh
umask 077
atlify-heim invite --app skriv --address "$HEIM_ADDRESS" --out skriv.heim < ticket
```

Treat the file as a key. Transfer it privately and remove it after import. Keep copies of membership off the server. This preview has no automatic key rotation or history pruning.

Run the two-client test with `HEIM_TEST_BIN="$(command -v heim)" cargo test --locked -p skriv-sync --lib paired_apps_resume_through_home -- --ignored`. It uses a temporary local home.

## Building Android

Use the matching [shared Android modules](https://github.com/atlifylabs/android/pull/3) alongside `skriv`. Both standalone apps need matching signing certificates to link on one phone. For local testing, keep different builds in separate profiles. CI checks out the shared code at the revision in `.github/workflows/ci.yml`.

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
- **MuditaOS DuraSpeed:** For reliable background SMS delivery on phones running MuditaOS, allow Skriv under **Settings > Background delivery > Open DuraSpeed**.
- **macOS unsigned builds:** Release DMGs are ad-hoc signed. If Gatekeeper flags first launch, allow it in **System Settings > Privacy & Security** or run `xattr -cr /Applications/Skriv.app`.
- **Local SDK linking:** Run `../standards/scripts/link-local.sh on` to develop against a sibling `../sdk` checkout (`off` before committing).
- **Screenshots:** The standalone preview uses light and dark pairs in `docs/screenshots/`. Keep both themes and every draft frame in sync with [the website captures](https://github.com/atlifylabs/web/tree/main/public/media/skriv).

## License

Apache-2.0. See [LICENSE](./LICENSE).
