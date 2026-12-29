//! Shared domain types, Iroh wire protocol framing, pairing tickets, and OMA MMS 1.2 PDU codec.

pub mod mms_pdu;
pub mod reactions;
pub mod wire;

use serde::{Deserialize, Serialize};

/// ALPN for authenticated live sync & RPC streams between paired peers.
pub const POST_ALPN: &[u8] = b"/kongeskog/skriv/1";

/// ALPN for one-time pairing handshakes while a phone pairing window is open.
pub const PAIR_ALPN: &[u8] = b"/kongeskog/skriv/pair/1";

/// ALPN for reverse QR pairing (desktop displays QR -> phone scans & dials desktop).
pub const REVERSE_PAIR_ALPN: &[u8] = b"/kongeskog/skriv/rpair/1";

/// Maximum control/RPC/event frame size (4 MiB).
pub const MAX_RPC_FRAME_BYTES: usize = 4 * 1024 * 1024;

/// Maximum media attachment / MMS frame size (16 MiB).
pub const MAX_MEDIA_FRAME_BYTES: usize = 16 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MessageStatus {
    Sending,
    Sent,
    Delivered,
    Failed,
    Received,
}

impl MessageStatus {
    pub fn as_i32(self) -> i32 {
        match self {
            Self::Sending => 0,
            Self::Sent => 1,
            Self::Delivered => 2,
            Self::Failed => 3,
            Self::Received => 4,
        }
    }

