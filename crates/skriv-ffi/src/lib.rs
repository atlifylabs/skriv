//! BoltFFI 0.32.1 boundary exposing Skriv's Iroh 1.7 sync server, SQLite store,
//! and pure-Rust OMA MMS 1.2 PDU codec to Android Kotlin.

use std::sync::{Arc, Mutex};

use boltffi::*;
use skriv_proto::mms_pdu::{
    MmsPart, MmsSendInput, decode_notification_ind, decode_retrieve_conf, encode_acknowledge,
    encode_notify_resp, encode_send_req,
};
use skriv_proto::{
    AttachmentMeta, Contact, InlineAttachment, Message, MessageStatus, PhoneStatus, SyncEvent,
    ThreadFlags, ThreadSummary,
};
use skriv_store::SkrivStore;
use skriv_sync::{PhoneBridge, ServerConfig, SkrivSyncServer};
use tokio::runtime::Runtime;

boltffi::scaffolding!();

// --- FFI Data Types ---

#[data]
#[derive(Clone, Debug)]
pub struct SkrivFfiError {
    pub message: String,
}

fn ffi_err(e: impl std::fmt::Display) -> SkrivFfiError {
    SkrivFfiError {
        message: e.to_string(),
    }
}

/// Foreground, user-initiated phone setup. Only the Android UI selects an operation.
#[export]
pub fn phone_home(
    data_dir: String,
    action: String,
    input: String,
) -> Result<String, SkrivFfiError> {
    if !matches!(
        action.as_str(),
        "start-client" | "confirm-client" | "discard-client"
    ) {
        return Err(ffi_err("Unsupported connection request"));
    }
    let home = atlify_heim::Home::new(std::path::Path::new(&data_dir), atlify_heim::App::Skriv);
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(ffi_err)?
        .block_on(home.phone_action(&action, input))
        .map_err(ffi_err)
}

#[data]
#[derive(Clone, Debug)]
pub struct FfiAttachmentMeta {
    pub part_id: String,
    pub mime_type: String,
    pub filename: Option<String>,
    pub size_bytes: i64,
    pub width: Option<i32>,
    pub height: Option<i32>,
}

#[data]
#[derive(Clone, Debug)]
pub struct FfiInlineAttachment {
    pub mime_type: String,
    pub filename: Option<String>,
    pub data: Vec<u8>,
}

#[data]
#[derive(Clone, Debug)]
pub struct FfiThreadSummary {
    pub id: i64,
    pub recipients: Vec<String>,
    pub display_name: String,
    pub snippet: String,
    pub last_msg_ms: i64,
    pub unread_count: i32,
    pub is_group: bool,
    pub pinned: bool,
    pub muted: bool,
    pub archived: bool,
    pub read_up_to_ms: i64,
    pub updated_at_ms: i64,
}

#[data]
#[derive(Clone, Debug)]
pub struct FfiMessage {
    pub id: String,
    pub thread_id: i64,
    pub client_msg_id: Option<String>,
    pub sender: String,
    pub sender_name: Option<String>,
    pub body: String,
    pub timestamp_ms: i64,
    pub incoming: bool,
    pub is_mms: bool,
    pub status: i32,
    pub error_detail: Option<String>,
    pub attachments: Vec<FfiAttachmentMeta>,
    pub subscription_id: i32,
}

#[data]
#[derive(Clone, Debug)]
pub struct FfiContact {
    pub phone_normalized: String,
    pub phone_display: String,
    pub name: String,
    pub lookup_key: String,
}

#[data]
#[derive(Clone, Debug)]
pub struct FfiThreadFlags {
    pub pinned: bool,
    pub muted: bool,
    pub archived: bool,
    pub updated_at_ms: i64,
}

#[data]
#[derive(Clone, Debug)]
pub struct FfiPhoneStatus {
    pub phone_name: String,
    pub my_number: Option<String>,
    pub battery_pct: Option<i32>,
    pub charging: bool,
    pub network_type: Option<String>,
}

#[data]
#[derive(Clone, Debug)]
pub struct FfiPairedPeer {
    pub endpoint_id: String,
    pub name: String,
    pub paired_at_ms: i64,
    pub last_seen_ms: i64,
}

#[data]
#[derive(Clone, Debug)]
pub struct FfiPairingSession {
    pub ticket: String,
    pub expires_at_ms: i64,
}

