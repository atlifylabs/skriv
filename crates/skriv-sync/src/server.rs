//! Phone-side Iroh 1.7 sync server running inside the Kompakt foreground service.

use std::net::{Ipv4Addr, SocketAddrV4};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use anyhow::{Context, Result};
use iroh::endpoint::Connection;
use iroh::protocol::{AcceptError, ProtocolHandler, Router};
use iroh::{EndpointAddr, EndpointId, TransportAddr};
use rand::RngCore;
use skriv_proto::wire::{PairingTicket, read_frame, write_frame};
use skriv_proto::{
    ChangeItem, ClientRequest, DraftAttachmentMeta, InlineAttachment, MAX_MEDIA_FRAME_BYTES,
    MAX_RPC_FRAME_BYTES, MessageStatus, PAIR_ALPN, POST_ALPN, PairRequest, PairResponse,
    PhoneStatus, PushFrame, REVERSE_PAIR_ALPN, ReversePairRequest, ReversePairResponse,
    ServerResponse, SyncEvent, ThreadFlags,
};
use skriv_store::{PairedPeer, SkrivStore};
use tokio::sync::broadcast;

use crate::auth::{AuthState, PostAuthHook};
use crate::{load_or_create_secret_key, now_ms};

/// Callbacks implemented by the Android Kotlin layer (via BoltFFI) or by a mock in tests.
pub trait PhoneBridge: Send + Sync + 'static {
    fn send_sms(
        &self,
        client_msg_id: String,
        recipients: Vec<String>,
        body: String,
        subscription_id: i32,
    ) -> Result<(String, i64, MessageStatus)>;

    fn send_mms(
        &self,
        client_msg_id: String,
        recipients: Vec<String>,
        body: String,
        attachments: Vec<InlineAttachment>,
        subscription_id: i32,
    ) -> Result<(String, i64, MessageStatus)>;

    #[allow(clippy::type_complexity)]
    fn get_attachment(&self, part_id: &str) -> Result<Option<(String, Option<String>, Vec<u8>)>>;
    fn mark_read(&self, thread_id: i64, read_up_to_ms: i64) -> Result<()>;
    fn update_thread_flags(&self, thread_id: i64, flags: ThreadFlags) -> Result<()>;
    fn delete_message(&self, msg_id: &str) -> Result<()>;
    fn delete_thread(&self, thread_id: i64) -> Result<()>;
    fn request_resync(&self) -> Result<()>;
    fn on_peers_changed(&self);
    fn on_connection_changed(&self, connected_count: usize);
    fn on_draft_changed(&self, thread_id: i64, text: String, attachments: Vec<DraftAttachmentMeta>);
}

#[derive(Debug, Clone)]
pub struct ServerConfig {
    pub phone_name: String,
    pub my_number: Option<String>,
    pub use_n0_preset: bool,
    pub direct_only: bool,
}

/// Preferred fixed LAN UDP port for reliable direct P2P reconnects across restarts.
pub const DEFAULT_LAN_PORT: u16 = 47921;

#[derive(Debug, Clone)]
pub struct PairingSession {
    pub ticket: String,
    pub expires_at_ms: i64,
}

#[derive(Debug, Clone)]
pub struct SyncStatus {
    pub running: bool,
    pub endpoint_id: String,
    pub connected_peers: usize,
    pub direct_peers: usize,
    pub direct_only: bool,
    pub pairing_active: bool,
}

struct SharedServer {
    store: SkrivStore,
    bridge: Arc<dyn PhoneBridge>,
    auth: Arc<AuthState>,
    events_tx: broadcast::Sender<ChangeItem>,
    phone_name: String,
    my_number: Option<String>,
    connected_count: AtomicUsize,
    direct_count: AtomicUsize,
    direct_only: AtomicBool,
}

impl std::fmt::Debug for SharedServer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SharedServer")
            .field("phone_name", &self.phone_name)
            .field(
                "connected_count",
                &self.connected_count.load(Ordering::Relaxed),
            )
            .finish()
    }
}

#[derive(Clone)]
pub struct SkrivSyncServer {
    router: Router,
    shared: Arc<SharedServer>,
}