    pub fn from_i32(v: i32) -> Self {
        match v {
            0 => Self::Sending,
            1 => Self::Sent,
            2 => Self::Delivered,
            3 => Self::Failed,
            _ => Self::Received,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttachmentMeta {
    pub part_id: String,
    pub mime_type: String,
    pub filename: Option<String>,
    pub size_bytes: u64,
    pub width: Option<u32>,
    pub height: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InlineAttachment {
    pub mime_type: String,
    pub filename: Option<String>,
    pub data: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThreadSummary {
    pub id: i64,
    pub recipients: Vec<String>,
    pub display_name: String,
    pub snippet: String,
    pub last_msg_ms: i64,
    pub unread_count: u32,
    pub is_group: bool,
    pub pinned: bool,
    pub muted: bool,
    pub archived: bool,
    pub read_up_to_ms: i64,
    pub updated_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Message {
    /// Canonical Android Telephony key: `"sms:<id>"` or `"mms:<id>"` (or `"pending:<uuid>"`).
    pub id: String,
    pub thread_id: i64,
    pub client_msg_id: Option<String>,
    pub sender: String,
    pub sender_name: Option<String>,
    pub body: String,
    pub timestamp_ms: i64,
    pub incoming: bool,
    pub is_mms: bool,
    pub status: MessageStatus,
    pub error_detail: Option<String>,
    pub attachments: Vec<AttachmentMeta>,
    pub subscription_id: i32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Contact {
    pub phone_normalized: String,
    pub phone_display: String,
    pub name: String,
    pub lookup_key: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThreadFlags {
    pub pinned: bool,
    pub muted: bool,
    pub archived: bool,
    pub updated_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhoneStatus {
    pub phone_name: String,
    pub my_number: Option<String>,
    pub battery_pct: Option<u8>,
    pub charging: bool,
    pub network_type: Option<String>,
}

/// Metadata for a staged draft attachment synced inside a thread's Loro CRDT document.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DraftAttachmentMeta {
    pub id: String,
    pub mime_type: String,
    pub filename: String,
    pub size_bytes: u64,
}

/// Full Loro CRDT snapshot for a single thread's unsent draft.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DraftSnapshot {
    pub thread_id: i64,
    pub snapshot: Vec<u8>,
}

/// Request sent over `PAIR_ALPN` to complete pairing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairRequest {
    pub secret: [u8; 16],
    pub device_name: String,
}

/// Response sent over `PAIR_ALPN`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum PairResponse {
    Accepted {
        phone_name: String,
        my_number: Option<String>,
    },
    Rejected {
        reason: String,
    },
}

/// Request sent by phone -> desktop over `REVERSE_PAIR_ALPN` after scanning desktop's QR code.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReversePairRequest {
    pub secret: [u8; 16],
    pub phone_name: String,
    pub my_number: Option<String>,
    pub phone_addr: iroh::EndpointAddr,
}

/// Response sent by desktop -> phone over `REVERSE_PAIR_ALPN`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReversePairResponse {
    Accepted {
        device_name: String,
    },
    Rejected {
        reason: String,
    },
}

/// First frame on any `POST_ALPN` bidirectional stream determines the stream's role.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ClientRequest {
    /// Opens a long-lived push stream starting after `after_seq`.
    Subscribe { after_seq: i64 },
    /// Send a 1:1 SMS (or carrier group fallback).
    SendSms {
        client_msg_id: String,
        recipients: Vec<String>,
        body: String,
        subscription_id: i32,
    },
    /// Send a 1:1 or Group MMS with optional media attachments.
    SendMms {
        client_msg_id: String,
        recipients: Vec<String>,
        body: String,
        attachments: Vec<InlineAttachment>,
        subscription_id: i32,
    },
    /// Stream an MMS attachment part from the phone.
    GetAttachment { part_id: String },
    /// Advance thread read watermark monotonically.
    MarkThreadRead { thread_id: i64, read_up_to_ms: i64 },
    /// LWW update for pin / mute / archive flags.
    UpdateThreadFlags {
        thread_id: i64,
        flags: ThreadFlags,
    },
    /// Delete a single message on the phone.
    DeleteMessage { msg_id: String },
    /// Delete an entire conversation on the phone.
    DeleteThread { thread_id: i64 },
    /// Ask the phone to reconcile Telephony DB and emit fresh state.
    RequestFullResync,
    /// Exchange a Loro CRDT draft update (or snapshot) for a thread; phone merges and returns merged snapshot.
    SyncDraft {
        thread_id: i64,
        update: Vec<u8>,
    },
    /// Upload a staged draft attachment's bytes (e.g. pasted image on desktop) to the phone.
    UploadDraftAttachment {
        id: String,
        mime_type: String,
        filename: String,
        data: Vec<u8>,
    },
    /// Download a staged draft attachment's bytes (e.g. photo picked on Kompakt) to desktop.
    GetDraftAttachment { id: String },
}

/// Reply for short-lived RPC streams (`ClientRequest` other than `Subscribe`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ServerResponse {
    Ok,
    SendAck {
        client_msg_id: String,
        msg_id: String,
        thread_id: i64,
        status: MessageStatus,
    },
    Attachment {
        part_id: String,
        mime_type: String,
        filename: Option<String>,
        data: Vec<u8>,
    },
    DraftMerged {
        thread_id: i64,
        snapshot: Vec<u8>,
        text: String,
        attachments: Vec<DraftAttachmentMeta>,
    },
    Error {
        message: String,
    },
}

/// A single change in the phone's monotonic change log.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChangeItem {
    pub seq: i64,
    pub event: SyncEvent,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SyncEvent {
    FullSnapshot {
        threads: Vec<ThreadSummary>,
        messages: Vec<Message>,
        contacts: Vec<Contact>,
    },
    ThreadUpserted(ThreadSummary),
    MessageUpserted(Message),
    MessageStatusChanged {
        msg_id: String,
        client_msg_id: Option<String>,
        status: MessageStatus,
        error_detail: Option<String>,
    },
    MessageDeleted {
        msg_id: String,
        thread_id: i64,
    },
    ThreadDeleted {
        thread_id: i64,
    },
    ThreadFlagsUpdated {
        thread_id: i64,
        flags: ThreadFlags,
    },
    ThreadReadUpdated {
        thread_id: i64,
        read_up_to_ms: i64,
    },
    ContactsSnapshot(Vec<Contact>),
    PhoneStatus(PhoneStatus),
    /// Incremental or snapshot Loro CRDT update for a thread's message draft.
    DraftCrdtUpdate {
        thread_id: i64,
        update: Vec<u8>,
    },
    /// Batch of all Loro CRDT draft snapshots (sent on initial subscribe/resync).
    DraftsSnapshot(Vec<DraftSnapshot>),
}

/// Streamed from phone → desktop on the `Subscribe` stream.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum PushFrame {
    /// Catch-up delta batch (or full snapshot when `after_seq == 0` or compacted).
    Batch {
        items: Vec<ChangeItem>,
        latest_seq: i64,
        has_more: bool,
    },
    /// Live incremental event.
    Live(ChangeItem),
    /// Periodic phone status / keepalive heartbeat.
    Status(PhoneStatus),
}