#[data]
#[derive(Clone, Debug)]
pub struct FfiSyncStatus {
    pub running: bool,
    pub endpoint_id: String,
    pub connected_peers: i32,
    pub direct_peers: i32,
    pub direct_only: bool,
    pub pairing_active: bool,
}

#[data]
#[derive(Clone, Debug)]
pub struct FfiSendResult {
    pub ok: bool,
    pub msg_id: String,
    pub thread_id: i64,
    pub status: i32,
    pub error: Option<String>,
}

#[data]
#[derive(Clone, Debug)]
pub struct FfiAttachmentData {
    pub found: bool,
    pub mime_type: String,
    pub filename: Option<String>,
    pub data: Vec<u8>,
}

#[data]
#[derive(Clone, Debug)]
pub struct FfiDraftAttachment {
    pub id: String,
    pub mime_type: String,
    pub filename: String,
    pub size_bytes: i64,
}

#[data]
#[derive(Clone, Debug)]
pub struct FfiDraftState {
    pub text: String,
    pub attachments: Vec<FfiDraftAttachment>,
}

#[data]
#[derive(Clone, Debug)]
pub struct FfiMmsNotification {
    pub transaction_id: String,
    pub content_location: String,
    pub from: Option<String>,
    pub subject: Option<String>,
    pub message_size: i64,
    pub expiry_secs: i64,
}

#[data]
#[derive(Clone, Debug)]
pub struct FfiMmsPart {
    pub content_type: String,
    pub content_id: Option<String>,
    pub filename: Option<String>,
    pub data: Vec<u8>,
}

#[data]
#[derive(Clone, Debug)]
pub struct FfiMmsRetrieve {
    pub transaction_id: Option<String>,
    pub message_id: Option<String>,
    pub from: Option<String>,
    pub to: Vec<String>,
    pub cc: Vec<String>,
    pub subject: Option<String>,
    pub date_secs: Option<i64>,
    pub parts: Vec<FfiMmsPart>,
}

// --- Callback trait implemented by Kotlin ---

#[export]
pub trait FfiPhoneCallback: Send + Sync {
    fn on_send_sms(
        &self,
        client_msg_id: String,
        recipients: Vec<String>,
        body: String,
        subscription_id: i32,
    ) -> FfiSendResult;

    fn on_send_mms(
        &self,
        client_msg_id: String,
        recipients: Vec<String>,
        body: String,
        attachments: Vec<FfiInlineAttachment>,
        subscription_id: i32,
    ) -> FfiSendResult;

    fn on_get_attachment(&self, part_id: String) -> FfiAttachmentData;
    fn on_mark_read(&self, thread_id: i64, read_up_to_ms: i64) -> bool;
    fn on_update_thread_flags(&self, thread_id: i64, flags: FfiThreadFlags) -> bool;
    fn on_delete_message(&self, msg_id: String) -> bool;
    fn on_delete_thread(&self, thread_id: i64) -> bool;
    fn on_request_resync(&self);
    fn on_peers_changed(&self);
    fn on_connection_changed(&self, connected_count: i32);
    fn on_draft_changed(&self, thread_id: i64, text: String, attachments: Vec<FfiDraftAttachment>);
}

struct BridgeAdapter(Arc<dyn FfiPhoneCallback>);

impl PhoneBridge for BridgeAdapter {
    fn send_sms(
        &self,
        client_msg_id: String,
        recipients: Vec<String>,
        body: String,
        subscription_id: i32,
    ) -> anyhow::Result<(String, i64, MessageStatus)> {
        let r = self
            .0
            .on_send_sms(client_msg_id, recipients, body, subscription_id);
        if r.ok {
            Ok((r.msg_id, r.thread_id, MessageStatus::from_i32(r.status)))
        } else {
            Err(anyhow::anyhow!(
                "{}",
                r.error.unwrap_or_else(|| "SMS send failed".into())
            ))
        }
    }

