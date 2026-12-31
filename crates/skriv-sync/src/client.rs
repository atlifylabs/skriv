//! Desktop-side Iroh 1.7 sync client + offline SQLite mirror + outbox flusher.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use async_channel::Sender;
use iroh::endpoint::{Connection, ConnectionError, IdleTimeout, QuicTransportConfig, presets};
use iroh::protocol::{AcceptError, ProtocolHandler, Router};
use iroh::{Endpoint, EndpointAddr, TransportAddr};
use rand::RngCore;
use skriv_proto::wire::{PairingTicket, read_frame, write_frame};
use skriv_proto::{
    ClientRequest, DraftAttachmentMeta, InlineAttachment, MAX_MEDIA_FRAME_BYTES,
    MAX_RPC_FRAME_BYTES, PAIR_ALPN, POST_ALPN, PairRequest, PairResponse, PhoneStatus, PushFrame,
    REVERSE_PAIR_ALPN, ReversePairRequest, ReversePairResponse, ServerResponse, ThreadFlags,
};
use skriv_store::{OutboxEntry, SkrivStore};
use subtle::ConstantTimeEq;
use tokio::sync::{Mutex, Notify};
use uuid::Uuid;

use crate::{load_or_create_secret_key, now_ms};

const META_PAIRED_ADDR: &str = "paired_phone_addr";
const META_PHONE_NAME: &str = "paired_phone_name";
const META_MY_NUMBER: &str = "paired_my_number";
const META_LAST_SEQ: &str = "sync_last_seq";
const META_DIRECT_ONLY: &str = "direct_only";
const META_CUSTOM_RELAY: &str = "custom_relay_url";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConnectionState {
    Unpaired,
    Connecting,
    Connected {
        phone_name: String,
        direct: bool,
        rtt_ms: Option<u32>,
    },
    Offline {
        phone_name: String,
        reason: String,
    },
}

#[derive(Debug, Clone)]
pub enum DesktopEvent {
    ConnectionChanged(ConnectionState),
    DataChanged,
    PhoneStatusUpdated(PhoneStatus),
    AttachmentReady {
        part_id: String,
        path: PathBuf,
    },
    DraftUpdated {
        thread_id: i64,
        text: String,
        attachments: Vec<DraftAttachmentMeta>,
    },
    DraftAttachmentReady {
        id: String,
        path: PathBuf,
    },
    Notice(String),
    Error(String),
}

#[derive(Debug, Clone)]
pub enum DesktopCommand {
    Reconnect,
    Unpair,
}

struct ReversePairSlot {
    secret: [u8; 16],
    device_name: String,
    expires_at: std::time::Instant,
}

struct ClientInner {
    endpoint_id: String,
    endpoint: Mutex<Endpoint>,
    router: Mutex<Router>,
    use_n0_preset: bool,
    direct_only: AtomicBool,
    custom_relay: std::sync::RwLock<String>,
    store: SkrivStore,
    events: Sender<DesktopEvent>,
    active_conn: Mutex<Option<Connection>>,
    draft_sync_lock: Mutex<()>,
    reverse_pair: Arc<std::sync::Mutex<Option<ReversePairSlot>>>,
    show_connecting: Arc<AtomicBool>,
    wake: Arc<Notify>,
    shutdown: Notify,
}

#[derive(Clone)]
struct ReversePairHandler {
    store: SkrivStore,
    events: Sender<DesktopEvent>,
    reverse_pair: Arc<std::sync::Mutex<Option<ReversePairSlot>>>,
    show_connecting: Arc<AtomicBool>,
    wake: Arc<Notify>,
}

impl std::fmt::Debug for ReversePairHandler {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ReversePairHandler").finish()
    }
}

impl ProtocolHandler for ReversePairHandler {
    async fn accept(&self, connection: Connection) -> std::result::Result<(), AcceptError> {
        let (mut send, mut recv) = connection.accept_bi().await?;
        let req_opt: Option<ReversePairRequest> = read_frame(&mut recv, MAX_RPC_FRAME_BYTES)
            .await
            .map_err(|e| AcceptError::from_err(std::io::Error::other(format!("{e:#}"))))?;
        let Some(req) = req_opt else {
            return Ok(());
        };

        let matched_name = {
            let mut guard = self.reverse_pair.lock().unwrap();
            if let Some(slot) = guard.as_ref() {
                if std::time::Instant::now() <= slot.expires_at
                    && bool::from(slot.secret.ct_eq(&req.secret))
                {
                    let name = slot.device_name.clone();
                    *guard = None;
                    Some(name)
                } else {
                    None
                }
            } else {
                None
            }
        };

        let resp = if let Some(device_name) = matched_name {
            if let Ok(addr_json) = serde_json::to_string(&req.phone_addr) {
                let _ = self.store.set_meta(META_PAIRED_ADDR, &addr_json);
                let _ = self.store.set_meta(META_PHONE_NAME, &req.phone_name);
                if let Some(num) = req.my_number {
                    let _ = self.store.set_meta(META_MY_NUMBER, &num);
                }
                let _ = self.store.set_meta(META_LAST_SEQ, "0");
            }
            let _ = self
                .events
                .send(DesktopEvent::Notice(format!(
                    "Paired with {}",
                    req.phone_name
                )))
                .await;
            self.show_connecting.store(true, Ordering::SeqCst);
            self.wake.notify_one();
            ReversePairResponse::Accepted { device_name }
        } else {
            ReversePairResponse::Rejected {
                reason: "Invalid or expired desktop QR code".into(),
            }
        };

        let _ = write_frame(&mut send, &resp, MAX_RPC_FRAME_BYTES).await;
        let _ = send.finish();
        let _ = connection.closed().await;
        Ok(())
    }
}

#[derive(Clone)]
pub struct SkrivDesktopEngine {
    inner: Arc<ClientInner>,
}

fn desktop_transport_config() -> QuicTransportConfig {
    QuicTransportConfig::builder()
        .keep_alive_interval(Duration::from_secs(2))
        .default_path_keep_alive_interval(Duration::from_secs(2))
        .default_path_max_idle_timeout(Duration::from_secs(7))
        .max_idle_timeout(Some(
            IdleTimeout::try_from(Duration::from_secs(7)).expect("valid idle timeout"),
        ))
        .build()
}

async fn bind_desktop_endpoint(
    store: &SkrivStore,
    use_n0_preset: bool,
    direct_only: bool,
    custom_relay: &str,
) -> Result<Endpoint> {
    let sk = load_or_create_secret_key(store.data_dir())?;
    let transport = desktop_transport_config();
    let custom_opt = (!custom_relay.trim().is_empty()).then_some(custom_relay.trim());
    let ep = if use_n0_preset && direct_only {
        Endpoint::builder(presets::N0DisableRelay)
            .secret_key(sk)
            .transport_config(transport)
            .bind()
            .await
            .context("bind desktop iroh N0DisableRelay endpoint")?
    } else if use_n0_preset {
        Endpoint::builder(presets::N0)
            .relay_mode(crate::atlify_relay_mode_with_override(custom_opt))
            .secret_key(sk)
            .transport_config(transport)
            .bind()
            .await
            .context("bind desktop iroh N0 endpoint")?
    } else {
        Endpoint::builder(presets::Minimal)
            .secret_key(sk)
            .transport_config(transport)
            .bind()
            .await
            .context("bind desktop iroh Minimal endpoint")?
    };
    Ok(ep)
}