impl SkrivSyncServer {
    pub async fn sync_heim(&self) -> Result<atlify_heim::Report> {
        let shared = &self.shared;
        let phone = self.endpoint_id().to_string();
        crate::heim::sync(
            &shared.store,
            &phone,
            || {
                shared
                    .store
                    .list_paired_peers()
                    .is_ok_and(|v| !v.is_empty())
            },
            |thread_id, update| {
                let item = shared
                    .store
                    .append_change(&SyncEvent::DraftCrdtUpdate { thread_id, update }, now_ms())?;
                let _ = shared.events_tx.send(item);
                let (text, attachments) = shared.store.get_draft_state(thread_id)?;
                shared.bridge.on_draft_changed(thread_id, text, attachments);
                Ok(())
            },
        )
        .await
    }

    pub async fn start(
        store: SkrivStore,
        bridge: Arc<dyn PhoneBridge>,
        config: ServerConfig,
    ) -> Result<Self> {
        let sk = load_or_create_secret_key(store.data_dir())?;
        let existing_peers: Vec<EndpointId> = store
            .list_paired_peers()?
            .into_iter()
            .filter_map(|p| p.endpoint_id.parse::<EndpointId>().ok())
            .collect();
        let auth = AuthState::new(existing_peers);
        let hook = PostAuthHook::new(auth.clone());

        let build_ep = |try_fixed_port: bool| {
            let sk_clone = sk.clone();
            let hook_clone = hook.clone();
            let use_n0 = config.use_n0_preset;
            let direct_only = config.direct_only;
            async move {
                let mut builder = crate::endpoint_builder(use_n0, direct_only, None)
                    .secret_key(sk_clone)
                    .hooks(hook_clone);
                if try_fixed_port && use_n0 {
                    builder = builder
                        .bind_addr(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, DEFAULT_LAN_PORT))
                        .context("configure LAN bind addr")?;
                }
                builder.bind().await.map_err(anyhow::Error::from)
            }
        };

        let endpoint = match build_ep(true).await {
            Ok(ep) => ep,
            Err(_) => build_ep(false).await.context("bind iroh server endpoint")?,
        };

        let (events_tx, _) = broadcast::channel(512);
        let shared = Arc::new(SharedServer {
            store,
            bridge,
            auth,
            events_tx,
            phone_name: config.phone_name,
            my_number: config.my_number,
            connected_count: AtomicUsize::new(0),
            direct_count: AtomicUsize::new(0),
            direct_only: AtomicBool::new(config.direct_only),
        });

        let router = Router::builder(endpoint)
            .accept(PAIR_ALPN, PairHandler(shared.clone()))
            .accept(POST_ALPN, PostHandler(shared.clone()))
            .spawn();