    fn send_mms(
        &self,
        client_msg_id: String,
        recipients: Vec<String>,
        body: String,
        attachments: Vec<InlineAttachment>,
        subscription_id: i32,
    ) -> anyhow::Result<(String, i64, MessageStatus)> {
        let ffi_att = attachments
            .into_iter()
            .map(|a| FfiInlineAttachment {
                mime_type: a.mime_type,
                filename: a.filename,
                data: a.data,
            })
            .collect();
        let r = self
            .0
            .on_send_mms(client_msg_id, recipients, body, ffi_att, subscription_id);
        if r.ok {
            Ok((r.msg_id, r.thread_id, MessageStatus::from_i32(r.status)))
        } else {
            Err(anyhow::anyhow!(
                "{}",
                r.error.unwrap_or_else(|| "MMS send failed".into())
            ))
        }
    }

    fn get_attachment(
        &self,
        part_id: &str,
    ) -> anyhow::Result<Option<(String, Option<String>, Vec<u8>)>> {
        let r = self.0.on_get_attachment(part_id.to_string());
        if r.found {
            Ok(Some((r.mime_type, r.filename, r.data)))
        } else {
            Ok(None)
        }
    }

    fn mark_read(&self, thread_id: i64, read_up_to_ms: i64) -> anyhow::Result<()> {
        if self.0.on_mark_read(thread_id, read_up_to_ms) {
            Ok(())
        } else {
            Err(anyhow::anyhow!("failed to mark thread read"))
        }
    }

    fn update_thread_flags(&self, thread_id: i64, flags: ThreadFlags) -> anyhow::Result<()> {
        if self.0.on_update_thread_flags(
            thread_id,
            FfiThreadFlags {
                pinned: flags.pinned,
                muted: flags.muted,
                archived: flags.archived,
                updated_at_ms: flags.updated_at_ms,
            },
        ) {
            Ok(())
        } else {
            Err(anyhow::anyhow!("failed to update thread flags"))
        }
    }

    fn delete_message(&self, msg_id: &str) -> anyhow::Result<()> {
        if self.0.on_delete_message(msg_id.to_string()) {
            Ok(())
        } else {
            Err(anyhow::anyhow!("failed to delete message"))
        }
    }

    fn delete_thread(&self, thread_id: i64) -> anyhow::Result<()> {
        if self.0.on_delete_thread(thread_id) {
            Ok(())
        } else {
            Err(anyhow::anyhow!("failed to delete thread"))
        }
    }

    fn request_resync(&self) -> anyhow::Result<()> {
        self.0.on_request_resync();
        Ok(())
    }

    fn on_peers_changed(&self) {
        self.0.on_peers_changed();
    }

    fn on_connection_changed(&self, connected_count: usize) {
        self.0.on_connection_changed(connected_count as i32);
    }

    fn on_draft_changed(
        &self,
        thread_id: i64,
        text: String,
        attachments: Vec<skriv_proto::DraftAttachmentMeta>,
    ) {
        let ffi_atts = attachments
            .into_iter()
            .map(|a| FfiDraftAttachment {
                id: a.id,
                mime_type: a.mime_type,
                filename: a.filename,
                size_bytes: a.size_bytes as i64,
            })
            .collect();
        self.0.on_draft_changed(thread_id, text, ffi_atts);
    }
}

// --- Conversions ---

impl From<FfiThreadSummary> for ThreadSummary {
    fn from(t: FfiThreadSummary) -> Self {
        Self {
            id: t.id,
            recipients: t.recipients,
            display_name: t.display_name,
            snippet: t.snippet,
            last_msg_ms: t.last_msg_ms,
            unread_count: t.unread_count.max(0) as u32,
            is_group: t.is_group,
            pinned: t.pinned,
            muted: t.muted,
            archived: t.archived,
            read_up_to_ms: t.read_up_to_ms,
            updated_at_ms: t.updated_at_ms,
        }
    }
}

impl From<FfiMessage> for Message {
    fn from(m: FfiMessage) -> Self {
        Self {
            id: m.id,
            thread_id: m.thread_id,
            client_msg_id: m.client_msg_id,
            sender: m.sender,
            sender_name: m.sender_name,
            body: m.body,
            timestamp_ms: m.timestamp_ms,
            incoming: m.incoming,
            is_mms: m.is_mms,
            status: MessageStatus::from_i32(m.status),
            error_detail: m.error_detail,
            attachments: m
                .attachments
                .into_iter()
                .map(|a| AttachmentMeta {
                    part_id: a.part_id,
                    mime_type: a.mime_type,
                    filename: a.filename,
                    size_bytes: a.size_bytes.max(0) as u64,
                    width: a.width.and_then(|v| u32::try_from(v).ok()),
                    height: a.height.and_then(|v| u32::try_from(v).ok()),
                })
                .collect(),
            subscription_id: m.subscription_id,
        }
    }
}