impl SkrivDesktopEngine {
    pub async fn start(
        store: SkrivStore,
        events: Sender<DesktopEvent>,
        use_n0_preset: bool,
    ) -> Result<Self> {
        let direct_only = store
            .get_meta(META_DIRECT_ONLY)
            .ok()
            .flatten()
            .is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"));
        let custom_relay = store
            .get_meta(META_CUSTOM_RELAY)
            .ok()
            .flatten()
            .unwrap_or_default();
        let endpoint =
            bind_desktop_endpoint(&store, use_n0_preset, direct_only, &custom_relay).await?;
        let endpoint_id = endpoint.id().to_string();

        let reverse_pair = Arc::new(std::sync::Mutex::new(None));
        let show_connecting = Arc::new(AtomicBool::new(true));
        let wake_arc = Arc::new(Notify::new());
        let router = Router::builder(endpoint.clone())
            .accept(
                REVERSE_PAIR_ALPN,
                ReversePairHandler {
                    store: store.clone(),
                    events: events.clone(),
                    reverse_pair: reverse_pair.clone(),
                    show_connecting: show_connecting.clone(),
                    wake: wake_arc.clone(),
                },
            )
            .spawn();

        let inner = Arc::new(ClientInner {
            endpoint_id,
            endpoint: Mutex::new(endpoint),
            router: Mutex::new(router),
            use_n0_preset,
            direct_only: AtomicBool::new(direct_only),
            custom_relay: std::sync::RwLock::new(custom_relay),
            store,
            events,
            active_conn: Mutex::new(None),
            draft_sync_lock: Mutex::new(()),
            reverse_pair,
            show_connecting,
            wake: wake_arc,
            shutdown: Notify::new(),
        });

        let loop_inner = inner.clone();
        tokio::spawn(async move {
            sync_loop(loop_inner).await;
        });

        Ok(Self { inner })
    }

    pub fn is_direct_only(&self) -> bool {
        self.inner.direct_only.load(Ordering::Relaxed)
    }

    pub fn custom_relay(&self) -> String {
        self.inner
            .custom_relay
            .read()
            .map(|s| s.clone())
            .unwrap_or_default()
    }

    async fn rebind_endpoint(&self) -> Result<()> {
        let direct_only = self.is_direct_only();
        let custom_relay = self.custom_relay();
        let new_ep = bind_desktop_endpoint(
            &self.inner.store,
            self.inner.use_n0_preset,
            direct_only,
            &custom_relay,
        )
        .await?;
        let new_router = Router::builder(new_ep.clone())
            .accept(
                REVERSE_PAIR_ALPN,
                ReversePairHandler {
                    store: self.inner.store.clone(),
                    events: self.inner.events.clone(),
                    reverse_pair: self.inner.reverse_pair.clone(),
                    show_connecting: self.inner.show_connecting.clone(),
                    wake: self.inner.wake.clone(),
                },
            )
            .spawn();

        if let Some(conn) = self.inner.active_conn.lock().await.take() {
            conn.close(0u32.into(), b"mode_changed");
        }
        let old_router = {
            let mut ep_guard = self.inner.endpoint.lock().await;
            let mut rt_guard = self.inner.router.lock().await;
            *ep_guard = new_ep;
            std::mem::replace(&mut *rt_guard, new_router)
        };
        let _ = old_router.shutdown().await;
        self.inner.show_connecting.store(true, Ordering::SeqCst);
        self.inner.wake.notify_one();
        Ok(())
    }

    /// Live-toggle Local / Direct-only mode (disables all Iroh relays immediately without restarting).
    pub async fn set_direct_only(&self, enabled: bool) -> Result<()> {
        self.inner
            .store
            .set_meta(META_DIRECT_ONLY, if enabled { "1" } else { "0" })?;
        self.inner.direct_only.store(enabled, Ordering::SeqCst);
        self.rebind_endpoint().await
    }

    /// Persist a custom comma-separated relay URL override (or empty string to restore defaults)
    /// and rebind the Iroh endpoint live without restarting.
    pub async fn set_custom_relay(&self, raw: &str) -> Result<()> {
        let cleaned = raw.trim();
        crate::parse_custom_relay_urls(cleaned).map_err(|e| anyhow::anyhow!(e))?;
        self.inner.store.set_meta(META_CUSTOM_RELAY, cleaned)?;
        if let Ok(mut guard) = self.inner.custom_relay.write() {
            *guard = cleaned.to_string();
        }
        self.rebind_endpoint().await
    }

    /// Generate a QR pairing ticket on the desktop so the Kompakt can simply scan the screen!
    pub async fn begin_qr_pairing(&self, device_name: String, ttl_secs: u64) -> Result<String> {
        let ep = self.inner.endpoint.lock().await.clone();
        if !self.is_direct_only() {
            // Wait briefly for relay/address discovery so the QR contains reachable relay info
            let _ = tokio::time::timeout(Duration::from_secs(4), ep.online()).await;
        }
        let mut secret = [0u8; 16];
        rand::rng().fill_bytes(&mut secret);
        {
            let mut guard = self.inner.reverse_pair.lock().unwrap();
            *guard = Some(ReversePairSlot {
                secret,
                device_name: if device_name.trim().is_empty() {
                    "Desktop".into()
                } else {
                    device_name.trim().to_string()
                },
                expires_at: std::time::Instant::now() + Duration::from_secs(ttl_secs),
            });
        }
        PairingTicket::new(ep.addr(), secret).encode()
    }

    pub fn store(&self) -> &SkrivStore {
        &self.inner.store
    }

    pub fn endpoint_id(&self) -> String {
        self.inner.endpoint_id.clone()
    }

    pub fn paired_phone_name(&self) -> Option<String> {
        self.inner.store.get_meta(META_PHONE_NAME).ok().flatten()
    }

    pub fn is_paired(&self) -> bool {
        self.inner
            .store
            .get_meta(META_PAIRED_ADDR)
            .ok()
            .flatten()
            .is_some()
    }

    pub fn wake_reconnect(&self) {
        self.inner.show_connecting.store(true, Ordering::SeqCst);
        self.inner.wake.notify_one();
    }