        Ok(Self { router, shared })
    }

    pub fn endpoint_id(&self) -> EndpointId {
        self.router.endpoint().id()
    }

    pub fn endpoint_addr(&self) -> EndpointAddr {
        self.router.endpoint().addr()
    }

    pub fn begin_pairing(&self, ttl_secs: u64) -> Result<PairingSession> {
        let mut secret = [0u8; 16];
        rand::rng().fill_bytes(&mut secret);
        self.shared
            .auth
            .open_pairing(secret, Duration::from_secs(ttl_secs));
        let ticket = PairingTicket::new(self.endpoint_addr(), secret).encode()?;
        let expires_at_ms = now_ms() + (ttl_secs as i64) * 1000;
        Ok(PairingSession {
            ticket,
            expires_at_ms,
        })
    }

    pub fn cancel_pairing(&self) {
        self.shared.auth.cancel_pairing();
    }

    /// Scan a desktop's QR pairing ticket on the phone and complete reverse pairing immediately.
    pub async fn pair_with_desktop(&self, ticket_str: &str) -> Result<String> {
        let ticket = PairingTicket::decode(ticket_str)?;
        let ep = self.router.endpoint();
        let mut dial_addr = ticket.addr.clone();
        if self.shared.direct_only.load(Ordering::Relaxed) {
            dial_addr
                .addrs
                .retain(|a| matches!(a, TransportAddr::Ip(_)));
        }
        let conn = tokio::time::timeout(
            Duration::from_secs(20),
            ep.connect(dial_addr, REVERSE_PAIR_ALPN),
        )
        .await
        .context("connecting to desktop timed out")?
        .context("failed to connect to desktop")?;

        let remote_id = conn.remote_id();
        // Allow desktop BEFORE telling it to connect back on POST_ALPN!
        self.shared.auth.allow(remote_id);

        let (mut send, mut recv) = conn.open_bi().await.context("open reverse-pair stream")?;
        write_frame(
            &mut send,
            &ReversePairRequest {
                secret: ticket.secret,
                phone_name: self.shared.phone_name.clone(),
                my_number: self.shared.my_number.clone(),
                phone_addr: ep.addr(),
            },
            MAX_RPC_FRAME_BYTES,
        )
        .await?;
        let _ = send.finish();

        let resp: ReversePairResponse = tokio::time::timeout(
            Duration::from_secs(15),
            read_frame(&mut recv, MAX_RPC_FRAME_BYTES),
        )
        .await
        .context("desktop reverse-pair timed out")??
        .ok_or_else(|| anyhow::anyhow!("desktop closed pairing stream"))?;
        conn.close(0u32.into(), b"paired");

        match resp {
            ReversePairResponse::Accepted { device_name } => {
                let now = now_ms();
                let name = if device_name.trim().is_empty() {
                    "Desktop".to_string()
                } else {
                    device_name.trim().to_string()
                };
                self.shared.store.upsert_paired_peer(&PairedPeer {
                    endpoint_id: remote_id.to_string(),
                    name: name.clone(),
                    paired_at_ms: now,
                    last_seen_ms: now,
                })?;
                self.shared.bridge.on_peers_changed();
                Ok(name)
            }
            ReversePairResponse::Rejected { reason } => {
                self.shared.auth.revoke(&remote_id);
                anyhow::bail!("Desktop rejected pairing: {reason}")
            }
        }
    }

    pub fn revoke_peer(&self, endpoint_id: &str) -> Result<bool> {
        if let Ok(id) = endpoint_id.parse::<EndpointId>() {
            self.shared.auth.revoke(&id);
        }
        let removed = self.shared.store.revoke_peer(endpoint_id)?;
        if removed {
            self.shared.bridge.on_peers_changed();
        }
        Ok(removed)
    }

    pub fn list_paired_peers(&self) -> Result<Vec<PairedPeer>> {
        self.shared.store.list_paired_peers()
    }

    pub fn status(&self) -> SyncStatus {
        SyncStatus {
            running: true,
            endpoint_id: self.endpoint_id().to_string(),
            connected_peers: self.shared.connected_count.load(Ordering::Relaxed),
            direct_peers: self.shared.direct_count.load(Ordering::Relaxed),
            direct_only: self.shared.direct_only.load(Ordering::Relaxed),
            pairing_active: self.shared.auth.is_pairing_open(),
        }
    }

    /// Persist a state change to SQLite and push it to every connected desktop.
    pub fn publish_event(&self, event: SyncEvent) -> Result<i64> {
        self.shared.store.apply_sync_event(&event)?;
        let item = self.shared.store.append_change(&event, now_ms())?;
        let seq = item.seq;
        let _ = self.shared.events_tx.send(item);
        Ok(seq)
    }

    pub fn update_phone_status(&self, status: PhoneStatus) -> Result<()> {
        let _ = self.publish_event(SyncEvent::PhoneStatus(status))?;
        Ok(())
    }

    /// Apply a local draft edit on the phone as a minimal Loro CRDT splice and push it to desktops.
    pub fn update_local_draft(&self, thread_id: i64, text: &str) -> Result<String> {
        let now = now_ms();
        if let Some((update, resulting)) =
            self.shared.store.apply_local_draft(thread_id, text, now)?
        {
            let ev = SyncEvent::DraftCrdtUpdate { thread_id, update };
            let item = self.shared.store.append_change(&ev, now)?;
            let _ = self.shared.events_tx.send(item);
            Ok(resulting)
        } else {
            self.shared.store.get_draft_text(thread_id)
        }
    }

    /// Clear a thread's draft (text + staged attachments) on the phone via Loro and broadcast to desktops.
    pub fn clear_local_draft(&self, thread_id: i64) -> Result<()> {
        let now = now_ms();
        if let Some(update) = self.shared.store.clear_local_draft(thread_id, now)? {
            let ev = SyncEvent::DraftCrdtUpdate { thread_id, update };
            let item = self.shared.store.append_change(&ev, now)?;
            let _ = self.shared.events_tx.send(item);
        }
        Ok(())
    }

    pub fn add_local_draft_attachment(
        &self,
        thread_id: i64,
        mime_type: String,
        filename: String,
        data: Vec<u8>,
    ) -> Result<DraftAttachmentMeta> {
        let now = now_ms();
        let id = format!("datt-{}", uuid::Uuid::new_v4());
        let size_bytes = data.len() as u64;
        self.shared
            .store
            .save_draft_attachment_bytes(&id, &mime_type, &filename, &data)?;
        let meta = DraftAttachmentMeta {
            id,
            mime_type,
            filename,
            size_bytes,
        };
        let (update, _all) = self
            .shared
            .store
            .add_local_draft_attachment(thread_id, &meta, now)?;
        let ev = SyncEvent::DraftCrdtUpdate { thread_id, update };
        let item = self.shared.store.append_change(&ev, now)?;
        let _ = self.shared.events_tx.send(item);
        Ok(meta)
    }

    pub fn remove_local_draft_attachment(&self, thread_id: i64, att_id: &str) -> Result<()> {
        let now = now_ms();
        if let Some((update, _all)) = self
            .shared
            .store
            .remove_local_draft_attachment(thread_id, att_id, now)?
        {
            let ev = SyncEvent::DraftCrdtUpdate { thread_id, update };
            let item = self.shared.store.append_change(&ev, now)?;
            let _ = self.shared.events_tx.send(item);
        }
        Ok(())
    }

    pub fn get_draft_state(&self, thread_id: i64) -> Result<(String, Vec<DraftAttachmentMeta>)> {
        self.shared.store.get_draft_state(thread_id)
    }

    pub fn get_draft_text(&self, thread_id: i64) -> Result<String> {
        self.shared.store.get_draft_text(thread_id)
    }

    pub async fn shutdown(&self) {
        let _ = self.router.shutdown().await;
    }
}