impl From<FfiContact> for Contact {
    fn from(c: FfiContact) -> Self {
        Self {
            phone_normalized: c.phone_normalized,
            phone_display: c.phone_display,
            name: c.name,
            lookup_key: c.lookup_key,
        }
    }
}

// --- Exported Stateful Sync Node ---

#[export]
pub struct SkrivNode {
    home: atlify_heim::Home,
    rt: Runtime,
    store: SkrivStore,
    bridge: Arc<dyn PhoneBridge>,
    phone_name: String,
    my_number: Option<String>,
    server: Mutex<Option<SkrivSyncServer>>,
}

#[export]
impl SkrivNode {
    pub fn import_heim(&self, bytes: Vec<u8>) -> Result<String, SkrivFfiError> {
        self.home.import(&bytes).map_err(ffi_err)
    }
    pub fn heim_device(&self) -> Result<String, SkrivFfiError> {
        if !self.home.configured() {
            return Ok(String::new());
        }
        self.home.device().map_err(ffi_err)
    }
    pub fn heim_enabled(&self) -> bool {
        self.home.enabled()
    }
    pub fn enable_heim(&self, on: bool) -> Result<(), SkrivFfiError> {
        self.home.set_enabled(on).map_err(ffi_err)
    }
    pub fn sync_heim(&self) -> Result<String, SkrivFfiError> {
        let server = self
            .server
            .lock()
            .unwrap()
            .clone()
            .ok_or_else(|| ffi_err("Start desktop sync first"))?;
        let report = self.rt.block_on(server.sync_heim()).map_err(ffi_err)?;
        serde_json::to_string(&report).map_err(ffi_err)
    }

    pub fn open(
        data_dir: String,
        phone_name: String,
        my_number: Option<String>,
        callback: Arc<dyn FfiPhoneCallback>,
    ) -> Result<Self, SkrivFfiError> {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .map_err(ffi_err)?;
        let store = SkrivStore::open(&data_dir).map_err(ffi_err)?;
        Ok(Self {
            home: atlify_heim::Home::new(store.data_dir(), atlify_heim::App::Skriv),
            rt,
            store,
            bridge: Arc::new(BridgeAdapter(callback)),
            phone_name,
            my_number,
            server: Mutex::new(None),
        })
    }

    pub fn start_sync(&self) -> Result<FfiSyncStatus, SkrivFfiError> {
        self.start_sync_with_mode(false)
    }

    pub fn start_sync_with_mode(&self, direct_only: bool) -> Result<FfiSyncStatus, SkrivFfiError> {
        let mut guard = self.server.lock().unwrap();
        if let Some(ref existing) = *guard {
            let st = existing.status();
            if st.direct_only == direct_only {
                return Ok(FfiSyncStatus {
                    running: st.running,
                    endpoint_id: st.endpoint_id,
                    connected_peers: st.connected_peers as i32,
                    direct_peers: st.direct_peers as i32,
                    direct_only: st.direct_only,
                    pairing_active: st.pairing_active,
                });
            }
        }
        let prev = guard.take();
        drop(guard);
        if let Some(old) = prev {
            self.rt.block_on(old.shutdown());
        }
        let srv = self
            .rt
            .block_on(SkrivSyncServer::start(
                self.store.clone(),
                self.bridge.clone(),
                ServerConfig {
                    phone_name: self.phone_name.clone(),
                    my_number: self.my_number.clone(),
                    use_n0_preset: true,
                    direct_only,
                },
            ))
            .map_err(ffi_err)?;
        let st = srv.status();
        *self.server.lock().unwrap() = Some(srv);
        Ok(FfiSyncStatus {
            running: st.running,
            endpoint_id: st.endpoint_id,
            connected_peers: st.connected_peers as i32,
            direct_peers: st.direct_peers as i32,
            direct_only: st.direct_only,
            pairing_active: st.pairing_active,
        })
    }