    /// Pair with a Kompakt using its `skriv-pair:...` ticket.
    pub async fn pair(&self, ticket_str: String, device_name: String) -> Result<String> {
        let ticket = PairingTicket::decode(&ticket_str)?;
        let ep = self.inner.endpoint.lock().await.clone();
        let mut dial_addr = ticket.addr.clone();
        if self.is_direct_only() {
            dial_addr
                .addrs
                .retain(|a| matches!(a, TransportAddr::Ip(_)));
        }
        let conn = tokio::time::timeout(Duration::from_secs(20), ep.connect(dial_addr, PAIR_ALPN))
            .await
            .context("pairing connection timed out")?
            .context("pairing connection failed")?;

        let (mut send, mut recv) = conn.open_bi().await.context("open pairing stream")?;
        write_frame(
            &mut send,
            &PairRequest {
                secret: ticket.secret,
                device_name,
            },
            MAX_RPC_FRAME_BYTES,
        )
        .await?;
        let _ = send.finish();

        let resp: PairResponse = read_frame(&mut recv, MAX_RPC_FRAME_BYTES)
            .await?
            .ok_or_else(|| anyhow!("phone closed pairing stream without response"))?;
        conn.close(0u32.into(), b"paired");

        match resp {
            PairResponse::Accepted {
                phone_name,
                my_number,
            } => {
                let addr_json = serde_json::to_string(&ticket.addr)?;
                self.inner.store.set_meta(META_PAIRED_ADDR, &addr_json)?;
                self.inner.store.set_meta(META_PHONE_NAME, &phone_name)?;
                if let Some(num) = my_number {
                    self.inner.store.set_meta(META_MY_NUMBER, &num)?;
                }
                self.inner.store.set_meta(META_LAST_SEQ, "0")?;
                self.inner.show_connecting.store(true, Ordering::SeqCst);
                self.inner.wake.notify_one();
                Ok(phone_name)
            }
            PairResponse::Rejected { reason } => bail!("Pairing rejected: {reason}"),
        }
    }

    pub async fn unpair(&self) -> Result<()> {
        self.inner.store.delete_meta(META_PAIRED_ADDR)?;
        self.inner.store.delete_meta(META_PHONE_NAME)?;
        self.inner.store.delete_meta(META_MY_NUMBER)?;
        self.inner.store.set_meta(META_LAST_SEQ, "0")?;
        if let Some(conn) = self.inner.active_conn.lock().await.take() {
            conn.close(0u32.into(), b"unpaired");
        }
        let _ = self
            .inner
            .events
            .send(DesktopEvent::ConnectionChanged(ConnectionState::Unpaired))
            .await;
        self.inner.wake.notify_one();
        Ok(())
    }

    /// Send an SMS (or queue it in the offline outbox if the phone is unreachable).
    pub async fn send_sms(
        &self,
        recipients: Vec<String>,
        body: String,
        subscription_id: i32,
    ) -> Result<String> {
        let client_msg_id = Uuid::new_v4().to_string();
        self.send_sms_with_id(client_msg_id.clone(), recipients, body, subscription_id)
            .await?;
        Ok(client_msg_id)
    }

    pub async fn send_sms_with_id(
        &self,
        client_msg_id: String,
        recipients: Vec<String>,
        body: String,
        subscription_id: i32,
    ) -> Result<()> {
        let created_at_ms = now_ms();
        self.inner.store.enqueue_outbox(&OutboxEntry {
            client_msg_id: client_msg_id.clone(),
            recipients: recipients.clone(),
            body: body.clone(),
            attachment_paths: vec![],
            subscription_id,
            created_at_ms,
            state: "queued".into(),
            error: None,
        })?;
        let _ = self.inner.events.send(DesktopEvent::DataChanged).await;

        if let Some(conn) = self.current_conn().await {
            let req = ClientRequest::SendSms {
                client_msg_id: client_msg_id.clone(),
                recipients,
                body: body.clone(),
                subscription_id,
            };
            match send_rpc(&conn, &req).await {
                Ok(ServerResponse::SendAck {
                    msg_id,
                    thread_id,
                    status,
                    ..
                }) => {
                    self.inner.store.promote_outbox_to_message(
                        &client_msg_id,
                        &msg_id,
                        thread_id,
                        status,
                        &body,
                        &[],
                        false,
                        subscription_id,
                        created_at_ms,
                    )?;
                    let _ = self.inner.events.send(DesktopEvent::DataChanged).await;
                }
                Ok(ServerResponse::Error { message }) => {
                    self.inner
                        .store
                        .mark_outbox_failed(&client_msg_id, &message)?;
                    let _ = self.inner.events.send(DesktopEvent::DataChanged).await;
                    let _ = self
                        .inner
                        .events
                        .send(DesktopEvent::Error(message.clone()))
                        .await;
                    bail!("{message}");
                }
                Err(e) => {
                    log::warn!("send_sms deferred to outbox: {e:#}");
                    self.inner.wake.notify_one();
                }
                _ => {}
            }
        } else {
            self.inner.wake.notify_one();
        }
        Ok(())
    }

    /// Send a 1:1 or Group MMS with optional image/media files (or queue offline).
    pub async fn send_mms(
        &self,
        recipients: Vec<String>,
        body: String,
        attachment_paths: Vec<PathBuf>,
        subscription_id: i32,
    ) -> Result<String> {
        let client_msg_id = Uuid::new_v4().to_string();
        self.send_mms_with_id(
            client_msg_id.clone(),
            recipients,
            body,
            attachment_paths,
            subscription_id,
        )
        .await?;
        Ok(client_msg_id)
    }

    pub async fn send_mms_with_id(
        &self,
        client_msg_id: String,
        recipients: Vec<String>,
        body: String,
        attachment_paths: Vec<PathBuf>,
        subscription_id: i32,
    ) -> Result<()> {
        let created_at_ms = now_ms();
        let path_strings: Vec<String> = attachment_paths
            .iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect();
        self.inner.store.enqueue_outbox(&OutboxEntry {
            client_msg_id: client_msg_id.clone(),
            recipients: recipients.clone(),
            body: body.clone(),
            attachment_paths: path_strings.clone(),
            subscription_id,
            created_at_ms,
            state: "queued".into(),
            error: None,
        })?;
        let _ = self.inner.events.send(DesktopEvent::DataChanged).await;

        if let Some(conn) = self.current_conn().await {
            let attachments = match load_inline_attachments(&path_strings) {
                Ok(a) => a,
                Err(e) => {
                    let msg = format!("{e:#}");
                    self.inner.store.mark_outbox_failed(&client_msg_id, &msg)?;
                    let _ = self.inner.events.send(DesktopEvent::DataChanged).await;
                    let _ = self
                        .inner
                        .events
                        .send(DesktopEvent::Error(msg.clone()))
                        .await;
                    return Err(e);
                }
            };
            let req = ClientRequest::SendMms {
                client_msg_id: client_msg_id.clone(),
                recipients,
                body: body.clone(),
                attachments,
                subscription_id,
            };
            match send_rpc(&conn, &req).await {
                Ok(ServerResponse::SendAck {
                    msg_id,
                    thread_id,
                    status,
                    ..
                }) => {
                    self.inner.store.promote_outbox_to_message(
                        &client_msg_id,
                        &msg_id,
                        thread_id,
                        status,
                        &body,
                        &path_strings,
                        true,
                        subscription_id,
                        created_at_ms,
                    )?;
                    let _ = self.inner.events.send(DesktopEvent::DataChanged).await;
                }
                Ok(ServerResponse::Error { message }) => {
                    self.inner
                        .store
                        .mark_outbox_failed(&client_msg_id, &message)?;
                    let _ = self.inner.events.send(DesktopEvent::DataChanged).await;
                    let _ = self
                        .inner
                        .events
                        .send(DesktopEvent::Error(message.clone()))
                        .await;
                    bail!("{message}");
                }
                Err(e) => {
                    log::warn!("send_mms deferred to outbox: {e:#}");
                    self.inner.wake.notify_one();
                }
                _ => {}
            }
        } else {
            self.inner.wake.notify_one();
        }
        Ok(())
    }