#[derive(Debug, Clone)]
struct PairHandler(Arc<SharedServer>);

impl ProtocolHandler for PairHandler {
    async fn accept(&self, connection: Connection) -> std::result::Result<(), AcceptError> {
        let remote_id = connection.remote_id();
        let (mut send, mut recv) = connection.accept_bi().await?;
        let req_opt: Option<PairRequest> = read_frame(&mut recv, MAX_RPC_FRAME_BYTES)
            .await
            .map_err(|e| AcceptError::from_err(std::io::Error::other(format!("{e:#}"))))?;
        let Some(req) = req_opt else {
            return Ok(());
        };

        let resp = if self.0.auth.verify_and_consume_pairing(&req.secret) {
            self.0.auth.allow(remote_id);
            let now = now_ms();
            let device_name = if req.device_name.trim().is_empty() {
                "Desktop".to_string()
            } else {
                req.device_name.trim().to_string()
            };
            let _ = self.0.store.upsert_paired_peer(&PairedPeer {
                endpoint_id: remote_id.to_string(),
                name: device_name,
                paired_at_ms: now,
                last_seen_ms: now,
            });
            self.0.bridge.on_peers_changed();
            PairResponse::Accepted {
                phone_name: self.0.phone_name.clone(),
                my_number: self.0.my_number.clone(),
            }
        } else {
            PairResponse::Rejected {
                reason: "Invalid or expired pairing ticket".into(),
            }
        };

        let _ = write_frame(&mut send, &resp, MAX_RPC_FRAME_BYTES).await;
        let _ = send.finish();
        let _ = connection.closed().await;
        Ok(())
    }
}

#[derive(Debug, Clone)]
struct PostHandler(Arc<SharedServer>);

