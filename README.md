<p align="center">
  <img src="docs/icon.png" width="96" height="96" alt="Skriv icon" />
</p>

<h1 align="center">Skriv</h1>

<p align="center">
  Minimal, E-Ink-native SMS &amp; MMS for the <strong>Mudita Kompakt</strong> — paired peer-to-peer over <strong>Iroh</strong> to a fast native desktop app for Windows, macOS, and Linux.
</p>

<p align="center">
  <a href="https://kongeskog.github.io/skriv/"><strong>Website &amp; Screenshots</strong></a> ·
  <a href="https://github.com/kongeskog/skriv/releases/latest"><strong>Download Latest Release</strong></a>
</p>

<p align="center">
  <img src="docs/screenshots/crdt-sync.gif" alt="Live Loro CRDT draft sync between Skriv Desktop and Mudita Kompakt" width="100%" />
</p>

---

## Screenshots

### Desktop (Dark & Light)

| Dark Mode | Light Mode (Group MMS) |
|---|---|
| ![Skriv Desktop Dark](docs/screenshots/desktop-dark.png) | ![Skriv Desktop Light](docs/screenshots/desktop-light.png) |

| Global Search (`Ctrl+K`) | Settings & Direct P2P Sync |
|---|---|
| ![Skriv Desktop Search](docs/screenshots/desktop-search.png) | ![Skriv Desktop Settings](docs/screenshots/desktop-settings.png) |

### Mudita Kompakt (E-Ink)

| Inbox | Conversation | Group MMS | Desktop Sync | Settings |
|---|---|---|---|---|
| ![Kompakt Inbox](docs/screenshots/kompakt-inbox.png) | ![Kompakt Chat](docs/screenshots/kompakt-chat.png) | ![Kompakt Group](docs/screenshots/kompakt-group.png) | ![Kompakt Sync](docs/screenshots/kompakt-sync.png) | ![Kompakt Settings](docs/screenshots/kompakt-settings.png) |

---

## Highlights

- **Built for Mudita Kompakt E-Ink**: High-contrast monochrome UI designed with Mudita Mindful Design (MMD), zero distracting animations, native photo picker, one-tap Call button in 1:1 chats, and long-press message actions.
- **Direct Peer-to-Peer Desktop Sync (Iroh 1.7)**: Pair once by scanning a QR code from your Kompakt. Messages, MMS photos/files, read state, pins, mutes, and archives sync directly over encrypted QUIC — with an optional **Local / Direct only** toggle that disables relays completely.
- **Live CRDT Draft Sync (Loro)**: Start typing a text or attaching a photo on your phone and finish it on your computer (or vice versa) with automatic conflict-free merging.
- **Full MMS & Cross-Platform Emoji Reactions**: Send and receive photos, videos, voice notes, and arbitrary files; SMS tapback/reaction strings fold cleanly into reaction chips with sender details on both devices.
- **Keyboard-First Native Desktop (GPUI)**: Instant `Ctrl+K` global search & jump with amber match highlights, `Ctrl+F` in-conversation find, `Ctrl+N` inline compose, full `Tab` / `Shift+Tab` keyboard accessibility, 80%–150% UI zoom (`Ctrl++`/`Ctrl+-`), Dark / Light / System themes, and native OS notifications.
- **Reliable Kompakt Background Delivery**: Silent foreground sync service, auto-restart on boot and updates, `MessagingStyle` multi-message unread notifications, and built-in MediaTek DuraSpeed detection with a direct shortcut to allow Skriv in DuraSpeed.
- **No Accounts, No Cloud Storage**: No sign-in, no telemetry, and no server storing your messages. Sync between your phone and computer is end-to-end encrypted via Iroh (with a toggle to disable relays for direct connections only); standard SMS/MMS still travels over your carrier as usual.

---

## Architecture

| Component | Stack | Role |
|---|---|---|
| `crates/skriv-proto` | Rust + Postcard | Wire protocol, MMS PDU codec, SMS reaction folding |
| `crates/skriv-store` | Rust + SQLite + Loro 1.21 | Local message/attachment store, FTS search, CRDT drafts |
| `crates/skriv-sync` | Rust + Iroh 1.7 + Tokio | Encrypted P2P sync server/client, QR pairing, offline outbox |
| `crates/skriv-ffi` | Rust + BoltFFI 0.32 | JNI bindings bridging `skriv-sync` into Android |
| `crates/skriv-desktop` | Rust + GPUI 0.3 + GPUI Kit | Native Windows, macOS, and Linux desktop client |
| `android/` | Kotlin + Compose + MMD | Default SMS/MMS app for Mudita Kompakt (Android 12+) |

---

## Setup on Mudita Kompakt

1. Install the latest `skriv-*-android-arm64.apk` from [Releases](https://github.com/kongeskog/skriv/releases/latest) (via Mudita Center or `adb install`).
2. Open **Skriv**, grant SMS/Contacts permissions, and set **Skriv** as your default SMS app.
3. **Important for reliable background SMS on MuditaOS**: Open **Skriv → Settings → Background delivery → Open DuraSpeed → Open**, and switch **Skriv ON**. Without this, MediaTek DuraSpeed may force-stop background SMS apps after the screen turns off.
4. *(Optional)* Enable **Settings → Desktop Sync** and scan the QR code shown in **Skriv Desktop**.

## Installing on macOS (unsigned build)

Skriv is ad-hoc signed rather than Apple Developer notarized, so macOS Gatekeeper warns on first launch after downloading from a browser:

1. Open `skriv-*-macos-arm64.dmg` and drag **Skriv.app** to **Applications**.
2. Open **Skriv** once (dismiss the warning), then open **System Settings → Privacy & Security** and click **Open Anyway**.
3. If macOS still shows a "damaged" alert, run once in Terminal:
   ```bash
   xattr -cr /Applications/Skriv.app
   ```

## Atlify Iroh Relays

Official releases connect to the dual-region self-hosted Atlify Iroh relay cluster (`relay-us-west.atlify.com` in Oregon and `relay-eu-central.atlify.com` in Frankfurt; live status at [status.atlify.com](https://status.atlify.com)) for NAT discovery and encrypted QUIC fallback before upgrading to direct P2P. Relays forward only TLS 1.3 encrypted traffic and store zero messages. Enable **Local / Direct only** in Settings to disable relays completely; builds from source without `ATLIFY_RELAY_TOKEN` fall back cleanly to Iroh's public default relays (or custom `ATLIFY_RELAYS`).

---

## Building from Source

```bash
# Desktop (Windows / macOS / Linux)
cargo build --release -p skriv-desktop

# Android (requires Android NDK 27 + BoltFFI CLI + Gradle)
./scripts/pack-android.sh
```

## License

MIT — see [LICENSE](LICENSE).