    pub async fn retry_outbox_entry(&self, client_msg_id: String) -> Result<()> {
        if self.inner.store.requeue_outbox(&client_msg_id)?.is_some() {
            let _ = self.inner.events.send(DesktopEvent::DataChanged).await;
            if let Some(conn) = self.current_conn().await {
                flush_outbox(&self.inner, &conn).await;
            } else {
                self.inner.wake.notify_one();
            }
        }
        Ok(())
    }

    pub async fn fetch_attachment(&self, part_id: String) -> Result<PathBuf> {
        if let Some(cached) = self.inner.store.get_cached_attachment(&part_id)? {
            return Ok(cached);
        }
        let conn = self
            .current_conn()
            .await
            .ok_or_else(|| anyhow!("Phone is offline"))?;
        let resp = send_rpc(
            &conn,
            &ClientRequest::GetAttachment {
                part_id: part_id.clone(),
            },
        )
        .await?;
        match resp {
            ServerResponse::Attachment {
                part_id,
                mime_type,
                filename,
                data,
            } => {
                let path = self.inner.store.save_cached_attachment(
                    &part_id,
                    &mime_type,
                    filename.as_deref(),
                    &data,
                )?;
                let _ = self
                    .inner
                    .events
                    .send(DesktopEvent::AttachmentReady {
                        part_id,
                        path: path.clone(),
                    })
                    .await;
                Ok(path)
            }
            ServerResponse::Error { message } => bail!("{message}"),
            _ => bail!("unexpected attachment response"),
        }
    }

    pub async fn mark_thread_read(&self, thread_id: i64, read_up_to_ms: i64) -> Result<()> {
        if read_up_to_ms <= 0 {
            self.inner
                .store
                .set_thread_unread(thread_id, true, now_ms())?;
        } else {
            self.inner
                .store
                .advance_thread_read(thread_id, read_up_to_ms)?;
        }
        let _ = self.inner.events.send(DesktopEvent::DataChanged).await;
        if let Some(conn) = self.current_conn().await {
            let _ = send_rpc(
                &conn,
                &ClientRequest::MarkThreadRead {
                    thread_id,
                    read_up_to_ms,
                },
            )
            .await;
        }
        Ok(())
    }

    pub async fn update_thread_flags(&self, thread_id: i64, flags: ThreadFlags) -> Result<()> {
        self.inner.store.update_thread_flags(thread_id, &flags)?;
        let _ = self.inner.events.send(DesktopEvent::DataChanged).await;
        if let Some(conn) = self.current_conn().await {
            let _ = send_rpc(
                &conn,
                &ClientRequest::UpdateThreadFlags { thread_id, flags },
            )
            .await;
        }
        Ok(())
    }

    pub async fn delete_message(&self, msg_id: String) -> Result<()> {
        self.inner.store.delete_message(&msg_id)?;
        let _ = self.inner.events.send(DesktopEvent::DataChanged).await;
        if let Some(conn) = self.current_conn().await {
            let _ = send_rpc(&conn, &ClientRequest::DeleteMessage { msg_id }).await;
        }
        Ok(())
    }

    pub async fn delete_thread(&self, thread_id: i64) -> Result<()> {
        self.inner.store.delete_thread(thread_id)?;
        let _ = self.inner.events.send(DesktopEvent::DataChanged).await;
        if let Some(conn) = self.current_conn().await {
            let _ = send_rpc(&conn, &ClientRequest::DeleteThread { thread_id }).await;
        }
        Ok(())
    }

    pub async fn request_full_resync(&self) -> Result<()> {
        self.inner.store.set_meta(META_LAST_SEQ, "0")?;
        if let Some(conn) = self.current_conn().await {
            let _ = send_rpc(&conn, &ClientRequest::RequestFullResync).await;
            conn.close(0u32.into(), b"resync");
        }
        self.inner.show_connecting.store(true, Ordering::SeqCst);
        self.inner.wake.notify_one();
        Ok(())
    }

    /// Apply a local desktop draft edit into the thread's Loro CRDT and sync with the Kompakt.
    pub async fn update_local_draft(&self, thread_id: i64, text: String) -> Result<String> {
        let _guard = self.inner.draft_sync_lock.lock().await;
        let now = now_ms();
        let Some((update, local_text)) =
            self.inner.store.apply_local_draft(thread_id, &text, now)?
        else {
            return self.inner.store.get_draft_text(thread_id);
        };
        if let Some(conn) = self.current_conn().await {
            if let Ok(ServerResponse::DraftMerged { snapshot, .. }) =
                send_rpc(&conn, &ClientRequest::SyncDraft { thread_id, update }).await
            {
                let (_, merged, attachments, changed) =
                    self.inner
                        .store
                        .merge_remote_draft(thread_id, &snapshot, now_ms())?;
                if changed {
                    let _ = self
                        .inner
                        .events
                        .send(DesktopEvent::DraftUpdated {
                            thread_id,
                            text: merged.clone(),
                            attachments,
                        })
                        .await;
                }
                return Ok(merged);
            }
        }
        Ok(local_text)
    }

    /// Serialized, coalesced sync of the thread's latest Loro draft snapshot to Kompakt.
    /// Safe against rapid keystrokes followed immediately by Enter/Send: never re-inserts
    /// old characters and only notifies the UI if Kompakt actually contributed a remote change.
    pub async fn sync_thread_draft(&self, thread_id: i64) -> Result<()> {
        let _guard = self.inner.draft_sync_lock.lock().await;
        let Some(conn) = self.current_conn().await else {
            return Ok(());
        };
        let update = self.inner.store.export_draft_snapshot(thread_id)?;
        if let Ok(ServerResponse::DraftMerged { snapshot, .. }) =
            send_rpc(&conn, &ClientRequest::SyncDraft { thread_id, update }).await
        {
            let (_, merged, attachments, changed) =
                self.inner
                    .store
                    .merge_remote_draft(thread_id, &snapshot, now_ms())?;
            if changed {
                let _ = self
                    .inner
                    .events
                    .send(DesktopEvent::DraftUpdated {
                        thread_id,
                        text: merged,
                        attachments,
                    })
                    .await;
            }
        }
        Ok(())
    }