impl ProtocolHandler for PostHandler {
    async fn accept(&self, connection: Connection) -> std::result::Result<(), AcceptError> {
        let remote_id = connection.remote_id();
        let _ = self
            .0
            .store
            .touch_peer_seen(&remote_id.to_string(), now_ms());

        let mut is_direct = connection
            .paths()
            .iter()
            .any(|p| p.is_selected() && p.is_ip());
        if is_direct {
            self.0.direct_count.fetch_add(1, Ordering::SeqCst);
        }
        let count = self.0.connected_count.fetch_add(1, Ordering::SeqCst) + 1;
        self.0.bridge.on_connection_changed(count);

        while let Ok((send, recv)) = connection.accept_bi().await {
            let now_direct = connection
                .paths()
                .iter()
                .any(|p| p.is_selected() && p.is_ip());
            if now_direct != is_direct {
                is_direct = now_direct;
                if is_direct {
                    self.0.direct_count.fetch_add(1, Ordering::SeqCst);
                } else {
                    self.0.direct_count.fetch_sub(1, Ordering::SeqCst);
                }
                self.0
                    .bridge
                    .on_connection_changed(self.0.connected_count.load(Ordering::Relaxed));
            }
            let shared = self.0.clone();
            tokio::spawn(async move {
                if let Err(err) = handle_stream(shared, send, recv).await {
                    log::debug!("post stream ended: {err:#}");
                }
            });
        }

        if is_direct {
            self.0.direct_count.fetch_sub(1, Ordering::SeqCst);
        }
        let prev = self.0.connected_count.fetch_sub(1, Ordering::SeqCst);
        self.0.bridge.on_connection_changed(prev.saturating_sub(1));
        Ok(())
    }
}

async fn handle_stream(
    shared: Arc<SharedServer>,
    mut send: iroh::endpoint::SendStream,
    mut recv: iroh::endpoint::RecvStream,
) -> Result<()> {
    let Some(req): Option<ClientRequest> = read_frame(&mut recv, MAX_MEDIA_FRAME_BYTES).await?
    else {
        return Ok(());
    };

    match req {
        ClientRequest::Subscribe { after_seq } => {
            handle_subscribe(shared, &mut send, after_seq).await?;
        }
        other => {
            let resp = handle_rpc(&shared, other);
            let max_size = match resp {
                ServerResponse::Attachment { .. } => MAX_MEDIA_FRAME_BYTES,
                _ => MAX_RPC_FRAME_BYTES,
            };
            write_frame(&mut send, &resp, max_size).await?;
            let _ = send.finish();
        }
    }
    Ok(())
}

async fn handle_subscribe(
    shared: Arc<SharedServer>,
    send: &mut iroh::endpoint::SendStream,
    after_seq: i64,
) -> Result<()> {
    // Subscribe BEFORE reading catch-up state so we never miss an event in flight.
    let mut live_rx = shared.events_tx.subscribe();

    let mut sent_seq = after_seq;
    let latest_seq = shared.store.latest_seq()?;

    if after_seq == 0 {
        let snapshot = shared.store.build_full_snapshot()?;
        let mut items = vec![ChangeItem {
            seq: latest_seq,
            event: snapshot,
        }];
        let drafts = shared.store.list_draft_snapshots().unwrap_or_default();
        if !drafts.is_empty() {
            items.push(ChangeItem {
                seq: latest_seq,
                event: SyncEvent::DraftsSnapshot(drafts),
            });
        }
        write_frame(
            send,
            &PushFrame::Batch {
                items,
                latest_seq,
                has_more: false,
            },
            MAX_MEDIA_FRAME_BYTES,
        )
        .await?;
        sent_seq = latest_seq;
    } else {
        loop {
            let chunk = shared.store.changes_since(sent_seq, 200)?;
            if chunk.is_empty() {
                write_frame(
                    send,
                    &PushFrame::Batch {
                        items: vec![],
                        latest_seq,
                        has_more: false,
                    },
                    MAX_RPC_FRAME_BYTES,
                )
                .await?;
                break;
            }
            let last_in_chunk = chunk.last().map(|c| c.seq).unwrap_or(sent_seq);
            let has_more = chunk.len() == 200;
            write_frame(
                send,
                &PushFrame::Batch {
                    items: chunk,
                    latest_seq,
                    has_more,
                },
                MAX_MEDIA_FRAME_BYTES,
            )
            .await?;
            sent_seq = last_in_chunk;
            if !has_more {
                break;
            }
        }
    }

    if let Ok(Some(status)) = shared.store.load_phone_status() {
        write_frame(send, &PushFrame::Status(status), MAX_RPC_FRAME_BYTES).await?;
    }

    loop {
        match live_rx.recv().await {
            Ok(item) => {
                if item.seq <= sent_seq {
                    continue;
                }
                sent_seq = item.seq;
                write_frame(send, &PushFrame::Live(item), MAX_MEDIA_FRAME_BYTES).await?;
            }
            Err(broadcast::error::RecvError::Lagged(_)) => {
                // Catch up from SQLite change_log on lag
                let missed = shared.store.changes_since(sent_seq, 200)?;
                for item in missed {
                    sent_seq = item.seq;
                    write_frame(send, &PushFrame::Live(item), MAX_MEDIA_FRAME_BYTES).await?;
                }
            }
            Err(broadcast::error::RecvError::Closed) => break,
        }
    }
    Ok(())
}

