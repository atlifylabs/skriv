//! Iroh 1.7 peer-to-peer sync engine for Skriv (phone server + desktop client).

pub mod auth;
pub mod client;
pub mod server;

use std::fs;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use iroh::{RelayConfig, RelayMap, RelayMode, RelayUrl, SecretKey};

pub use client::{ConnectionState, DesktopCommand, DesktopEvent, SkrivDesktopEngine};
pub use server::{PairingSession, PhoneBridge, SkrivSyncServer, ServerConfig, SyncStatus};

/// Default Atlify-hosted Iroh relay servers (US West + EU Central).
/// Override via Desktop Settings (Custom relay) or `ATLIFY_RELAYS` (comma-separated HTTPS URLs).
pub const ATLIFY_RELAY_URLS: &[&str] = &[
    "https://relay-us-west.atlify.com",
    "https://relay-eu-central.atlify.com",
];

/// Public status page for the hosted Atlify relay cluster.
pub const ATLIFY_STATUS_URL: &str = "https://status.atlify.com";

/// Parses a comma-separated list of custom relay URLs (`https://...` or `http://...`).
/// Returns `Ok(Vec::new())` when the input is blank (meaning "use default relays").
pub fn parse_custom_relay_urls(raw: &str) -> std::result::Result<Vec<RelayUrl>, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(Vec::new());
    }
    let mut urls = Vec::new();
    for part in trimmed.split(',') {
        let s = part.trim();
        if s.is_empty() {
            continue;
        }
        if !s.starts_with("https://") && !s.starts_with("http://") {
            return Err(format!("Relay URL must start with https:// (got '{s}')"));
        }
        let parsed = s
            .parse::<RelayUrl>()
            .map_err(|_| format!("Invalid relay URL: '{s}'"))?;
        urls.push(parsed);
    }
    if urls.is_empty() {
        return Err("Enter at least one valid relay URL or leave blank for defaults".to_string());
    }
    Ok(urls)
}

fn is_atlify_host(url: &RelayUrl) -> bool {
    url.host_str()
        .is_some_and(|h| h.eq_ignore_ascii_case("atlify.com") || h.ends_with(".atlify.com"))
}

fn build_atlify_relay_mode(custom_urls: Option<Vec<RelayUrl>>, token: Option<&str>) -> RelayMode {
    let urls: Vec<RelayUrl> = match (custom_urls, token) {
        (Some(u), _) if !u.is_empty() => u,
        (_, Some(_)) => ATLIFY_RELAY_URLS
            .iter()
            .map(|u| u.parse::<RelayUrl>().expect("valid built-in Atlify relay URL"))
            .collect(),
        _ => return RelayMode::Default,
    };

    let configs = urls.into_iter().map(|url| {
        let attach_token = is_atlify_host(&url);
        let cfg = RelayConfig::new(url, None);
        match (attach_token, token) {
            (true, Some(t)) => cfg.with_auth_token(t),
            _ => cfg,
        }
    });
    RelayMode::Custom(RelayMap::from_iter(configs))
}

fn clean_token(raw: &str) -> Option<String> {
    let s = raw
        .trim()
        .trim_matches('"')
        .trim_matches('\'')
        .trim();
    (!s.is_empty()).then(|| s.to_owned())
}

/// Returns a `RelayMode::Custom` using an explicit user-configured relay list if provided,
/// otherwise the Atlify relay cluster when `ATLIFY_RELAY_TOKEN` is present (or `ATLIFY_RELAYS`),
/// falling back cleanly to `RelayMode::Default` for source builds without a token.
pub fn atlify_relay_mode_with_override(custom_raw: Option<&str>) -> RelayMode {
    let token = std::env::var("ATLIFY_RELAY_TOKEN")
        .ok()
        .and_then(|s| clean_token(&s))
        .or_else(|| option_env!("ATLIFY_RELAY_TOKEN").and_then(clean_token));

    let ui_urls = custom_raw
        .and_then(|raw| parse_custom_relay_urls(raw).ok())
        .filter(|v| !v.is_empty());

    let custom_urls = ui_urls.or_else(|| {
        std::env::var("ATLIFY_RELAYS")
            .ok()
            .and_then(|raw| parse_custom_relay_urls(&raw).ok())
            .filter(|v| !v.is_empty())
    });

    build_atlify_relay_mode(custom_urls, token.as_deref())
}