    /// Stage a local file/pasted image into the thread's Loro CRDT draft and upload its bytes to Kompakt.
    pub async fn add_local_draft_attachment(
        &self,
        thread_id: i64,
        source_path: PathBuf,
    ) -> Result<(DraftAttachmentMeta, PathBuf)> {
        let data = std::fs::read(&source_path)
            .with_context(|| format!("read draft attachment {}", source_path.display()))?;
        let filename = source_path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("photo.png")
            .to_string();
        let mime_type = guess_mime(&source_path).to_string();
        let id = format!("datt-{}", Uuid::new_v4());
        let saved_path = self
            .inner
            .store
            .save_draft_attachment_bytes(&id, &mime_type, &filename, &data)?;
        let meta = DraftAttachmentMeta {
            id: id.clone(),
            mime_type: mime_type.clone(),
            filename: filename.clone(),
            size_bytes: data.len() as u64,
        };
        let (update, all_atts) =
            self.inner
                .store
                .add_local_draft_attachment(thread_id, &meta, now_ms())?;
        let text = self
            .inner
            .store
            .get_draft_text(thread_id)
            .unwrap_or_default();
        let _ = self
            .inner
            .events
            .send(DesktopEvent::DraftAttachmentReady {
                id: id.clone(),
                path: saved_path.clone(),
            })
            .await;
        let _ = self
            .inner
            .events
            .send(DesktopEvent::DraftUpdated {
                thread_id,
                text,
                attachments: all_atts,
            })
            .await;

        if let Some(conn) = self.current_conn().await {
            // Upload blob FIRST so phone immediately has bytes when CRDT update triggers Kompakt UI!
            let _ = send_rpc(
                &conn,
                &ClientRequest::UploadDraftAttachment {
                    id,
                    mime_type,
                    filename,
                    data,
                },
            )
            .await;
            if let Ok(ServerResponse::DraftMerged { snapshot, .. }) =
                send_rpc(&conn, &ClientRequest::SyncDraft { thread_id, update }).await
            {
                let (_, merged_text, merged_atts, changed) =
                    self.inner
                        .store
                        .merge_remote_draft(thread_id, &snapshot, now_ms())?;
                if changed {
                    let _ = self
                        .inner
                        .events
                        .send(DesktopEvent::DraftUpdated {
                            thread_id,
                            text: merged_text,
                            attachments: merged_atts,
                        })
                        .await;
                }
            }
        }
        Ok((meta, saved_path))
    }

    pub async fn remove_local_draft_attachment(
        &self,
        thread_id: i64,
        att_id: String,
    ) -> Result<()> {
        let Some((update, all_atts)) =
            self.inner
                .store
                .remove_local_draft_attachment(thread_id, &att_id, now_ms())?
        else {
            return Ok(());
        };
        let text = self
            .inner
            .store
            .get_draft_text(thread_id)
            .unwrap_or_default();
        let _ = self
            .inner
            .events
            .send(DesktopEvent::DraftUpdated {
                thread_id,
                text,
                attachments: all_atts,
            })
            .await;
        if let Some(conn) = self.current_conn().await {
            if let Ok(ServerResponse::DraftMerged { snapshot, .. }) =
                send_rpc(&conn, &ClientRequest::SyncDraft { thread_id, update }).await
            {
                let (_, merged_text, merged_atts, changed) =
                    self.inner
                        .store
                        .merge_remote_draft(thread_id, &snapshot, now_ms())?;
                if changed {
                    let _ = self
                        .inner
                        .events
                        .send(DesktopEvent::DraftUpdated {
                            thread_id,
                            text: merged_text,
                            attachments: merged_atts,
                        })
                        .await;
                }
            }
        }
        Ok(())
    }

    pub async fn fetch_draft_attachment(&self, id: String) -> Result<PathBuf> {
        if let Some(cached) = self.inner.store.get_draft_attachment_path(&id)? {
            return Ok(cached);
        }
        let conn = self
            .current_conn()
            .await
            .ok_or_else(|| anyhow!("Phone is offline"))?;
        let resp = send_rpc(&conn, &ClientRequest::GetDraftAttachment { id: id.clone() }).await?;
        match resp {
            ServerResponse::Attachment {
                mime_type,
                filename,
                data,
                ..
            } => {
                let path = self.inner.store.save_draft_attachment_bytes(
                    &id,
                    &mime_type,
                    filename.as_deref().unwrap_or("photo.jpg"),
                    &data,
                )?;
                let _ = self
                    .inner
                    .events
                    .send(DesktopEvent::DraftAttachmentReady {
                        id,
                        path: path.clone(),
                    })
                    .await;
                Ok(path)
            }
            ServerResponse::Error { message } => bail!("{message}"),
            _ => bail!("unexpected draft attachment response"),
        }
    }

    pub async fn sync_draft_update(&self, thread_id: i64, update: Vec<u8>) -> Result<()> {
        let _guard = self.inner.draft_sync_lock.lock().await;
        if let Some(conn) = self.current_conn().await {
            let _ = send_rpc(&conn, &ClientRequest::SyncDraft { thread_id, update }).await;
        }
        Ok(())
    }

    pub async fn clear_local_draft(&self, thread_id: i64) -> Result<()> {
        let Some(update) = self.inner.store.clear_local_draft(thread_id, now_ms())? else {
            return Ok(());
        };
        let _ = self
            .inner
            .events
            .send(DesktopEvent::DraftUpdated {
                thread_id,
                text: String::new(),
                attachments: Vec::new(),
            })
            .await;
        if let Some(conn) = self.current_conn().await {
            let _ = send_rpc(&conn, &ClientRequest::SyncDraft { thread_id, update }).await;
        }
        Ok(())
    }

    pub async fn shutdown(&self) {
        self.inner.shutdown.notify_waiters();
        if let Some(conn) = self.inner.active_conn.lock().await.take() {
            conn.close(0u32.into(), b"shutdown");
        }
        let router = self.inner.router.lock().await.clone();
        let _ = router.shutdown().await;
    }

    async fn current_conn(&self) -> Option<Connection> {
        let guard = self.inner.active_conn.lock().await;
        guard
            .as_ref()
            .filter(|c| c.close_reason().is_none())
            .cloned()
    }
}