fn handle_rpc(shared: &Arc<SharedServer>, req: ClientRequest) -> ServerResponse {
    match req {
        ClientRequest::SendSms {
            client_msg_id,
            recipients,
            body,
            subscription_id,
        } => {
            if let Ok(Some((local_id, thread_id))) = shared.store.find_dedup(&client_msg_id) {
                return ServerResponse::SendAck {
                    client_msg_id,
                    msg_id: local_id,
                    thread_id,
                    status: MessageStatus::Sent,
                };
            }
            match shared
                .bridge
                .send_sms(client_msg_id.clone(), recipients, body, subscription_id)
            {
                Ok((msg_id, thread_id, status)) => {
                    let _ = shared
                        .store
                        .record_dedup(&client_msg_id, &msg_id, thread_id, now_ms());
                    ServerResponse::SendAck {
                        client_msg_id,
                        msg_id,
                        thread_id,
                        status,
                    }
                }
                Err(e) => ServerResponse::Error {
                    message: format!("{e:#}"),
                },
            }
        }
        ClientRequest::SendMms {
            client_msg_id,
            recipients,
            body,
            attachments,
            subscription_id,
        } => {
            if let Ok(Some((local_id, thread_id))) = shared.store.find_dedup(&client_msg_id) {
                return ServerResponse::SendAck {
                    client_msg_id,
                    msg_id: local_id,
                    thread_id,
                    status: MessageStatus::Sent,
                };
            }
            match shared.bridge.send_mms(
                client_msg_id.clone(),
                recipients,
                body,
                attachments,
                subscription_id,
            ) {
                Ok((msg_id, thread_id, status)) => {
                    let _ = shared
                        .store
                        .record_dedup(&client_msg_id, &msg_id, thread_id, now_ms());
                    ServerResponse::SendAck {
                        client_msg_id,
                        msg_id,
                        thread_id,
                        status,
                    }
                }
                Err(e) => ServerResponse::Error {
                    message: format!("{e:#}"),
                },
            }
        }
        ClientRequest::GetAttachment { part_id } => match shared.bridge.get_attachment(&part_id) {
            Ok(Some((mime_type, filename, data))) => ServerResponse::Attachment {
                part_id,
                mime_type,
                filename,
                data,
            },
            Ok(None) => ServerResponse::Error {
                message: format!("attachment not found: {part_id}"),
            },
            Err(e) => ServerResponse::Error {
                message: format!("{e:#}"),
            },
        },
        ClientRequest::MarkThreadRead {
            thread_id,
            read_up_to_ms,
        } => {
            if read_up_to_ms <= 0 {
                let _ = shared.store.set_thread_unread(thread_id, true, now_ms());
            } else {
                let _ = shared.store.advance_thread_read(thread_id, read_up_to_ms);
            }
            match shared.bridge.mark_read(thread_id, read_up_to_ms) {
                Ok(()) => {
                    if let Ok(item) = shared.store.append_change(
                        &SyncEvent::ThreadReadUpdated {
                            thread_id,
                            read_up_to_ms,
                        },
                        now_ms(),
                    ) {
                        let _ = shared.events_tx.send(item);
                    }
                    ServerResponse::Ok
                }
                Err(e) => ServerResponse::Error {
                    message: format!("{e:#}"),
                },
            }
        }
        ClientRequest::UpdateThreadFlags { thread_id, flags } => {
            let _ = shared.store.update_thread_flags(thread_id, &flags);
            match shared.bridge.update_thread_flags(thread_id, flags.clone()) {
                Ok(()) => {
                    if let Ok(item) = shared.store.append_change(
                        &SyncEvent::ThreadFlagsUpdated { thread_id, flags },
                        now_ms(),
                    ) {
                        let _ = shared.events_tx.send(item);
                    }
                    ServerResponse::Ok
                }
                Err(e) => ServerResponse::Error {
                    message: format!("{e:#}"),
                },
            }
        }
        ClientRequest::DeleteMessage { msg_id } => {
            let _ = shared.store.delete_message(&msg_id);
            match shared.bridge.delete_message(&msg_id) {
                Ok(()) => ServerResponse::Ok,
                Err(e) => ServerResponse::Error {
                    message: format!("{e:#}"),
                },
            }
        }
        ClientRequest::DeleteThread { thread_id } => {
            let _ = shared.store.delete_thread(thread_id);
            match shared.bridge.delete_thread(thread_id) {
                Ok(()) => {
                    if let Ok(item) = shared
                        .store
                        .append_change(&SyncEvent::ThreadDeleted { thread_id }, now_ms())
                    {
                        let _ = shared.events_tx.send(item);
                    }
                    ServerResponse::Ok
                }
                Err(e) => ServerResponse::Error {
                    message: format!("{e:#}"),
                },
            }
        }
        ClientRequest::RequestFullResync => match shared.bridge.request_resync() {
            Ok(()) => ServerResponse::Ok,
            Err(e) => ServerResponse::Error {
                message: format!("{e:#}"),
            },
        },
        ClientRequest::SyncDraft { thread_id, update } => {
            let now = now_ms();
            match shared.store.merge_remote_draft(thread_id, &update, now) {
                Ok((snapshot, text, attachments, changed)) => {
                    if changed {
                        if let Ok(item) = shared.store.append_change(
                            &SyncEvent::DraftCrdtUpdate {
                                thread_id,
                                update: snapshot.clone(),
                            },
                            now,
                        ) {
                            let _ = shared.events_tx.send(item);
                        }
                        shared.bridge.on_draft_changed(
                            thread_id,
                            text.clone(),
                            attachments.clone(),
                        );
                    }
                    ServerResponse::DraftMerged {
                        thread_id,
                        snapshot,
                        text,
                        attachments,
                    }
                }
                Err(e) => ServerResponse::Error {
                    message: format!("{e:#}"),
                },
            }
        }
        ClientRequest::UploadDraftAttachment {
            id,
            mime_type,
            filename,
            data,
        } => match shared
            .store
            .save_draft_attachment_bytes(&id, &mime_type, &filename, &data)
        {
            Ok(_) => ServerResponse::Ok,
            Err(e) => ServerResponse::Error {
                message: format!("{e:#}"),
            },
        },
        ClientRequest::GetDraftAttachment { id } => {
            match shared.store.read_draft_attachment_bytes(&id) {
                Ok(Some((mime_type, filename, data))) => ServerResponse::Attachment {
                    part_id: id,
                    mime_type,
                    filename: Some(filename),
                    data,
                },
                Ok(None) => ServerResponse::Error {
                    message: format!("draft attachment not found: {id}"),
                },
                Err(e) => ServerResponse::Error {
                    message: format!("{e:#}"),
                },
            }
        }
        ClientRequest::Subscribe { .. } => ServerResponse::Error {
            message: "internal routing error".into(),
        },
    }
}