    pub fn set_direct_only(&self, direct_only: bool) -> Result<FfiSyncStatus, SkrivFfiError> {
        self.start_sync_with_mode(direct_only)
    }

    pub fn stop_sync(&self) {
        let srv = self.server.lock().unwrap().take();
        if let Some(s) = srv {
            self.rt.block_on(s.shutdown());
        }
    }

    pub fn get_sync_status(&self) -> FfiSyncStatus {
        let srv = self.server.lock().unwrap().clone();
        if let Some(srv) = srv {
            let st = srv.status();
            FfiSyncStatus {
                running: st.running,
                endpoint_id: st.endpoint_id,
                connected_peers: st.connected_peers as i32,
                direct_peers: st.direct_peers as i32,
                direct_only: st.direct_only,
                pairing_active: st.pairing_active,
            }
        } else {
            FfiSyncStatus {
                running: false,
                endpoint_id: String::new(),
                connected_peers: 0,
                direct_peers: 0,
                direct_only: false,
                pairing_active: false,
            }
        }
    }

    pub fn begin_pairing(&self, ttl_secs: i64) -> Result<FfiPairingSession, SkrivFfiError> {
        let srv = self
            .server
            .lock()
            .unwrap()
            .clone()
            .ok_or_else(|| ffi_err("Desktop Sync is not running"))?;
        let session = srv
            .begin_pairing(ttl_secs.clamp(30, 600) as u64)
            .map_err(ffi_err)?;
        Ok(FfiPairingSession {
            ticket: session.ticket,
            expires_at_ms: session.expires_at_ms,
        })
    }

    pub fn cancel_pairing(&self) {
        let srv = self.server.lock().unwrap().clone();
        if let Some(srv) = srv {
            srv.cancel_pairing();
        }
    }

    pub fn pair_with_desktop(&self, ticket: String) -> Result<String, SkrivFfiError> {
        // Clone and drop the mutex BEFORE blocking or invoking Kotlin callbacks!
        let srv = self
            .server
            .lock()
            .unwrap()
            .clone()
            .ok_or_else(|| ffi_err("Desktop Sync is not running"))?;
        self.rt
            .block_on(srv.pair_with_desktop(&ticket))
            .map_err(ffi_err)
    }

    pub fn list_paired_peers(&self) -> Result<Vec<FfiPairedPeer>, SkrivFfiError> {
        let peers = self.store.list_paired_peers().map_err(ffi_err)?;
        Ok(peers
            .into_iter()
            .map(|p| FfiPairedPeer {
                endpoint_id: p.endpoint_id,
                name: p.name,
                paired_at_ms: p.paired_at_ms,
                last_seen_ms: p.last_seen_ms,
            })
            .collect())
    }

    pub fn revoke_peer(&self, endpoint_id: String) -> Result<bool, SkrivFfiError> {
        let srv = self.server.lock().unwrap().clone();
        if let Some(srv) = srv {
            srv.revoke_peer(&endpoint_id).map_err(ffi_err)
        } else {
            self.store.revoke_peer(&endpoint_id).map_err(ffi_err)
        }
    }

    pub fn publish_snapshot(
        &self,
        threads: Vec<FfiThreadSummary>,
        messages: Vec<FfiMessage>,
        contacts: Vec<FfiContact>,
    ) -> Result<(), SkrivFfiError> {
        let event = SyncEvent::FullSnapshot {
            threads: threads.into_iter().map(Into::into).collect(),
            messages: messages.into_iter().map(Into::into).collect(),
            contacts: contacts.into_iter().map(Into::into).collect(),
        };
        let srv = self.server.lock().unwrap().clone();
        if let Some(srv) = srv {
            srv.publish_event(event).map_err(ffi_err)?;
        } else {
            self.store.apply_sync_event(&event).map_err(ffi_err)?;
        }
        Ok(())
    }

    pub fn publish_thread(&self, thread: FfiThreadSummary) -> Result<(), SkrivFfiError> {
        let ev = SyncEvent::ThreadUpserted(thread.into());
        let srv = self.server.lock().unwrap().clone();
        if let Some(srv) = srv {
            srv.publish_event(ev).map_err(ffi_err)?;
        } else {
            self.store.apply_sync_event(&ev).map_err(ffi_err)?;
        }
        Ok(())
    }