async fn sync_loop(inner: Arc<ClientInner>) {
    let mut backoff_secs = 1u64;
    let mut currently_offline = false;
    loop {
        let paired_addr: Option<EndpointAddr> = inner
            .store
            .get_meta(META_PAIRED_ADDR)
            .ok()
            .flatten()
            .and_then(|s| serde_json::from_str(&s).ok());

        let Some(addr) = paired_addr else {
            currently_offline = false;
            inner.show_connecting.store(true, Ordering::SeqCst);
            let _ = inner
                .events
                .send(DesktopEvent::ConnectionChanged(ConnectionState::Unpaired))
                .await;
            tokio::select! {
                _ = inner.wake.notified() => continue,
                _ = inner.shutdown.notified() => return,
            }
        };

        let phone_name = inner
            .store
            .get_meta(META_PHONE_NAME)
            .ok()
            .flatten()
            .unwrap_or_else(|| "Mudita Kompakt".into());

        // Only show "Connecting…" on startup, pairing, mode switch, or explicit Reconnect —
        // silent background retries while Offline stay calmly on "Offline" without flickering.
        if inner.show_connecting.swap(false, Ordering::SeqCst) || !currently_offline {
            let _ = inner
                .events
                .send(DesktopEvent::ConnectionChanged(ConnectionState::Connecting))
                .await;
        }

        let direct_only = inner.direct_only.load(Ordering::Relaxed);
        let custom_relay = inner
            .custom_relay
            .read()
            .map(|s| s.clone())
            .unwrap_or_default();
        let custom_opt = (!custom_relay.trim().is_empty()).then_some(custom_relay.trim());
        let mut dial_addr = prune_stale_cached_addr(&inner.store, addr, custom_opt);

        // Seed the phone's fixed LAN port (47921) alongside any previously seen LAN IP
        // so phones upgraded from older ephemeral-port builds reconnect immediately on Wi-Fi.
        let fixed_lan_hints: Vec<TransportAddr> = dial_addr
            .addrs
            .iter()
            .filter_map(|a| match a {
                TransportAddr::Ip(sock)
                    if is_private_ipv4(sock) && sock.port() != crate::server::DEFAULT_LAN_PORT =>
                {
                    Some(TransportAddr::Ip(std::net::SocketAddr::new(
                        sock.ip(),
                        crate::server::DEFAULT_LAN_PORT,
                    )))
                }
                _ => None,
            })
            .collect();
        dial_addr.addrs.extend(fixed_lan_hints);

        if direct_only {
            dial_addr
                .addrs
                .retain(|a| matches!(a, TransportAddr::Ip(_)));
        } else if inner.use_n0_preset {
            if let Some(active_relays) = crate::configured_relay_urls(custom_opt) {
                // Drop stale cached relays (e.g. from before migrating to Atlify or after
                // changing custom relays).
                dial_addr.addrs.retain(|a| match a {
                    TransportAddr::Relay(r) => active_relays.contains(r),
                    _ => true,
                });
                let has_active_relay = dial_addr
                    .addrs
                    .iter()
                    .any(|a| matches!(a, TransportAddr::Relay(_)));
                if !has_active_relay || currently_offline {
                    // IMPORTANT (Iroh 1.7): `resolve_remote` skips Pkarr/DNS lookup whenever
                    // `EndpointAddr::addrs` is non-empty! So when we have no valid active relay
                    // (or a prior dial failed), clear stale IPs so Iroh queries DNS/Pkarr for
                    // the phone's live home relay (unless a single custom relay is configured).
                    dial_addr = if active_relays.len() == 1 {
                        EndpointAddr::from_parts(
                            dial_addr.id,
                            [TransportAddr::Relay(active_relays[0].clone())],
                        )
                    } else {
                        EndpointAddr::new(dial_addr.id)
                    };
                }
            } else if currently_offline {
                dial_addr = EndpointAddr::new(dial_addr.id);
            }
        }

        let ep = inner.endpoint.lock().await.clone();
        if !direct_only && inner.use_n0_preset {
            // Wait briefly for the local endpoint to establish its home relay socket
            // before dialing so startup doesn't waste attempt 1 while relay auth is in flight.
            let _ = tokio::time::timeout(Duration::from_secs(4), ep.online()).await;
        }

        let can_pkarr_fallback = !direct_only
            && inner.use_n0_preset
            && !currently_offline
            && !dial_addr.addrs.is_empty();
        let first_timeout = if direct_only {
            8
        } else if can_pkarr_fallback {
            6
        } else {
            15
        };
        let dial_id = dial_addr.id;
        let mut conn_res = tokio::time::timeout(
            Duration::from_secs(first_timeout),
            ep.connect(dial_addr, POST_ALPN),
        )
        .await;

        // If the cached relay/LAN hint didn't answer on startup, transparently retry once
        // via bare EndpointId (Pkarr/DNS lookup) before ever flashing "Offline".
        if can_pkarr_fallback && !matches!(conn_res, Ok(Ok(_))) {
            conn_res = tokio::time::timeout(
                Duration::from_secs(10),
                ep.connect(EndpointAddr::new(dial_id), POST_ALPN),
            )
            .await;
        }

        match conn_res {
            Ok(Ok(conn)) => {
                backoff_secs = 1;
                *inner.active_conn.lock().await = Some(conn.clone());
                let (direct, rtt_ms) = inspect_path(&conn);
                remember_active_path(&inner.store, &conn, custom_opt);
                let _ = inner
                    .events
                    .send(DesktopEvent::ConnectionChanged(
                        ConnectionState::Connected {
                            phone_name: phone_name.clone(),
                            direct,
                            rtt_ms,
                        },
                    ))
                    .await;

                // Flush offline outbox and converge offline Loro CRDT drafts in background
                let flush_inner = inner.clone();
                let flush_conn = conn.clone();
                tokio::spawn(async move {
                    flush_outbox(&flush_inner, &flush_conn).await;
                    sync_local_drafts(&flush_inner, &flush_conn).await;
                });

                // Periodically refresh Direct/Relayed path & RTT even while idle (without touching read_frame)
                let watch_inner = inner.clone();
                let watch_conn = conn.clone();
                let watch_name = phone_name.clone();
                let path_watch = tokio::spawn(async move {
                    let mut tick = tokio::time::interval(Duration::from_secs(3));
                    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
                    tick.tick().await;
                    let mut last_path = (direct, rtt_ms);
                    loop {
                        tokio::select! {
                            _ = watch_conn.closed() => break,
                            _ = tick.tick() => {
                                if watch_conn.close_reason().is_some() {
                                    break;
                                }
                                let next_path = inspect_path(&watch_conn);
                                let changed = next_path.0 != last_path.0
                                    || match (next_path.1, last_path.1) {
                                        (Some(a), Some(b)) => a.abs_diff(b) >= 5,
                                        (a, b) => a != b,
                                    };
                                if changed {
                                    last_path = next_path;
                                    if next_path.0 {
                                        let custom_relay = watch_inner
                                            .custom_relay
                                            .read()
                                            .map(|s| s.clone())
                                            .unwrap_or_default();
                                        let custom_opt = (!custom_relay.trim().is_empty())
                                            .then_some(custom_relay.trim());
                                        remember_active_path(&watch_inner.store, &watch_conn, custom_opt);
                                    }
                                    let _ = watch_inner
                                        .events
                                        .send(DesktopEvent::ConnectionChanged(
                                            ConnectionState::Connected {
                                                phone_name: watch_name.clone(),
                                                direct: next_path.0,
                                                rtt_ms: next_path.1,
                                            },
                                        ))
                                        .await;
                                }
                            }
                        }
                    }
                });

                // Run push stream until disconnected, QUIC idle timeout fires, or shutdown
                let push_res = tokio::select! {
                    r = run_push_stream(&inner, &conn, &phone_name) => Some(r),
                    reason = conn.closed() => Some(Err(anyhow!("{}", format_close_reason(&reason)))),
                    _ = inner.shutdown.notified() => None,
                };

                path_watch.abort();
                let _ = path_watch.await;
                *inner.active_conn.lock().await = None;
                let Some(res) = push_res else {
                    return;
                };
                currently_offline = true;
                let reason = match res {
                    Ok(()) => "Disconnected".into(),
                    Err(e) => format!("{e:#}"),
                };
                let _ = inner
                    .events
                    .send(DesktopEvent::ConnectionChanged(ConnectionState::Offline {
                        phone_name,
                        reason,
                    }))
                    .await;
            }
            Ok(Err(e)) => {
                currently_offline = true;
                let _ = inner
                    .events
                    .send(DesktopEvent::ConnectionChanged(ConnectionState::Offline {
                        phone_name,
                        reason: format!("{e:#}"),
                    }))
                    .await;
            }
            Err(_) => {
                currently_offline = true;
                let _ = inner
                    .events
                    .send(DesktopEvent::ConnectionChanged(ConnectionState::Offline {
                        phone_name,
                        reason: "Phone unreachable".into(),
                    }))
                    .await;
            }
        }

        tokio::select! {
            _ = tokio::time::sleep(Duration::from_secs(backoff_secs)) => {}
            _ = inner.wake.notified() => { backoff_secs = 1; }
            _ = inner.shutdown.notified() => return,
        }
        backoff_secs = (backoff_secs * 2).min(6);
    }
}