/// Returns the explicit relay URLs when using a custom relay configuration (Desktop Settings
/// override, `ATLIFY_RELAYS`, or built-in Atlify cluster with `ATLIFY_RELAY_TOKEN`), or `None`
/// when falling back to `RelayMode::Default`.
pub fn configured_relay_urls(custom_raw: Option<&str>) -> Option<Vec<RelayUrl>> {
    match atlify_relay_mode_with_override(custom_raw) {
        RelayMode::Custom(map) => Some(map.urls::<Vec<_>>()),
        _ => None,
    }
}

/// Returns a `RelayMode::Custom` using the Atlify relay cluster when `ATLIFY_RELAY_TOKEN`
/// is present (at runtime or compile time) or `ATLIFY_RELAYS` is explicitly set.
/// Source builds without a relay token fall back cleanly to `RelayMode::Default`.
pub fn atlify_relay_mode() -> RelayMode {
    atlify_relay_mode_with_override(None)
}

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}

pub fn load_or_create_secret_key(dir: &Path) -> Result<SecretKey> {
    fs::create_dir_all(dir).context("create key directory")?;
    let path = dir.join("iroh_node.key");
    if path.exists() {
        let bytes = fs::read(&path).context("read iroh_node.key")?;
        if bytes.len() == 32 {
            let mut arr = [0u8; 32];
            arr.copy_from_slice(&bytes);
            return Ok(SecretKey::from_bytes(&arr));
        }
    }
    let sk = SecretKey::generate();
    fs::write(&path, sk.to_bytes()).context("write iroh_node.key")?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
    }
    Ok(sk)
}

#[cfg(test)]
mod integration_tests {
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use anyhow::Result;
    use iroh::{Endpoint, endpoint::presets};
    use skriv_proto::{
        AttachmentMeta, Contact, InlineAttachment, Message, MessageStatus, POST_ALPN, PhoneStatus,
        SyncEvent, ThreadFlags, ThreadSummary,
    };
    use skriv_store::SkrivStore;

    use crate::{
        ConnectionState, DesktopEvent, PhoneBridge, SkrivDesktopEngine, SkrivSyncServer, ServerConfig,
    };

    #[derive(Default)]
    struct MockPhoneBridge {
        sent_sms: Mutex<Vec<(String, Vec<String>, String)>>,
        sent_mms: Mutex<Vec<(String, Vec<String>, String, usize)>>,
        marked_read: Mutex<Vec<(i64, i64)>>,
        deleted_msgs: Mutex<Vec<String>>,
        attachments: Mutex<Vec<(String, String, Vec<u8>)>>,
        draft_updates: Mutex<Vec<(i64, String, usize)>>,
    }

    impl PhoneBridge for MockPhoneBridge {
        fn send_sms(
            &self,
            client_msg_id: String,
            recipients: Vec<String>,
            body: String,
            _subscription_id: i32,
        ) -> Result<(String, i64, MessageStatus)> {
            let mut guard = self.sent_sms.lock().unwrap();
            guard.push((client_msg_id, recipients, body));
            Ok((format!("sms:{}", guard.len()), 1, MessageStatus::Sent))
        }

        fn send_mms(
            &self,
            client_msg_id: String,
            recipients: Vec<String>,
            body: String,
            attachments: Vec<InlineAttachment>,
            _subscription_id: i32,
        ) -> Result<(String, i64, MessageStatus)> {
            let mut guard = self.sent_mms.lock().unwrap();
            guard.push((client_msg_id, recipients, body, attachments.len()));
            Ok((format!("mms:{}", guard.len()), 2, MessageStatus::Sent))
        }

        fn get_attachment(&self, part_id: &str) -> Result<Option<(String, Option<String>, Vec<u8>)>> {
            let guard = self.attachments.lock().unwrap();
            Ok(guard
                .iter()
                .find(|(id, _, _)| id == part_id)
                .map(|(_, mime, bytes)| (mime.clone(), Some("photo.jpg".into()), bytes.clone())))
        }

        fn mark_read(&self, thread_id: i64, read_up_to_ms: i64) -> Result<()> {
            self.marked_read
                .lock()
                .unwrap()
                .push((thread_id, read_up_to_ms));
            Ok(())
        }