    pub fn publish_message(&self, message: FfiMessage) -> Result<(), SkrivFfiError> {
        let ev = SyncEvent::MessageUpserted(message.into());
        let srv = self.server.lock().unwrap().clone();
        if let Some(srv) = srv {
            srv.publish_event(ev).map_err(ffi_err)?;
        } else {
            self.store.apply_sync_event(&ev).map_err(ffi_err)?;
        }
        Ok(())
    }

    pub fn publish_message_status(
        &self,
        msg_id: String,
        client_msg_id: Option<String>,
        status: i32,
        error_detail: Option<String>,
    ) -> Result<(), SkrivFfiError> {
        let ev = SyncEvent::MessageStatusChanged {
            msg_id,
            client_msg_id,
            status: MessageStatus::from_i32(status),
            error_detail,
        };
        let srv = self.server.lock().unwrap().clone();
        if let Some(srv) = srv {
            srv.publish_event(ev).map_err(ffi_err)?;
        } else {
            self.store.apply_sync_event(&ev).map_err(ffi_err)?;
        }
        Ok(())
    }

    pub fn publish_thread_flags(
        &self,
        thread_id: i64,
        flags: FfiThreadFlags,
    ) -> Result<(), SkrivFfiError> {
        let ev = SyncEvent::ThreadFlagsUpdated {
            thread_id,
            flags: ThreadFlags {
                pinned: flags.pinned,
                muted: flags.muted,
                archived: flags.archived,
                updated_at_ms: flags.updated_at_ms,
            },
        };
        let srv = self.server.lock().unwrap().clone();
        if let Some(srv) = srv {
            srv.publish_event(ev).map_err(ffi_err)?;
        } else {
            self.store.apply_sync_event(&ev).map_err(ffi_err)?;
        }
        Ok(())
    }

    pub fn publish_thread_read(
        &self,
        thread_id: i64,
        read_up_to_ms: i64,
    ) -> Result<(), SkrivFfiError> {
        let ev = SyncEvent::ThreadReadUpdated {
            thread_id,
            read_up_to_ms,
        };
        let srv = self.server.lock().unwrap().clone();
        if let Some(srv) = srv {
            srv.publish_event(ev).map_err(ffi_err)?;
        } else {
            self.store.apply_sync_event(&ev).map_err(ffi_err)?;
        }
        Ok(())
    }

    pub fn publish_message_deleted(
        &self,
        msg_id: String,
        thread_id: i64,
    ) -> Result<(), SkrivFfiError> {
        let ev = SyncEvent::MessageDeleted { msg_id, thread_id };
        let srv = self.server.lock().unwrap().clone();
        if let Some(srv) = srv {
            srv.publish_event(ev).map_err(ffi_err)?;
        } else {
            self.store.apply_sync_event(&ev).map_err(ffi_err)?;
        }
        Ok(())
    }

    pub fn publish_thread_deleted(&self, thread_id: i64) -> Result<(), SkrivFfiError> {
        let ev = SyncEvent::ThreadDeleted { thread_id };
        let srv = self.server.lock().unwrap().clone();
        if let Some(srv) = srv {
            srv.publish_event(ev).map_err(ffi_err)?;
        } else {
            self.store.apply_sync_event(&ev).map_err(ffi_err)?;
        }
        Ok(())
    }

    pub fn update_phone_status(&self, status: FfiPhoneStatus) -> Result<(), SkrivFfiError> {
        let ps = PhoneStatus {
            phone_name: status.phone_name,
            my_number: status.my_number,
            battery_pct: status.battery_pct.map(|b| b.clamp(0, 100) as u8),
            charging: status.charging,
            network_type: status.network_type,
        };
        let srv = self.server.lock().unwrap().clone();
        if let Some(srv) = srv {
            srv.update_phone_status(ps).map_err(ffi_err)?;
        } else {
            self.store.save_phone_status(&ps).map_err(ffi_err)?;
        }
        Ok(())
    }

    pub fn get_thread_flags(
        &self,
        thread_id: i64,
    ) -> Result<Option<FfiThreadFlags>, SkrivFfiError> {
        let threads = self.store.list_threads().map_err(ffi_err)?;
        Ok(threads
            .into_iter()
            .find(|t| t.id == thread_id)
            .map(|t| FfiThreadFlags {
                pinned: t.pinned,
                muted: t.muted,
                archived: t.archived,
                updated_at_ms: t.updated_at_ms,
            }))
    }