fn format_close_reason(err: &ConnectionError) -> String {
    match err {
        ConnectionError::TimedOut => "Phone unreachable".into(),
        ConnectionError::LocallyClosed => "Disconnected".into(),
        other => format!("{other}"),
    }
}

async fn run_push_stream(inner: &ClientInner, conn: &Connection, phone_name: &str) -> Result<()> {
    let (mut send, mut recv) = conn.open_bi().await.context("open push stream")?;
    let after_seq: i64 = inner
        .store
        .get_meta(META_LAST_SEQ)?
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);

    write_frame(
        &mut send,
        &ClientRequest::Subscribe { after_seq },
        MAX_RPC_FRAME_BYTES,
    )
    .await?;
    let _ = send.finish();

    while let Some(frame) = read_frame::<_, PushFrame>(&mut recv, MAX_MEDIA_FRAME_BYTES).await? {
        match frame {
            PushFrame::Batch {
                items, latest_seq, ..
            } => {
                for item in items {
                    apply_and_notify(&inner, &item.event).await?;
                }
                inner
                    .store
                    .set_meta(META_LAST_SEQ, &latest_seq.to_string())?;
                let _ = inner.events.send(DesktopEvent::DataChanged).await;
            }
            PushFrame::Live(item) => {
                let is_draft_only = matches!(
                    item.event,
                    skriv_proto::SyncEvent::DraftCrdtUpdate { .. }
                        | skriv_proto::SyncEvent::DraftsSnapshot(_)
                );
                apply_and_notify(&inner, &item.event).await?;
                inner.store.set_meta(META_LAST_SEQ, &item.seq.to_string())?;
                if let skriv_proto::SyncEvent::PhoneStatus(ref st) = item.event {
                    let _ = inner
                        .events
                        .send(DesktopEvent::PhoneStatusUpdated(st.clone()))
                        .await;
                }
                if !is_draft_only {
                    let _ = inner.events.send(DesktopEvent::DataChanged).await;
                }
            }
            PushFrame::Status(status) => {
                let _ = inner.store.save_phone_status(&status);
                let _ = inner
                    .events
                    .send(DesktopEvent::PhoneStatusUpdated(status))
                    .await;
            }
        }
        // Refresh path RTT indicator occasionally & save fresh direct LAN IP
        let (direct, rtt_ms) = inspect_path(conn);
        if direct {
            let custom_relay = inner
                .custom_relay
                .read()
                .map(|s| s.clone())
                .unwrap_or_default();
            let custom_opt = (!custom_relay.trim().is_empty()).then_some(custom_relay.trim());
            remember_active_path(&inner.store, conn, custom_opt);
        }
        let _ = inner
            .events
            .send(DesktopEvent::ConnectionChanged(
                ConnectionState::Connected {
                    phone_name: phone_name.to_string(),
                    direct,
                    rtt_ms,
                },
            ))
            .await;
    }
    Ok(())
}

async fn apply_and_notify(inner: &ClientInner, event: &skriv_proto::SyncEvent) -> Result<()> {
    match event {
        skriv_proto::SyncEvent::DraftCrdtUpdate { thread_id, update } => {
            let (_, text, attachments, changed) =
                inner
                    .store
                    .merge_remote_draft(*thread_id, update, now_ms())?;
            if changed {
                let _ = inner
                    .events
                    .send(DesktopEvent::DraftUpdated {
                        thread_id: *thread_id,
                        text,
                        attachments,
                    })
                    .await;
            }
        }
        skriv_proto::SyncEvent::DraftsSnapshot(drafts) => {
            for d in drafts {
                let (_, text, attachments, changed) =
                    inner
                        .store
                        .merge_remote_draft(d.thread_id, &d.snapshot, now_ms())?;
                if changed {
                    let _ = inner
                        .events
                        .send(DesktopEvent::DraftUpdated {
                            thread_id: d.thread_id,
                            text,
                            attachments,
                        })
                        .await;
                }
            }
        }
        other => {
            inner.store.apply_sync_event(other)?;
        }
    }
    Ok(())
}

async fn sync_local_drafts(inner: &ClientInner, conn: &Connection) {
    // First upload any locally staged draft attachment blobs so phone has them before CRDT merge
    if let Ok(all_drafts) = inner.store.list_all_drafts() {
        for (_, (_, atts)) in all_drafts {
            for att in atts {
                if let Ok(Some((mime, name, data))) =
                    inner.store.read_draft_attachment_bytes(&att.id)
                {
                    let _ = send_rpc(
                        conn,
                        &ClientRequest::UploadDraftAttachment {
                            id: att.id,
                            mime_type: mime,
                            filename: name,
                            data,
                        },
                    )
                    .await;
                }
            }
        }
    }

    let Ok(snaps) = inner.store.list_draft_snapshots() else {
        return;
    };
    for snap in snaps {
        if let Ok(ServerResponse::DraftMerged {
            thread_id,
            snapshot,
            ..
        }) = send_rpc(
            conn,
            &ClientRequest::SyncDraft {
                thread_id: snap.thread_id,
                update: snap.snapshot,
            },
        )
        .await
        {
            if let Ok((_, text, attachments, changed)) =
                inner
                    .store
                    .merge_remote_draft(thread_id, &snapshot, now_ms())
            {
                if changed {
                    let _ = inner
                        .events
                        .send(DesktopEvent::DraftUpdated {
                            thread_id,
                            text,
                            attachments,
                        })
                        .await;
                }
            }
        }
    }
}

async fn flush_outbox(inner: &ClientInner, conn: &Connection) {
    let Ok(items) = inner.store.list_queued_outbox() else {
        return;
    };
    for item in items {
        let is_mms = !item.attachment_paths.is_empty() || item.recipients.len() > 1;
        let req = if !is_mms {
            ClientRequest::SendSms {
                client_msg_id: item.client_msg_id.clone(),
                recipients: item.recipients.clone(),
                body: item.body.clone(),
                subscription_id: item.subscription_id,
            }
        } else {
            let attachments = match load_inline_attachments(&item.attachment_paths) {
                Ok(a) => a,
                Err(e) => {
                    let _ = inner
                        .store
                        .mark_outbox_failed(&item.client_msg_id, &format!("{e:#}"));
                    let _ = inner.events.send(DesktopEvent::DataChanged).await;
                    continue;
                }
            };
            ClientRequest::SendMms {
                client_msg_id: item.client_msg_id.clone(),
                recipients: item.recipients.clone(),
                body: item.body.clone(),
                attachments,
                subscription_id: item.subscription_id,
            }
        };
        match send_rpc(conn, &req).await {
            Ok(ServerResponse::SendAck {
                msg_id,
                thread_id,
                status,
                ..
            }) => {
                let _ = inner.store.promote_outbox_to_message(
                    &item.client_msg_id,
                    &msg_id,
                    thread_id,
                    status,
                    &item.body,
                    &item.attachment_paths,
                    is_mms,
                    item.subscription_id,
                    item.created_at_ms,
                );
                let _ = inner.events.send(DesktopEvent::DataChanged).await;
            }
            Ok(ServerResponse::Error { message }) => {
                let _ = inner
                    .store
                    .mark_outbox_failed(&item.client_msg_id, &message);
                let _ = inner.events.send(DesktopEvent::DataChanged).await;
                let _ = inner.events.send(DesktopEvent::Error(message)).await;
            }
            Err(_) => break,
            _ => {}
        }
    }
}