        fn update_thread_flags(&self, _thread_id: i64, _flags: ThreadFlags) -> Result<()> {
            Ok(())
        }

        fn delete_message(&self, msg_id: &str) -> Result<()> {
            self.deleted_msgs.lock().unwrap().push(msg_id.to_string());
            Ok(())
        }

        fn delete_thread(&self, _thread_id: i64) -> Result<()> {
            Ok(())
        }

        fn request_resync(&self) -> Result<()> {
            Ok(())
        }

        fn on_peers_changed(&self) {}
        fn on_connection_changed(&self, _connected_count: usize) {}
        fn on_draft_changed(
            &self,
            thread_id: i64,
            text: String,
            attachments: Vec<skriv_proto::DraftAttachmentMeta>,
        ) {
            self.draft_updates
                .lock()
                .unwrap()
                .push((thread_id, text, attachments.len()));
        }
    }

    #[tokio::test]
    async fn unauthorized_peer_rejected_then_pair_sync_rpc_and_dedup_succeed() -> Result<()> {
        let phone_dir = std::env::temp_dir().join(format!("skriv-test-phone-{}", uuid::Uuid::new_v4()));
        let desk_dir = std::env::temp_dir().join(format!("skriv-test-desk-{}", uuid::Uuid::new_v4()));
        let phone_store = SkrivStore::open(&phone_dir)?;
        let bridge = Arc::new(MockPhoneBridge::default());
        bridge
            .attachments
            .lock()
            .unwrap()
            .push(("part-77".into(), "image/jpeg".into(), vec![0xFF, 0xD8, 0xFF, 0xD9]));

        // Seed phone with one thread, one message, and one contact
        phone_store.upsert_thread(&ThreadSummary {
            id: 1,
            recipients: vec!["+15551112222".into()],
            display_name: "Maya".into(),
            snippet: "Hey from Kompakt".into(),
            last_msg_ms: 10_000,
            unread_count: 1,
            is_group: false,
            pinned: false,
            muted: false,
            archived: false,
            read_up_to_ms: 0,
            updated_at_ms: 10_000,
        })?;
        phone_store.upsert_message(&Message {
            id: "sms:10".into(),
            thread_id: 1,
            client_msg_id: None,
            sender: "+15551112222".into(),
            sender_name: Some("Maya".into()),
            body: "Hey from Kompakt".into(),
            timestamp_ms: 10_000,
            incoming: true,
            is_mms: false,
            status: MessageStatus::Received,
            error_detail: None,
            attachments: vec![AttachmentMeta {
                part_id: "part-77".into(),
                mime_type: "image/jpeg".into(),
                filename: Some("photo.jpg".into()),
                size_bytes: 4,
                width: Some(100),
                height: Some(100),
            }],
            subscription_id: -1,
        })?;
        phone_store.replace_contacts(&[Contact {
            phone_normalized: "+15551112222".into(),
            phone_display: "(555) 111-2222".into(),
            name: "Maya".into(),
            lookup_key: "k1".into(),
        }])?;

        let server = SkrivSyncServer::start(
            phone_store.clone(),
            bridge.clone(),
            ServerConfig {
                phone_name: "Mudita Kompakt".into(),
                my_number: Some("+15559990000".into()),
                use_n0_preset: false,
                direct_only: false,
            },
        )
        .await?;

        // 1. Unauthorized endpoint must be rejected by EndpointHooks::after_handshake (403)
        let rogue = Endpoint::bind(presets::Minimal).await?;
        let rogue_rejected = match rogue.connect(server.endpoint_addr(), POST_ALPN).await {
            Err(_) => true,
            Ok(conn) => {
                // QUIC client handshake may complete just before the server's 403 CONNECTION_CLOSE arrives
                let err = tokio::time::timeout(Duration::from_secs(3), async {
                    let (mut s, mut r) = conn.open_bi().await?;
                    let _ = skriv_proto::wire::write_frame(
                        &mut s,
                        &skriv_proto::ClientRequest::RequestFullResync,
                        skriv_proto::MAX_RPC_FRAME_BYTES,
                    )
                    .await;
                    let _ = s.finish();
                    skriv_proto::wire::read_frame::<_, skriv_proto::ServerResponse>(
                        &mut r,
                        skriv_proto::MAX_RPC_FRAME_BYTES,
                    )
                    .await
                })
                .await;
                !matches!(err, Ok(Ok(Some(_))))
            }
        };
        assert!(rogue_rejected, "unpaired peer must be rejected");
        rogue.close().await;

        // 2. Pair desktop engine using one-time ticket
        let pairing = server.begin_pairing(120)?;
        let (tx, rx) = async_channel::unbounded();
        let desktop = SkrivDesktopEngine::start(
            SkrivStore::open(&desk_dir)?,
            tx,
            false,
        )
        .await?;

        desktop.pair(pairing.ticket.clone(), "ThinkPad".into()).await?;

        // Wait until desktop receives Connected + DataChanged with Maya's thread
        let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
        let mut saw_connected = false;
        let mut saw_synced = false;
        while tokio::time::Instant::now() < deadline && (!saw_connected || !saw_synced) {
            if let Ok(ev) = tokio::time::timeout(Duration::from_millis(500), rx.recv()).await? {
                match ev {
                    DesktopEvent::ConnectionChanged(ConnectionState::Connected { .. }) => {
                        saw_connected = true;
                    }
                    DesktopEvent::DataChanged => {
                        if !desktop.store().list_threads()?.is_empty() {
                            saw_synced = true;
                        }
                    }
                    _ => {}
                }
            }
        }
        assert!(saw_connected, "desktop should connect after pairing");
        assert!(saw_synced, "desktop should receive initial snapshot");
        assert_eq!(desktop.store().list_threads()?[0].display_name, "Maya");
        assert_eq!(desktop.store().list_messages(1, 50)?.len(), 1);
        assert_eq!(desktop.store().list_contacts()?.len(), 1);

        // 3. Reusing the one-time ticket must fail (window closed)
        let rogue2 = Endpoint::bind(presets::Minimal).await?;
        let reuse_rejected = match rogue2.connect(server.endpoint_addr(), skriv_proto::PAIR_ALPN).await {
            Err(_) => true,
            Ok(conn) => {
                let reason = tokio::time::timeout(Duration::from_secs(3), conn.closed()).await;
                reason.is_ok()
            }
        };
        assert!(reuse_rejected, "consumed pairing window must reject");
        rogue2.close().await;

        // 4. Desktop sends SMS + duplicate client_msg_id must not double-send
        let cid = "dedup-test-1".to_string();
        desktop
            .send_sms_with_id(cid.clone(), vec!["+15551112222".into()], "Reply from desktop".into(), -1)
            .await?;
        desktop
            .send_sms_with_id(cid.clone(), vec!["+15551112222".into()], "Reply from desktop".into(), -1)
            .await?;
        assert_eq!(bridge.sent_sms.lock().unwrap().len(), 1);

        // 5. Desktop downloads MMS attachment over QUIC and caches it locally
        let cached_path = desktop.fetch_attachment("part-77".into()).await?;
        assert_eq!(std::fs::read(&cached_path)?, vec![0xFF, 0xD8, 0xFF, 0xD9]);

        // 6. Live push from phone to desktop
        let incoming_live = Message {
            id: "sms:11".into(),
            thread_id: 1,
            client_msg_id: None,
            sender: "+15551112222".into(),
            sender_name: Some("Maya".into()),
            body: "Live push arrived!".into(),
            timestamp_ms: 20_000,
            incoming: true,
            is_mms: false,
            status: MessageStatus::Received,
            error_detail: None,
            attachments: vec![],
            subscription_id: -1,
        };
        server.publish_event(SyncEvent::MessageUpserted(incoming_live))?;
        server.publish_event(SyncEvent::PhoneStatus(PhoneStatus {
            phone_name: "Mudita Kompakt".into(),
            my_number: Some("+15559990000".into()),
            battery_pct: Some(84),
            charging: false,
            network_type: Some("LTE".into()),
        }))?;

        let deadline2 = tokio::time::Instant::now() + Duration::from_secs(5);
        while tokio::time::Instant::now() < deadline2 {
            if desktop.store().list_messages(1, 50)?.len() == 2 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert_eq!(desktop.store().list_messages(1, 50)?.len(), 2);

        desktop.shutdown().await;
        server.shutdown().await;
        let _ = std::fs::remove_dir_all(&phone_dir);
        let _ = std::fs::remove_dir_all(&desk_dir);
        Ok(())
    }

    #[tokio::test]
    async fn reverse_qr_pairing_phone_scans_desktop_and_syncs() -> Result<()> {
        let phone_dir = std::env::temp_dir().join(format!("post-rpair-phone-{}", uuid::Uuid::new_v4()));
        let desk_dir = std::env::temp_dir().join(format!("post-rpair-desk-{}", uuid::Uuid::new_v4()));
        let phone_store = SkrivStore::open(&phone_dir)?;
        phone_store.upsert_thread(&ThreadSummary {
            id: 42,
            recipients: vec!["+15550009999".into()],
            display_name: "Reverse Pair Contact".into(),
            snippet: "Scanned from desktop QR!".into(),
            last_msg_ms: 50_000,
            unread_count: 1,
            is_group: false,
            pinned: false,
            muted: false,
            archived: false,
            read_up_to_ms: 0,
            updated_at_ms: 50_000,
        })?;
        let bridge = Arc::new(MockPhoneBridge::default());
        let server = SkrivSyncServer::start(
            phone_store,
            bridge,
            ServerConfig {
                phone_name: "Mudita Kompakt".into(),
                my_number: None,
                use_n0_preset: false,
                direct_only: false,
            },
        )
        .await?;

        let (tx, rx) = async_channel::unbounded();
        let desktop = SkrivDesktopEngine::start(SkrivStore::open(&desk_dir)?, tx, false).await?;

        // Desktop displays QR ticket -> phone scans & calls pair_with_desktop
        let qr_ticket = desktop.begin_qr_pairing("My PC".into(), 180).await?;
        let paired_name = server.pair_with_desktop(&qr_ticket).await?;
        assert_eq!(paired_name, "My PC");

        // Desktop should automatically connect back on POST_ALPN and receive thread 42!
        let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
        let mut synced = false;
        while tokio::time::Instant::now() < deadline {
            if let Ok(Ok(DesktopEvent::DataChanged)) =
                tokio::time::timeout(Duration::from_millis(500), rx.recv()).await
            {
                if desktop.store().list_threads()?.iter().any(|t| t.id == 42) {
                    synced = true;
                    break;
                }
            }
        }
        assert!(synced, "desktop should auto-connect and sync after reverse QR pairing");

        desktop.shutdown().await;
        server.shutdown().await;
        let _ = std::fs::remove_dir_all(&phone_dir);
        let _ = std::fs::remove_dir_all(&desk_dir);
        Ok(())
    }

    #[tokio::test]
    async fn loro_crdt_live_and_concurrent_draft_sync_over_iroh() -> Result<()> {
        let phone_dir = std::env::temp_dir().join(format!("post-crdt-phone-{}", uuid::Uuid::new_v4()));
        let desk_dir = std::env::temp_dir().join(format!("post-crdt-desk-{}", uuid::Uuid::new_v4()));
        let phone_store = SkrivStore::open(&phone_dir)?;
        let bridge = Arc::new(MockPhoneBridge::default());
        let server = SkrivSyncServer::start(
            phone_store.clone(),
            bridge.clone(),
            ServerConfig {
                phone_name: "Mudita Kompakt".into(),
                my_number: None,
                use_n0_preset: false,
                direct_only: false,
            },
        )
        .await?;

        let (tx, rx) = async_channel::unbounded();
        let desktop = SkrivDesktopEngine::start(SkrivStore::open(&desk_dir)?, tx, false).await?;

        // Pair via reverse QR
        let qr = desktop.begin_qr_pairing("Workstation".into(), 120).await?;
        server.pair_with_desktop(&qr).await?;

        // Wait for connected
        let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
        while tokio::time::Instant::now() < deadline {
            if let Ok(Ok(DesktopEvent::ConnectionChanged(ConnectionState::Connected { .. }))) =
                tokio::time::timeout(Duration::from_millis(500), rx.recv()).await
            {
                break;
            }
        }

        // 1. Phone starts typing a draft -> Desktop receives live Loro update
        server.update_local_draft(7, "Meet at the trailhead")?;
        let deadline = tokio::time::Instant::now() + Duration::from_secs(6);
        let mut desk_draft = String::new();
        while tokio::time::Instant::now() < deadline {
            if let Ok(Ok(DesktopEvent::DraftUpdated {
                thread_id: 7,
                text,
                ..
            })) = tokio::time::timeout(Duration::from_millis(400), rx.recv()).await
            {
                desk_draft = text;
                if desk_draft == "Meet at the trailhead" {
                    break;
                }
            }
        }
        assert_eq!(desk_draft, "Meet at the trailhead");

        // 2. Desktop edits the same draft AND pastes a PNG image -> Phone receives BOTH text + image bytes!
        let merged = desktop
            .update_local_draft(7, "Meet at the north trailhead at 7am".into())
            .await?;
        assert_eq!(merged, "Meet at the north trailhead at 7am");
        let tmp_img = desk_dir.join("pasted-test.png");
        std::fs::write(&tmp_img, b"\x89PNG\r\n\x1a\nTESTBYTES")?;
        let (att_meta, _) = desktop.add_local_draft_attachment(7, tmp_img).await?;
        let (p_text, p_atts) = server.get_draft_state(7)?;
        assert_eq!(p_text, "Meet at the north trailhead at 7am");
        assert_eq!(p_atts.len(), 1);
        assert_eq!(p_atts[0].id, att_meta.id);
        let (_, _, p_bytes) = phone_store
            .read_draft_attachment_bytes(&att_meta.id)?
            .expect("phone must have uploaded pasted image bytes");
        assert_eq!(p_bytes, b"\x89PNG\r\n\x1a\nTESTBYTES");
        assert!(
            bridge
                .draft_updates
                .lock()
                .unwrap()
                .iter()
                .any(|(tid, txt, n)| *tid == 7
                    && txt == "Meet at the north trailhead at 7am"
                    && *n == 1)
        );

        // 3. Clearing draft on desktop clears BOTH text and staged image on phone via Loro CRDT op
        desktop.clear_local_draft(7).await?;
        assert_eq!(server.get_draft_state(7)?, (String::new(), vec![]));
        assert_eq!(desktop.store().get_draft_state(7)?, (String::new(), vec![]));

        desktop.shutdown().await;
        server.shutdown().await;
        let _ = std::fs::remove_dir_all(&phone_dir);
        let _ = std::fs::remove_dir_all(&desk_dir);
        Ok(())
    }

    #[test]
    fn atlify_relay_mode_uses_both_regions_with_token_and_falls_back_without() {
        let iroh::RelayMode::Custom(map) =
            crate::build_atlify_relay_mode(None, Some("test-token"))
        else {
            panic!("expected RelayMode::Custom when token is set");
        };
        let urls: Vec<String> = map
            .urls::<Vec<_>>()
            .into_iter()
            .map(|u| u.to_string())
            .collect();
        assert!(urls.iter().any(|u| u.contains("relay-us-west.atlify.com")));
        assert!(urls.iter().any(|u| u.contains("relay-eu-central.atlify.com")));
        assert!(matches!(
            crate::build_atlify_relay_mode(None, None),
            iroh::RelayMode::Default
        ));

        // Blank string resets to default; valid comma-separated URLs parse; invalid schemes reject
        assert!(crate::parse_custom_relay_urls("   ").unwrap().is_empty());
        let parsed = crate::parse_custom_relay_urls(
            "https://relay.example.com, https://backup.example.org",
        )
        .unwrap();
        assert_eq!(parsed.len(), 2);
        assert!(crate::parse_custom_relay_urls("relay.example.com").is_err());

        // Custom non-Atlify relay overrides built-in relays cleanly
        let iroh::RelayMode::Custom(custom_map) =
            crate::build_atlify_relay_mode(Some(parsed), Some("secret-atlify-token"))
        else {
            panic!("expected RelayMode::Custom for explicit custom URLs");
        };
        let custom_urls: Vec<String> = custom_map
            .urls::<Vec<_>>()
            .into_iter()
            .map(|u| u.to_string())
            .collect();
        assert!(custom_urls.iter().any(|u| u.contains("relay.example.com")));
        assert!(!custom_urls.iter().any(|u| u.contains("atlify.com")));
    }
}