    /// Apply a local phone draft edit into the thread's Loro CRDT and stream the update to paired desktops.
    pub fn update_draft(&self, thread_id: i64, text: String) -> Result<String, SkrivFfiError> {
        let srv = self.server.lock().unwrap().clone();
        if let Some(srv) = srv {
            srv.update_local_draft(thread_id, &text).map_err(ffi_err)
        } else {
            let now = skriv_sync::now_ms();
            let _ = self
                .store
                .apply_local_draft(thread_id, &text, now)
                .map_err(ffi_err)?;
            self.store.get_draft_text(thread_id).map_err(ffi_err)
        }
    }

    /// Clear a thread's draft via a Loro CRDT delete op so paired desktops clear too.
    pub fn clear_draft(&self, thread_id: i64) -> Result<(), SkrivFfiError> {
        let srv = self.server.lock().unwrap().clone();
        if let Some(srv) = srv {
            srv.clear_local_draft(thread_id).map_err(ffi_err)
        } else {
            let _ = self
                .store
                .clear_local_draft(thread_id, skriv_sync::now_ms())
                .map_err(ffi_err)?;
            Ok(())
        }
    }

    pub fn get_draft(&self, thread_id: i64) -> Result<String, SkrivFfiError> {
        self.store.get_draft_text(thread_id).map_err(ffi_err)
    }

    pub fn get_draft_state(&self, thread_id: i64) -> Result<FfiDraftState, SkrivFfiError> {
        let (text, atts) = self.store.get_draft_state(thread_id).map_err(ffi_err)?;
        Ok(FfiDraftState {
            text,
            attachments: atts
                .into_iter()
                .map(|a| FfiDraftAttachment {
                    id: a.id,
                    mime_type: a.mime_type,
                    filename: a.filename,
                    size_bytes: a.size_bytes as i64,
                })
                .collect(),
        })
    }

    pub fn add_draft_attachment(
        &self,
        thread_id: i64,
        mime_type: String,
        filename: String,
        data: Vec<u8>,
    ) -> Result<FfiDraftAttachment, SkrivFfiError> {
        let srv = self.server.lock().unwrap().clone();
        let meta = if let Some(srv) = srv {
            srv.add_local_draft_attachment(thread_id, mime_type, filename, data)
                .map_err(ffi_err)?
        } else {
            let id = format!("datt-{}", uuid::Uuid::new_v4());
            let size_bytes = data.len() as u64;
            self.store
                .save_draft_attachment_bytes(&id, &mime_type, &filename, &data)
                .map_err(ffi_err)?;
            let meta = skriv_proto::DraftAttachmentMeta {
                id,
                mime_type,
                filename,
                size_bytes,
            };
            let _ = self
                .store
                .add_local_draft_attachment(thread_id, &meta, skriv_sync::now_ms())
                .map_err(ffi_err)?;
            meta
        };
        Ok(FfiDraftAttachment {
            id: meta.id,
            mime_type: meta.mime_type,
            filename: meta.filename,
            size_bytes: meta.size_bytes as i64,
        })
    }

    pub fn remove_draft_attachment(
        &self,
        thread_id: i64,
        att_id: String,
    ) -> Result<(), SkrivFfiError> {
        let srv = self.server.lock().unwrap().clone();
        if let Some(srv) = srv {
            srv.remove_local_draft_attachment(thread_id, &att_id)
                .map_err(ffi_err)
        } else {
            let _ = self
                .store
                .remove_local_draft_attachment(thread_id, &att_id, skriv_sync::now_ms())
                .map_err(ffi_err)?;
            Ok(())
        }
    }

    pub fn read_draft_attachment(&self, att_id: String) -> FfiAttachmentData {
        match self.store.read_draft_attachment_bytes(&att_id) {
            Ok(Some((mime_type, filename, data))) => FfiAttachmentData {
                found: true,
                mime_type,
                filename: Some(filename),
                data,
            },
            _ => FfiAttachmentData {
                found: false,
                mime_type: String::new(),
                filename: None,
                data: Vec::new(),
            },
        }
    }
}

// --- Pure Stateless OMA MMS 1.2 PDU FFI Functions ---