async fn send_rpc(conn: &Connection, req: &ClientRequest) -> Result<ServerResponse> {
    let (mut send, mut recv) = conn.open_bi().await.context("open rpc stream")?;
    write_frame(&mut send, req, MAX_MEDIA_FRAME_BYTES).await?;
    let _ = send.finish();
    let resp: ServerResponse = tokio::time::timeout(
        Duration::from_secs(30),
        read_frame(&mut recv, MAX_MEDIA_FRAME_BYTES),
    )
    .await
    .context("rpc timed out")??
    .ok_or_else(|| anyhow!("rpc stream closed without response"))?;
    Ok(resp)
}

fn is_private_ipv4(sock: &std::net::SocketAddr) -> bool {
    match sock.ip() {
        std::net::IpAddr::V4(v4) => v4.is_private() || v4.is_link_local() || v4.is_loopback(),
        std::net::IpAddr::V6(v6) => v6.is_loopback(),
    }
}

/// Keeps `paired_phone_addr` lean: at most one active relay + one recent private LAN IP,
/// pruning old cellular/ephemeral IP:port entries that otherwise bloat startup dials.
fn prune_stale_cached_addr(
    store: &SkrivStore,
    mut addr: EndpointAddr,
    custom_relay: Option<&str>,
) -> EndpointAddr {
    let orig_len = addr.addrs.len();
    let ip_count = addr
        .addrs
        .iter()
        .filter(|a| matches!(a, TransportAddr::Ip(_)))
        .count();
    let active_relays = crate::configured_relay_urls(custom_relay);

    let mut needs_prune = ip_count > 2;
    if let Some(ref relays) = active_relays {
        if addr
            .addrs
            .iter()
            .any(|a| matches!(a, TransportAddr::Relay(r) if !relays.contains(r)))
        {
            needs_prune = true;
        }
    }
    if !needs_prune {
        return addr;
    }

    let kept_relay = addr.addrs.iter().find_map(|a| match a {
        TransportAddr::Relay(r) => match &active_relays {
            Some(relays) if !relays.contains(r) => None,
            _ => Some(TransportAddr::Relay(r.clone())),
        },
        _ => None,
    });
    // Prefer a private LAN IPv4 already on DEFAULT_LAN_PORT, else normalize one private IPv4.
    let kept_lan_ip = addr
        .addrs
        .iter()
        .find_map(|a| match a {
            TransportAddr::Ip(s)
                if is_private_ipv4(s) && s.port() == crate::server::DEFAULT_LAN_PORT =>
            {
                Some(TransportAddr::Ip(*s))
            }
            _ => None,
        })
        .or_else(|| {
            addr.addrs.iter().find_map(|a| match a {
                TransportAddr::Ip(s) if is_private_ipv4(s) => Some(TransportAddr::Ip(
                    std::net::SocketAddr::new(s.ip(), crate::server::DEFAULT_LAN_PORT),
                )),
                _ => None,
            })
        });

    addr.addrs.clear();
    if let Some(r) = kept_relay {
        addr.addrs.insert(r);
    }
    if let Some(ip) = kept_lan_ip {
        addr.addrs.insert(ip);
    }
    if addr.addrs.len() != orig_len {
        if let Ok(updated) = serde_json::to_string(&addr) {
            let _ = store.set_meta(META_PAIRED_ADDR, &updated);
        }
    }
    addr
}

fn remember_active_path(store: &SkrivStore, conn: &Connection, custom_relay: Option<&str>) {
    let paths = conn.paths();
    let Some(sel) = paths.iter().find(|p| p.is_selected()) else {
        return;
    };
    let remote = sel.remote_addr().clone();
    let Ok(Some(raw)) = store.get_meta(META_PAIRED_ADDR) else {
        return;
    };
    let Ok(mut addr) = serde_json::from_str::<EndpointAddr>(&raw) else {
        return;
    };
    let before = addr.addrs.clone();

    match &remote {
        TransportAddr::Ip(live_ip) => {
            // Replace stale cached IPs with only this single live IP while preserving valid relay(s).
            addr.addrs.retain(|a| !matches!(a, TransportAddr::Ip(_)));
            addr.addrs.insert(TransportAddr::Ip(*live_ip));
        }
        TransportAddr::Relay(live_relay) => {
            // Keep this single live relay plus at most one private LAN IP.
            let kept_lan = addr.addrs.iter().find_map(|a| match a {
                TransportAddr::Ip(s) if is_private_ipv4(s) => Some(*s),
                _ => None,
            });
            addr.addrs.clear();
            addr.addrs.insert(TransportAddr::Relay(live_relay.clone()));
            if let Some(ip) = kept_lan {
                addr.addrs.insert(TransportAddr::Ip(ip));
            }
        }
        _ => {
            addr.addrs.insert(remote);
        }
    }

    if let Some(active_relays) = crate::configured_relay_urls(custom_relay) {
        addr.addrs.retain(|a| match a {
            TransportAddr::Relay(r) => active_relays.contains(r),
            _ => true,
        });
    }

    if addr.addrs != before {
        if let Ok(updated) = serde_json::to_string(&addr) {
            let _ = store.set_meta(META_PAIRED_ADDR, &updated);
        }
    }
}

fn inspect_path(conn: &Connection) -> (bool, Option<u32>) {
    let paths = conn.paths();
    if let Some(sel) = paths.iter().find(|p| p.is_selected()) {
        let direct = sel.is_ip();
        let rtt_ms = Some(sel.rtt().as_millis() as u32);
        return (direct, rtt_ms);
    }
    (false, None)
}

fn load_inline_attachments(paths: &[String]) -> Result<Vec<InlineAttachment>> {
    let mut out = Vec::with_capacity(paths.len());
    for p in paths {
        let pb = PathBuf::from(p);
        let data = std::fs::read(&pb).with_context(|| format!("read attachment {p}"))?;
        let filename = pb
            .file_name()
            .and_then(|s| s.to_str())
            .map(|s| s.to_string());
        let mime_type = guess_mime(&pb).to_string();
        out.push(InlineAttachment {
            mime_type,
            filename,
            data,
        });
    }
    Ok(out)
}

fn guess_mime(path: &std::path::Path) -> &'static str {
    match path
        .extension()
        .and_then(|s| s.to_str())
        .map(|s| s.to_ascii_lowercase())
        .as_deref()
    {
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("png") => "image/png",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        Some("mp4") => "video/mp4",
        Some("mp3") => "audio/mpeg",
        Some("vcf") => "text/x-vcard",
        _ => "application/octet-stream",
    }
}