#[export]
pub fn decode_mms_notification(pdu: Vec<u8>) -> Result<FfiMmsNotification, SkrivFfiError> {
    let n = decode_notification_ind(&pdu).map_err(ffi_err)?;
    Ok(FfiMmsNotification {
        transaction_id: n.transaction_id,
        content_location: n.content_location,
        from: n.from,
        subject: n.subject,
        message_size: n.message_size as i64,
        expiry_secs: n.expiry_secs as i64,
    })
}

#[export]
pub fn decode_mms_retrieve(pdu: Vec<u8>) -> Result<FfiMmsRetrieve, SkrivFfiError> {
    let m = decode_retrieve_conf(&pdu).map_err(ffi_err)?;
    Ok(FfiMmsRetrieve {
        transaction_id: m.transaction_id,
        message_id: m.message_id,
        from: m.from,
        to: m.to,
        cc: m.cc,
        subject: m.subject,
        date_secs: m.date_secs,
        parts: m
            .parts
            .into_iter()
            .map(|p| FfiMmsPart {
                content_type: p.content_type,
                content_id: p.content_id,
                filename: p.filename,
                data: p.data,
            })
            .collect(),
    })
}

#[export]
pub fn encode_mms_send_req(
    transaction_id: String,
    recipients: Vec<String>,
    subject: Option<String>,
    text: Option<String>,
    attachments: Vec<FfiMmsPart>,
) -> Result<Vec<u8>, SkrivFfiError> {
    let input = MmsSendInput {
        transaction_id,
        recipients,
        subject,
        text,
        attachments: attachments
            .into_iter()
            .map(|p| MmsPart {
                content_type: p.content_type,
                content_id: p.content_id,
                filename: p.filename,
                data: p.data,
            })
            .collect(),
    };
    encode_send_req(&input).map_err(ffi_err)
}

#[export]
pub fn encode_mms_notify_resp(transaction_id: String) -> Vec<u8> {
    encode_notify_resp(&transaction_id)
}

#[data]
#[derive(Clone, Debug)]
pub struct FfiReactionInput {
    pub id: String,
    pub sender: String,
    pub incoming: bool,
    pub body: String,
    pub has_attachments: bool,
}

#[data]
#[derive(Clone, Debug)]
pub struct FfiReactionChip {
    pub emoji: String,
    pub count: i32,
    pub reacted_by_me: bool,
    pub senders: Vec<String>,
}

#[data]
#[derive(Clone, Debug)]
pub struct FfiFoldedMessage {
    pub id: String,
    pub reactions: Vec<FfiReactionChip>,
}

#[export]
pub fn encode_mms_ack(transaction_id: String) -> Vec<u8> {
    encode_acknowledge(&transaction_id)
}

#[export]
pub fn format_sms_reaction(
    emoji: String,
    target_body: String,
    is_media: bool,
    remove: bool,
) -> String {
    skriv_proto::reactions::format_outgoing_reaction(&emoji, &target_body, is_media, remove)
}

#[export]
pub fn fold_sms_reactions(messages: Vec<FfiReactionInput>) -> Vec<FfiFoldedMessage> {
    let proto_msgs: Vec<Message> = messages
        .into_iter()
        .map(|m| Message {
            id: m.id,
            thread_id: 0,
            client_msg_id: None,
            sender: m.sender,
            sender_name: None,
            body: m.body,
            timestamp_ms: 0,
            incoming: m.incoming,
            is_mms: m.has_attachments,
            status: MessageStatus::Received,
            error_detail: None,
            attachments: if m.has_attachments {
                vec![AttachmentMeta {
                    part_id: "1".into(),
                    mime_type: "image/jpeg".into(),
                    filename: None,
                    size_bytes: 1,
                    width: None,
                    height: None,
                }]
            } else {
                vec![]
            },
            subscription_id: -1,
        })
        .collect();
    skriv_proto::reactions::fold_reactions(&proto_msgs)
        .into_iter()
        .map(|f| FfiFoldedMessage {
            id: f.message.id,
            reactions: f
                .reactions
                .into_iter()
                .map(|r| FfiReactionChip {
                    emoji: r.emoji,
                    count: r.count as i32,
                    reacted_by_me: r.reacted_by_me,
                    senders: r.senders,
                })
                .collect(),
        })
        .collect()
}
