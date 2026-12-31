//! SQLite + FTS5 storage shared by the Kompakt phone sync server and Windows desktop replica.

mod draft_crdt;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use anyhow::{Context, Result};
use rusqlite::{Connection, OptionalExtension, params};
use skriv_proto::{
    AttachmentMeta, ChangeItem, Contact, DraftAttachmentMeta, DraftSnapshot, Message,
    MessageStatus, PhoneStatus, SyncEvent, ThreadFlags, ThreadSummary,
};

use crate::draft_crdt::DraftCrdtState;

const SCHEMA_V1: &str = r#"
PRAGMA journal_mode = WAL;
PRAGMA foreign_keys = ON;

CREATE TABLE IF NOT EXISTS meta (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS paired_peers (
    endpoint_id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    paired_at_ms INTEGER NOT NULL,
    last_seen_ms INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS threads (
    id INTEGER PRIMARY KEY,
    recipients_json TEXT NOT NULL,
    display_name TEXT NOT NULL,
    snippet TEXT NOT NULL,
    last_msg_ms INTEGER NOT NULL,
    unread_count INTEGER NOT NULL DEFAULT 0,
    is_group INTEGER NOT NULL DEFAULT 0,
    pinned INTEGER NOT NULL DEFAULT 0,
    muted INTEGER NOT NULL DEFAULT 0,
    archived INTEGER NOT NULL DEFAULT 0,
    read_up_to_ms INTEGER NOT NULL DEFAULT 0,
    updated_at_ms INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS messages (
    id TEXT PRIMARY KEY,
    thread_id INTEGER NOT NULL,
    client_msg_id TEXT,
    sender TEXT NOT NULL,
    sender_name TEXT,
    body TEXT NOT NULL,
    timestamp_ms INTEGER NOT NULL,
    incoming INTEGER NOT NULL,
    is_mms INTEGER NOT NULL DEFAULT 0,
    status INTEGER NOT NULL,
    error_detail TEXT,
    attachments_json TEXT NOT NULL DEFAULT '[]',
    subscription_id INTEGER NOT NULL DEFAULT -1
);

CREATE INDEX IF NOT EXISTS idx_messages_thread_ts ON messages(thread_id, timestamp_ms DESC);
CREATE INDEX IF NOT EXISTS idx_messages_client_id ON messages(client_msg_id);

CREATE VIRTUAL TABLE IF NOT EXISTS messages_fts USING fts5(
    msg_id UNINDEXED,
    thread_id UNINDEXED,
    sender_name,
    body,
    tokenize='unicode61'
);

CREATE TABLE IF NOT EXISTS contacts (
    phone_normalized TEXT PRIMARY KEY,
    phone_display TEXT NOT NULL,
    name TEXT NOT NULL,
    lookup_key TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS client_dedup (
    client_msg_id TEXT PRIMARY KEY,
    local_msg_id TEXT NOT NULL,
    thread_id INTEGER NOT NULL,
    created_at_ms INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS change_log (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    payload BLOB NOT NULL,
    created_at_ms INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS desktop_outbox (
    client_msg_id TEXT PRIMARY KEY,
    recipients_json TEXT NOT NULL,
    body TEXT NOT NULL,
    attachment_paths_json TEXT NOT NULL DEFAULT '[]',
    subscription_id INTEGER NOT NULL DEFAULT -1,
    created_at_ms INTEGER NOT NULL,
    state TEXT NOT NULL DEFAULT 'queued',
    error TEXT
);

CREATE TABLE IF NOT EXISTS attachment_cache (
    part_id TEXT PRIMARY KEY,
    mime_type TEXT NOT NULL,
    filename TEXT,
    local_path TEXT NOT NULL,
    size_bytes INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS draft_crdts (
    thread_id INTEGER PRIMARY KEY,
    snapshot BLOB NOT NULL,
    updated_at_ms INTEGER NOT NULL
);
"#;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PairedPeer {
    pub endpoint_id: String,
    pub name: String,
    pub paired_at_ms: i64,
    pub last_seen_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutboxEntry {
    pub client_msg_id: String,
    pub recipients: Vec<String>,
    pub body: String,
    pub attachment_paths: Vec<String>,
    pub subscription_id: i32,
    pub created_at_ms: i64,
    pub state: String,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchHit {
    pub msg_id: String,
    pub thread_id: i64,
    pub thread_title: String,
    pub body: String,
    pub timestamp_ms: i64,
}

#[derive(Clone)]
pub struct SkrivStore {
    conn: Arc<Mutex<Connection>>,
    drafts: Arc<Mutex<DraftCrdtState>>,
    data_dir: PathBuf,
}

impl SkrivStore {
    pub fn open(data_dir: impl AsRef<Path>) -> Result<Self> {
        let dir = data_dir.as_ref().to_path_buf();
        std::fs::create_dir_all(&dir).context("create data dir")?;
        std::fs::create_dir_all(dir.join("attachments")).context("create attachments dir")?;
        let db_path = dir.join("skriv.db");
        let conn = Connection::open(&db_path).context("open skriv.db")?;
        conn.execute_batch(SCHEMA_V1).context("init schema")?;
        let peer_id = draft_crdt::load_or_create_peer_id(&conn)?;
        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
            drafts: Arc::new(Mutex::new(DraftCrdtState::new(peer_id))),
            data_dir: dir,
        })
    }

    pub fn open_in_memory() -> Result<Self> {
        let conn = Connection::open_in_memory().context("open in-memory db")?;
        conn.execute_batch(SCHEMA_V1).context("init schema")?;
        let peer_id = draft_crdt::load_or_create_peer_id(&conn)?;
        let dir = std::env::temp_dir().join(format!("post-mem-{}", std::process::id()));
        let _ = std::fs::create_dir_all(dir.join("attachments"));
        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
            drafts: Arc::new(Mutex::new(DraftCrdtState::new(peer_id))),
            data_dir: dir,
        })
    }

    // --- Loro CRDT Draft Composition (text + staged attachments) ---

    /// Applies a local text edit as a minimal Loro CRDT splice and returns incremental update bytes + resulting text.
    pub fn apply_local_draft(
        &self,
        thread_id: i64,
        new_text: &str,
        now_ms: i64,
    ) -> Result<Option<(Vec<u8>, String)>> {
        draft_crdt::apply_local_draft_text(&self.conn, &self.drafts, thread_id, new_text, now_ms)
    }

    pub fn add_local_draft_attachment(
        &self,
        thread_id: i64,
        meta: &DraftAttachmentMeta,
        now_ms: i64,
    ) -> Result<(Vec<u8>, Vec<DraftAttachmentMeta>)> {
        draft_crdt::add_local_draft_attachment(&self.conn, &self.drafts, thread_id, meta, now_ms)
    }

    pub fn remove_local_draft_attachment(
        &self,
        thread_id: i64,
        att_id: &str,
        now_ms: i64,
    ) -> Result<Option<(Vec<u8>, Vec<DraftAttachmentMeta>)>> {
        draft_crdt::remove_local_draft_attachment(
            &self.conn,
            &self.drafts,
            thread_id,
            att_id,
            now_ms,
        )
    }

    /// Merges a remote Loro CRDT update or snapshot and returns `(merged_snapshot, merged_text, attachments, changed)`.
    pub fn merge_remote_draft(
        &self,
        thread_id: i64,
        update: &[u8],
        now_ms: i64,
    ) -> Result<(Vec<u8>, String, Vec<DraftAttachmentMeta>, bool)> {
        draft_crdt::merge_remote_draft(&self.conn, &self.drafts, thread_id, update, now_ms)
    }

    /// Clears both text and staged attachments via a single Loro CRDT commit so peers clear cleanly too.
    pub fn clear_local_draft(&self, thread_id: i64, now_ms: i64) -> Result<Option<Vec<u8>>> {
        draft_crdt::clear_local_draft(&self.conn, &self.drafts, thread_id, now_ms)
    }

    pub fn get_draft_text(&self, thread_id: i64) -> Result<String> {
        Ok(self.get_draft_state(thread_id)?.0)
    }

    pub fn get_draft_state(&self, thread_id: i64) -> Result<(String, Vec<DraftAttachmentMeta>)> {
        draft_crdt::get_draft_state(&self.conn, &self.drafts, thread_id)
    }

    pub fn list_all_drafts(&self) -> Result<HashMap<i64, (String, Vec<DraftAttachmentMeta>)>> {
        draft_crdt::list_all_drafts(&self.conn, &self.drafts)
    }

    pub fn export_draft_snapshot(&self, thread_id: i64) -> Result<Vec<u8>> {
        draft_crdt::export_draft_snapshot(&self.conn, &self.drafts, thread_id)
    }

    pub fn list_draft_snapshots(&self) -> Result<Vec<DraftSnapshot>> {
        draft_crdt::list_draft_snapshots(&self.conn)
    }

    pub fn save_draft_attachment_bytes(
        &self,
        id: &str,
        mime_type: &str,
        filename: &str,
        data: &[u8],
    ) -> Result<PathBuf> {
        draft_crdt::save_draft_blob(&self.conn, &self.data_dir, id, mime_type, filename, data)
    }

    pub fn get_draft_attachment_path(&self, id: &str) -> Result<Option<PathBuf>> {
        Ok(draft_crdt::get_draft_blob_meta(&self.conn, id)?.map(|(_, _, p)| p))
    }

    pub fn read_draft_attachment_bytes(
        &self,
        id: &str,
    ) -> Result<Option<(String, String, Vec<u8>)>> {
        let Some((mime, name, path)) = draft_crdt::get_draft_blob_meta(&self.conn, id)? else {
            return Ok(None);
        };
        let bytes = std::fs::read(&path)?;
        Ok(Some((mime, name, bytes)))
    }

    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    // --- Key-value metadata ---

    pub fn get_meta(&self, key: &str) -> Result<Option<String>> {
        let conn = self.conn.lock().unwrap();
        Ok(conn
            .query_row("SELECT value FROM meta WHERE key = ?1", [key], |r| r.get(0))
            .optional()?)
    }

    pub fn set_meta(&self, key: &str, value: &str) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO meta(key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
        Ok(())
    }

    pub fn delete_meta(&self, key: &str) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute("DELETE FROM meta WHERE key = ?1", [key])?;
        Ok(())
    }

    // --- Paired peers ---

    pub fn upsert_paired_peer(&self, peer: &PairedPeer) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO paired_peers(endpoint_id, name, paired_at_ms, last_seen_ms)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(endpoint_id) DO UPDATE SET
                name = excluded.name,
                last_seen_ms = MAX(paired_peers.last_seen_ms, excluded.last_seen_ms)",
            params![
                peer.endpoint_id,
                peer.name,
                peer.paired_at_ms,
                peer.last_seen_ms
            ],
        )?;
        Ok(())
    }

    pub fn touch_peer_seen(&self, endpoint_id: &str, now_ms: i64) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE paired_peers SET last_seen_ms = MAX(last_seen_ms, ?2) WHERE endpoint_id = ?1",
            params![endpoint_id, now_ms],
        )?;
        Ok(())
    }

    pub fn list_paired_peers(&self) -> Result<Vec<PairedPeer>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT endpoint_id, name, paired_at_ms, last_seen_ms FROM paired_peers ORDER BY paired_at_ms DESC",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(PairedPeer {
                endpoint_id: r.get(0)?,
                name: r.get(1)?,
                paired_at_ms: r.get(2)?,
                last_seen_ms: r.get(3)?,
            })
        })?;
        Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
    }

    pub fn revoke_peer(&self, endpoint_id: &str) -> Result<bool> {
        let conn = self.conn.lock().unwrap();
        let n = conn.execute(
            "DELETE FROM paired_peers WHERE endpoint_id = ?1",
            [endpoint_id],
        )?;
        Ok(n > 0)
    }

    // --- Threads (with monotonic read_up_to_ms and LWW flags) ---

    pub fn upsert_thread(&self, t: &ThreadSummary) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        upsert_thread_tx(&conn, t)
    }

    pub fn update_thread_flags(&self, thread_id: i64, flags: &ThreadFlags) -> Result<bool> {
        let conn = self.conn.lock().unwrap();
        let n = conn.execute(
            "UPDATE threads SET
                pinned = CASE WHEN ?5 > updated_at_ms THEN ?2 ELSE pinned END,
                muted = CASE WHEN ?5 > updated_at_ms THEN ?3 ELSE muted END,
                archived = CASE WHEN ?5 > updated_at_ms THEN ?4 ELSE archived END,
                updated_at_ms = MAX(updated_at_ms, ?5)
             WHERE id = ?1",
            params![
                thread_id,
                flags.pinned as i32,
                flags.muted as i32,
                flags.archived as i32,
                flags.updated_at_ms
            ],
        )?;
        Ok(n > 0)
    }

    pub fn set_thread_unread(&self, thread_id: i64, unread: bool, now_ms: i64) -> Result<bool> {
        let conn = self.conn.lock().unwrap();
        let n = if unread {
            conn.execute(
                "UPDATE threads SET
                    unread_count = MAX(unread_count, 1),
                    read_up_to_ms = 0,
                    updated_at_ms = MAX(updated_at_ms, ?2)
                 WHERE id = ?1",
                params![thread_id, now_ms],
            )?
        } else {
            conn.execute(
                "UPDATE threads SET
                    unread_count = 0,
                    read_up_to_ms = MAX(read_up_to_ms, MAX(last_msg_ms, ?2)),
                    updated_at_ms = MAX(updated_at_ms, ?2)
                 WHERE id = ?1",
                params![thread_id, now_ms],
            )?
        };
        Ok(n > 0)
    }

    pub fn advance_thread_read(&self, thread_id: i64, read_up_to_ms: i64) -> Result<bool> {
        let conn = self.conn.lock().unwrap();
        let n = conn.execute(
            "UPDATE threads SET
                read_up_to_ms = MAX(read_up_to_ms, ?2),
                unread_count = CASE WHEN ?2 >= last_msg_ms THEN 0 ELSE unread_count END
             WHERE id = ?1",
            params![thread_id, read_up_to_ms],
        )?;
        Ok(n > 0)
    }

    pub fn list_threads(&self) -> Result<Vec<ThreadSummary>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT id, recipients_json, display_name, snippet, last_msg_ms, unread_count,
                    is_group, pinned, muted, archived, read_up_to_ms, updated_at_ms
             FROM threads
             ORDER BY pinned DESC, last_msg_ms DESC",
        )?;
        let rows = stmt.query_map([], row_to_thread)?;
        Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
    }

    pub fn delete_thread(&self, thread_id: i64) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute("DELETE FROM messages_fts WHERE thread_id = ?1", [thread_id])?;
        conn.execute("DELETE FROM messages WHERE thread_id = ?1", [thread_id])?;
        conn.execute("DELETE FROM threads WHERE id = ?1", [thread_id])?;
        Ok(())
    }

    // --- Messages & FTS5 ---

    pub fn upsert_message(&self, m: &Message) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        upsert_message_tx(&conn, m)
    }

    pub fn update_message_status(
        &self,
        msg_id: &str,
        client_msg_id: Option<&str>,
        status: MessageStatus,
        error_detail: Option<&str>,
    ) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE messages SET status = ?2, error_detail = ?3
             WHERE id = ?1 OR (?4 IS NOT NULL AND client_msg_id = ?4)",
            params![msg_id, status.as_i32(), error_detail, client_msg_id],
        )?;
        Ok(())
    }

    pub fn delete_message(&self, msg_id: &str) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute("DELETE FROM messages_fts WHERE msg_id = ?1", [msg_id])?;
        conn.execute("DELETE FROM messages WHERE id = ?1", [msg_id])?;
        Ok(())
    }

    pub fn list_messages(&self, thread_id: i64, limit: usize) -> Result<Vec<Message>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT id, thread_id, client_msg_id, sender, sender_name, body, timestamp_ms,
                    incoming, is_mms, status, error_detail, attachments_json, subscription_id
             FROM (
                 SELECT id, thread_id, client_msg_id, sender, sender_name, body, timestamp_ms,
                        incoming, is_mms, status, error_detail, attachments_json, subscription_id
                 FROM messages
                 WHERE thread_id = ?1
                 ORDER BY timestamp_ms DESC, id DESC
                 LIMIT ?2
             )
             ORDER BY timestamp_ms ASC, id ASC",
        )?;
        let rows = stmt.query_map(params![thread_id, limit as i64], row_to_message)?;
        Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
    }

    /// Load messages for `thread_id` guaranteeing `target_msg_id` is included, even if it is
    /// older than `default_limit`. Returns `(messages_chronological, has_newer_beyond_window)`.
    pub fn list_messages_around(
        &self,
        thread_id: i64,
        target_msg_id: &str,
        context_before: usize,
        default_limit: usize,
    ) -> Result<(Vec<Message>, bool)> {
        let conn = self.conn.lock().unwrap();
        let target_ts: Option<i64> = conn
            .query_row(
                "SELECT timestamp_ms FROM messages WHERE thread_id = ?1 AND id = ?2",
                params![thread_id, target_msg_id],
                |r| r.get(0),
            )
            .optional()?;

        let Some(target_ts) = target_ts else {
            drop(conn);
            return Ok((self.list_messages(thread_id, default_limit)?, false));
        };

        let newer_or_equal: i64 = conn.query_row(
            "SELECT COUNT(*) FROM messages
             WHERE thread_id = ?1
               AND (timestamp_ms > ?2 OR (timestamp_ms = ?2 AND id >= ?3))",
            params![thread_id, target_ts, target_msg_id],
            |r| r.get(0),
        )?;

        // Fast path: target is already inside the latest `default_limit` window.
        if (newer_or_equal as usize) <= default_limit {
            drop(conn);
            return Ok((self.list_messages(thread_id, default_limit)?, false));
        }

        // Load `context_before` messages strictly before target...
        let mut before_stmt = conn.prepare(
            "SELECT id, thread_id, client_msg_id, sender, sender_name, body, timestamp_ms,
                    incoming, is_mms, status, error_detail, attachments_json, subscription_id
             FROM (
                 SELECT id, thread_id, client_msg_id, sender, sender_name, body, timestamp_ms,
                        incoming, is_mms, status, error_detail, attachments_json, subscription_id
                 FROM messages
                 WHERE thread_id = ?1
                   AND (timestamp_ms < ?2 OR (timestamp_ms = ?2 AND id < ?3))
                 ORDER BY timestamp_ms DESC, id DESC
                 LIMIT ?4
             )
             ORDER BY timestamp_ms ASC, id ASC",
        )?;
        let mut out: Vec<Message> = before_stmt
            .query_map(
                params![thread_id, target_ts, target_msg_id, context_before as i64],
                row_to_message,
            )?
            .collect::<std::result::Result<Vec<_>, _>>()?;

        // ...plus messages from target onward (up to 600 if huge thread, otherwise all to latest).
        let max_after = 600usize;
        let has_newer = (newer_or_equal as usize) > max_after;
        let after_limit = if has_newer { 240usize } else { max_after };
        let mut after_stmt = conn.prepare(
            "SELECT id, thread_id, client_msg_id, sender, sender_name, body, timestamp_ms,
                    incoming, is_mms, status, error_detail, attachments_json, subscription_id
             FROM messages
             WHERE thread_id = ?1
               AND (timestamp_ms > ?2 OR (timestamp_ms = ?2 AND id >= ?3))
             ORDER BY timestamp_ms ASC, id ASC
             LIMIT ?4",
        )?;
        let after: Vec<Message> = after_stmt
            .query_map(
                params![thread_id, target_ts, target_msg_id, after_limit as i64],
                row_to_message,
            )?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        out.extend(after);
        Ok((out, has_newer))
    }

    /// Case-insensitive substring search inside a single conversation, ordered oldest → newest.
    /// Used by in-conversation `Ctrl+F` so exact substrings, numbers, URLs, and emojis all match.
    pub fn search_messages_in_thread(
        &self,
        thread_id: i64,
        query: &str,
        limit: usize,
    ) -> Result<Vec<SearchHit>> {
        let trimmed = query.trim();
        if trimmed.is_empty() {
            return Ok(Vec::new());
        }
        let escaped = trimmed
            .to_lowercase()
            .replace('\\', "\\\\")
            .replace('%', "\\%")
            .replace('_', "\\_");
        let pattern = format!("%{escaped}%");
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT m.id, m.thread_id, COALESCE(t.display_name, ''), m.body, m.timestamp_ms
             FROM messages m
             LEFT JOIN threads t ON t.id = m.thread_id
             WHERE m.thread_id = ?1 AND LOWER(m.body) LIKE ?2 ESCAPE '\\'
             ORDER BY m.timestamp_ms ASC, m.id ASC
             LIMIT ?3",
        )?;
        let rows = stmt.query_map(params![thread_id, pattern, limit as i64], |r| {
            Ok(SearchHit {
                msg_id: r.get(0)?,
                thread_id: r.get(1)?,
                thread_title: r.get(2)?,
                body: r.get(3)?,
                timestamp_ms: r.get(4)?,
            })
        })?;
        Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
    }

    /// Multi-token case-insensitive global message search across all conversations.
    /// Every token must match either the message body or the conversation title,
    /// and at least one token must match the message body itself (so typing `"tyler nice"`
    /// narrows straight to messages containing `"nice"` in Tyler's conversation, while
    /// typing `"nice"` matches every message containing `"nice"` across all chats).
    pub fn search_messages(&self, query: &str, limit: usize) -> Result<Vec<SearchHit>> {
        let tokens: Vec<String> = query
            .split_whitespace()
            .map(|w| {
                w.to_lowercase()
                    .replace('\\', "\\\\")
                    .replace('%', "\\%")
                    .replace('_', "\\_")
            })
            .filter(|w| !w.is_empty())
            .collect();
        if tokens.is_empty() {
            return Ok(Vec::new());
        }

        let mut where_parts: Vec<String> = Vec::with_capacity(tokens.len() + 1);
        let mut body_any_parts: Vec<String> = Vec::with_capacity(tokens.len());
        let mut bind_vals: Vec<rusqlite::types::Value> = Vec::with_capacity(tokens.len() + 1);

        for (i, tok) in tokens.iter().enumerate() {
            let p = i + 1;
            bind_vals.push(rusqlite::types::Value::Text(format!("%{tok}%")));
            if tokens.len() == 1 {
                where_parts.push(format!("LOWER(m.body) LIKE ?{p} ESCAPE '\\'"));
            } else {
                where_parts.push(format!(
                    "(LOWER(m.body) LIKE ?{p} ESCAPE '\\' OR LOWER(COALESCE(t.display_name, '')) LIKE ?{p} ESCAPE '\\')"
                ));
                body_any_parts.push(format!("LOWER(m.body) LIKE ?{p} ESCAPE '\\'"));
            }
        }
        if tokens.len() > 1 {
            where_parts.push(format!("({})", body_any_parts.join(" OR ")));
        }
        let limit_param = tokens.len() + 1;
        bind_vals.push(rusqlite::types::Value::Integer(limit as i64));

        let sql = format!(
            "SELECT m.id, m.thread_id, COALESCE(t.display_name, ''), m.body, m.timestamp_ms
             FROM messages m
             LEFT JOIN threads t ON t.id = m.thread_id
             WHERE {}
             ORDER BY m.timestamp_ms DESC, m.id DESC
             LIMIT ?{limit_param}",
            where_parts.join(" AND ")
        );

        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(rusqlite::params_from_iter(bind_vals), |r| {
            Ok(SearchHit {
                msg_id: r.get(0)?,
                thread_id: r.get(1)?,
                thread_title: r.get(2)?,
                body: r.get(3)?,
                timestamp_ms: r.get(4)?,
            })
        })?;
        Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
    }

    // --- Contacts ---

    pub fn replace_contacts(&self, contacts: &[Contact]) -> Result<()> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        tx.execute("DELETE FROM contacts", [])?;
        {
            let mut stmt = tx.prepare(
                "INSERT OR REPLACE INTO contacts(phone_normalized, phone_display, name, lookup_key)
                 VALUES (?1, ?2, ?3, ?4)",
            )?;
            for c in contacts {
                stmt.execute(params![
                    c.phone_normalized,
                    c.phone_display,
                    c.name,
                    c.lookup_key
                ])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn list_contacts(&self) -> Result<Vec<Contact>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT phone_normalized, phone_display, name, lookup_key FROM contacts ORDER BY name ASC",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(Contact {
                phone_normalized: r.get(0)?,
                phone_display: r.get(1)?,
                name: r.get(2)?,
                lookup_key: r.get(3)?,
            })
        })?;
        Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
    }

    // --- Idempotent send deduplication (phone side) ---

    pub fn find_dedup(&self, client_msg_id: &str) -> Result<Option<(String, i64)>> {
        let conn = self.conn.lock().unwrap();
        Ok(conn
            .query_row(
                "SELECT local_msg_id, thread_id FROM client_dedup WHERE client_msg_id = ?1",
                [client_msg_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?)
    }

    pub fn record_dedup(
        &self,
        client_msg_id: &str,
        local_msg_id: &str,
        thread_id: i64,
        now_ms: i64,
    ) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT OR IGNORE INTO client_dedup(client_msg_id, local_msg_id, thread_id, created_at_ms)
             VALUES (?1, ?2, ?3, ?4)",
            params![client_msg_id, local_msg_id, thread_id, now_ms],
        )?;
        Ok(())
    }

    // --- Monotonic change log (phone side) ---

    pub fn append_change(&self, event: &SyncEvent, now_ms: i64) -> Result<ChangeItem> {
        let payload = postcard::to_stdvec(event).context("encode change_log event")?;
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO change_log(payload, created_at_ms) VALUES (?1, ?2)",
            params![payload, now_ms],
        )?;
        let seq = conn.last_insert_rowid();
        Ok(ChangeItem {
            seq,
            event: event.clone(),
        })
    }

    pub fn latest_seq(&self) -> Result<i64> {
        let conn = self.conn.lock().unwrap();
        let seq: i64 = conn.query_row("SELECT COALESCE(MAX(seq), 0) FROM change_log", [], |r| {
            r.get(0)
        })?;
        Ok(seq)
    }

    pub fn changes_since(&self, after_seq: i64, limit: usize) -> Result<Vec<ChangeItem>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT seq, payload FROM change_log WHERE seq > ?1 ORDER BY seq ASC LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![after_seq, limit as i64], |r| {
            let seq: i64 = r.get(0)?;
            let blob: Vec<u8> = r.get(1)?;
            Ok((seq, blob))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (seq, blob) = row?;
            let event: SyncEvent = postcard::from_bytes(&blob).context("decode change_log")?;
            out.push(ChangeItem { seq, event });
        }
        Ok(out)
    }

    pub fn build_full_snapshot(&self) -> Result<SyncEvent> {
        let threads = self.list_threads()?;
        let contacts = self.list_contacts()?;
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT id, thread_id, client_msg_id, sender, sender_name, body, timestamp_ms,
                    incoming, is_mms, status, error_detail, attachments_json, subscription_id
             FROM messages ORDER BY timestamp_ms ASC",
        )?;
        let messages = stmt
            .query_map([], row_to_message)?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(SyncEvent::FullSnapshot {
            threads,
            messages,
            contacts,
        })
    }

    // --- Apply incoming SyncEvent (desktop side) ---

    pub fn apply_sync_event(&self, event: &SyncEvent) -> Result<()> {
        match event {
            SyncEvent::FullSnapshot {
                threads,
                messages,
                contacts,
            } => {
                let now_ms = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_millis() as i64)
                    .unwrap_or(0);
                let mut conn = self.conn.lock().unwrap();
                let tx = conn.transaction()?;

                let mut snap_thread_ids: std::collections::HashSet<i64> =
                    std::collections::HashSet::with_capacity(threads.len());
                for t in threads {
                    snap_thread_ids.insert(t.id);
                    upsert_thread_tx(&tx, t)?;
                }

                let mut by_thread: HashMap<i64, (std::collections::HashSet<&str>, i64)> =
                    HashMap::new();
                for m in messages {
                    upsert_message_tx(&tx, m)?;
                    let entry = by_thread
                        .entry(m.thread_id)
                        .or_insert_with(|| (std::collections::HashSet::new(), i64::MAX));
                    entry.0.insert(m.id.as_str());
                    entry.1 = entry.1.min(m.timestamp_ms);
                }

                // Prune threads deleted on the phone
                if !snap_thread_ids.is_empty() {
                    let existing_threads: Vec<i64> = {
                        let mut stmt = tx.prepare("SELECT id FROM threads")?;
                        let rows = stmt.query_map([], |r| r.get(0))?;
                        rows.collect::<std::result::Result<Vec<_>, _>>()?
                    };
                    for tid in existing_threads {
                        if !snap_thread_ids.contains(&tid) {
                            tx.execute("DELETE FROM messages_fts WHERE thread_id = ?1", [tid])?;
                            tx.execute("DELETE FROM messages WHERE thread_id = ?1", [tid])?;
                            tx.execute("DELETE FROM threads WHERE id = ?1", [tid])?;
                        }
                    }
                }

                // Prune ghost/deleted messages inside synced threads (e.g. messages deleted on phone
                // or failed outbox entries removed from Telephony), while preserving any brand-new
                // locally promoted optimistic message (< 15s old) against an in-flight older snapshot.
                let fresh_cutoff_ms = now_ms.saturating_sub(15_000);
                for (tid, (keep_ids, min_ts)) in &by_thread {
                    let existing_msgs: Vec<(String, i64, Option<String>)> = {
                        let mut stmt = tx.prepare(
                            "SELECT id, timestamp_ms, client_msg_id FROM messages WHERE thread_id = ?1",
                        )?;
                        let rows = stmt.query_map([tid], |r| {
                            Ok((
                                r.get::<_, String>(0)?,
                                r.get::<_, i64>(1)?,
                                r.get::<_, Option<String>>(2)?,
                            ))
                        })?;
                        rows.collect::<std::result::Result<Vec<_>, _>>()?
                    };
                    let windowed = keep_ids.len() >= 100;
                    for (mid, ts, cid) in existing_msgs {
                        if keep_ids.contains(mid.as_str()) {
                            continue;
                        }
                        if windowed && ts < *min_ts {
                            continue;
                        }
                        if cid.is_some() && ts >= fresh_cutoff_ms {
                            continue;
                        }
                        tx.execute("DELETE FROM messages_fts WHERE msg_id = ?1", [&mid])?;
                        tx.execute("DELETE FROM messages WHERE id = ?1", [&mid])?;
                    }
                }

                if !contacts.is_empty() {
                    tx.execute("DELETE FROM contacts", [])?;
                    let mut stmt = tx.prepare(
                        "INSERT OR REPLACE INTO contacts(phone_normalized, phone_display, name, lookup_key)
                         VALUES (?1, ?2, ?3, ?4)",
                    )?;
                    for c in contacts {
                        stmt.execute(params![
                            c.phone_normalized,
                            c.phone_display,
                            c.name,
                            c.lookup_key
                        ])?;
                    }
                }
                tx.commit()?;
            }
            SyncEvent::ThreadUpserted(t) => self.upsert_thread(t)?,
            SyncEvent::MessageUpserted(m) => {
                self.upsert_message(m)?;
                if let Some(cid) = &m.client_msg_id {
                    self.remove_outbox(cid)?;
                }
            }
            SyncEvent::MessageStatusChanged {
                msg_id,
                client_msg_id,
                status,
                error_detail,
            } => {
                self.update_message_status(
                    msg_id,
                    client_msg_id.as_deref(),
                    *status,
                    error_detail.as_deref(),
                )?;
            }
            SyncEvent::MessageDeleted { msg_id, .. } => self.delete_message(msg_id)?,
            SyncEvent::ThreadDeleted { thread_id } => self.delete_thread(*thread_id)?,
            SyncEvent::ThreadFlagsUpdated { thread_id, flags } => {
                let _ = self.update_thread_flags(*thread_id, flags)?;
            }
            SyncEvent::ThreadReadUpdated {
                thread_id,
                read_up_to_ms,
            } => {
                if *read_up_to_ms <= 0 {
                    let now = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.as_millis() as i64)
                        .unwrap_or(0);
                    let _ = self.set_thread_unread(*thread_id, true, now)?;
                } else {
                    let _ = self.advance_thread_read(*thread_id, *read_up_to_ms)?;
                }
            }
            SyncEvent::ContactsSnapshot(contacts) => self.replace_contacts(contacts)?,
            SyncEvent::PhoneStatus(status) => {
                self.save_phone_status(status)?;
            }
            SyncEvent::DraftCrdtUpdate { thread_id, update } => {
                let _ = self.merge_remote_draft(*thread_id, update, 0)?;
            }
            SyncEvent::DraftsSnapshot(drafts) => {
                for d in drafts {
                    let _ = self.merge_remote_draft(d.thread_id, &d.snapshot, 0)?;
                }
            }
        }
        Ok(())
    }

    pub fn save_phone_status(&self, status: &PhoneStatus) -> Result<()> {
        let json = serde_json::to_string(status)?;
        self.set_meta("phone_status", &json)
    }

    pub fn load_phone_status(&self) -> Result<Option<PhoneStatus>> {
        match self.get_meta("phone_status")? {
            Some(s) => Ok(serde_json::from_str(&s).ok()),
            None => Ok(None),
        }
    }

    // --- Desktop offline outbox ---

    pub fn enqueue_outbox(&self, entry: &OutboxEntry) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        let rcpts = serde_json::to_string(&entry.recipients)?;
        let paths = serde_json::to_string(&entry.attachment_paths)?;
        conn.execute(
            "INSERT OR REPLACE INTO desktop_outbox
             (client_msg_id, recipients_json, body, attachment_paths_json, subscription_id, created_at_ms, state, error)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                entry.client_msg_id,
                rcpts,
                entry.body,
                paths,
                entry.subscription_id,
                entry.created_at_ms,
                entry.state,
                entry.error
            ],
        )?;
        Ok(())
    }

    pub fn list_queued_outbox(&self) -> Result<Vec<OutboxEntry>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT client_msg_id, recipients_json, body, attachment_paths_json,
                    subscription_id, created_at_ms, state, error
             FROM desktop_outbox
             WHERE state = 'queued'
             ORDER BY created_at_ms ASC",
        )?;
        let rows = stmt.query_map([], row_to_outbox)?;
        Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
    }

    pub fn list_all_outbox(&self) -> Result<Vec<OutboxEntry>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT client_msg_id, recipients_json, body, attachment_paths_json,
                    subscription_id, created_at_ms, state, error
             FROM desktop_outbox
             ORDER BY created_at_ms ASC",
        )?;
        let rows = stmt.query_map([], row_to_outbox)?;
        Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
    }

    pub fn requeue_outbox(&self, client_msg_id: &str) -> Result<Option<OutboxEntry>> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE desktop_outbox SET state = 'queued', error = NULL WHERE client_msg_id = ?1",
            [client_msg_id],
        )?;
        let entry = conn
            .query_row(
                "SELECT client_msg_id, recipients_json, body, attachment_paths_json,
                        subscription_id, created_at_ms, state, error
                 FROM desktop_outbox
                 WHERE client_msg_id = ?1",
                [client_msg_id],
                row_to_outbox,
            )
            .optional()?;
        Ok(entry)
    }

    /// Atomically promotes an acknowledged outbox entry into `messages` and pre-populates
    /// `attachment_cache` with the already-local image files so Desktop transitions seamlessly
    /// from optimistic bubble -> acknowledged bubble -> full phone snapshot with zero flicker
    /// and zero redundant image re-downloads.
    #[allow(clippy::too_many_arguments)]
    pub fn promote_outbox_to_message(
        &self,
        client_msg_id: &str,
        msg_id: &str,
        thread_id: i64,
        status: MessageStatus,
        body: &str,
        attachment_paths: &[String],
        is_mms: bool,
        subscription_id: i32,
        created_at_ms: i64,
    ) -> Result<()> {
        // Ensure local files live inside our managed attachment cache directory so they remain
        // valid even if the user moves/deletes the original file from Desktop/Downloads.
        let mut prepared_atts: Vec<(AttachmentMeta, PathBuf)> =
            Vec::with_capacity(attachment_paths.len());
        let att_dir = self.data_dir.join("attachments");
        let _ = std::fs::create_dir_all(&att_dir);

        for (idx, raw_path) in attachment_paths.iter().enumerate() {
            let src = PathBuf::from(raw_path);
            let filename = src
                .file_name()
                .and_then(|s| s.to_str())
                .map(|s| s.to_string());
            let mime_type = mime_for_path(&src).to_string();
            let size_bytes = std::fs::metadata(&src).map(|m| m.len()).unwrap_or(0);
            let local_part_id = format!("local:{client_msg_id}:{idx}");
            // Keep the exact same path when already inside our app data_dir (e.g. draft_blobs / pasted)
            // so GPUI reuses its decoded image texture keyed by PathBuf with zero flicker!
            let cached_path = if src.starts_with(&self.data_dir) && src.exists() {
                src
            } else if src.exists() {
                let safe_id: String = local_part_id
                    .chars()
                    .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
                    .collect();
                let dst = att_dir.join(format!("{safe_id}.{}", ext_for_mime(&mime_type)));
                if std::fs::copy(&src, &dst).is_ok() {
                    dst
                } else {
                    src
                }
            } else {
                src
            };
            prepared_atts.push((
                AttachmentMeta {
                    part_id: local_part_id,
                    mime_type,
                    filename,
                    size_bytes,
                    width: None,
                    height: None,
                },
                cached_path,
            ));
        }

        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;

        // Check whether the phone's FullSnapshot already inserted `msg_id` before SendAck returned.
        let existing_att_json: Option<String> = tx
            .query_row(
                "SELECT attachments_json FROM messages WHERE id = ?1",
                [msg_id],
                |r| r.get(0),
            )
            .optional()?;

        if let Some(att_json) = existing_att_json {
            let existing_atts: Vec<AttachmentMeta> =
                serde_json::from_str(&att_json).unwrap_or_default();
            let real_media: Vec<&AttachmentMeta> = existing_atts
                .iter()
                .filter(|a| !a.part_id.starts_with("local:") && is_media_mime(&a.mime_type))
                .collect();
            for (real_att, (local_meta, local_path)) in real_media.into_iter().zip(&prepared_atts) {
                if local_path.exists() {
                    tx.execute(
                        "INSERT OR IGNORE INTO attachment_cache(part_id, mime_type, filename, local_path, size_bytes)
                         VALUES (?1, ?2, ?3, ?4, ?5)",
                        params![
                            real_att.part_id,
                            real_att.mime_type,
                            real_att.filename.as_deref().or(local_meta.filename.as_deref()),
                            local_path.to_string_lossy().as_ref(),
                            local_meta.size_bytes as i64
                        ],
                    )?;
                }
            }
            tx.execute(
                "UPDATE messages SET client_msg_id = COALESCE(client_msg_id, ?2) WHERE id = ?1",
                params![msg_id, client_msg_id],
            )?;
        } else {
            let mut attachments = Vec::with_capacity(prepared_atts.len());
            for (meta, local_path) in &prepared_atts {
                if local_path.exists() {
                    tx.execute(
                        "INSERT OR REPLACE INTO attachment_cache(part_id, mime_type, filename, local_path, size_bytes)
                         VALUES (?1, ?2, ?3, ?4, ?5)",
                        params![
                            meta.part_id,
                            meta.mime_type,
                            meta.filename,
                            local_path.to_string_lossy().as_ref(),
                            meta.size_bytes as i64
                        ],
                    )?;
                }
                attachments.push(meta.clone());
            }
            let provisional = Message {
                id: msg_id.to_string(),
                thread_id,
                client_msg_id: Some(client_msg_id.to_string()),
                sender: String::new(),
                sender_name: None,
                body: body.to_string(),
                timestamp_ms: created_at_ms,
                incoming: false,
                is_mms: is_mms || !attachments.is_empty(),
                status,
                error_detail: None,
                attachments,
                subscription_id,
            };
            upsert_message_tx(&tx, &provisional)?;

            // Update thread snippet & timestamp optimistically so the sidebar stays in sync.
            let snippet = if !body.trim().is_empty() {
                body.trim().to_string()
            } else if !prepared_atts.is_empty() {
                "Photo".to_string()
            } else {
                String::new()
            };
            if !snippet.is_empty() {
                tx.execute(
                    "UPDATE threads
                     SET snippet = CASE WHEN ?2 >= last_msg_ms THEN ?3 ELSE snippet END,
                         last_msg_ms = MAX(last_msg_ms, ?2)
                     WHERE id = ?1",
                    params![thread_id, created_at_ms, snippet],
                )?;
            }
        }

        tx.execute(
            "DELETE FROM desktop_outbox WHERE client_msg_id = ?1",
            [client_msg_id],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn remove_outbox(&self, client_msg_id: &str) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "DELETE FROM desktop_outbox WHERE client_msg_id = ?1",
            [client_msg_id],
        )?;
        Ok(())
    }

    pub fn mark_outbox_failed(&self, client_msg_id: &str, err: &str) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE desktop_outbox SET state = 'failed', error = ?2 WHERE client_msg_id = ?1",
            params![client_msg_id, err],
        )?;
        Ok(())
    }

    // --- Desktop attachment disk cache ---

    pub fn get_cached_attachment(&self, part_id: &str) -> Result<Option<PathBuf>> {
        let conn = self.conn.lock().unwrap();
        let path: Option<String> = conn
            .query_row(
                "SELECT local_path FROM attachment_cache WHERE part_id = ?1",
                [part_id],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(p) = path {
            let pb = PathBuf::from(&p);
            if pb.exists() {
                return Ok(Some(pb));
            }
        }
        Ok(None)
    }

    pub fn save_cached_attachment(
        &self,
        part_id: &str,
        mime_type: &str,
        filename: Option<&str>,
        data: &[u8],
    ) -> Result<PathBuf> {
        let ext = resolve_attachment_ext(filename, mime_type);
        let safe_id: String = part_id
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .collect();
        let file_name = if let Some(stem) = sanitize_filename_stem(filename) {
            format!("{safe_id}_{stem}.{ext}")
        } else {
            format!("{safe_id}.{ext}")
        };
        let path = self.data_dir.join("attachments").join(file_name);
        std::fs::write(&path, data).context("write cached attachment")?;
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT OR REPLACE INTO attachment_cache(part_id, mime_type, filename, local_path, size_bytes)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                part_id,
                mime_type,
                filename,
                path.to_string_lossy().as_ref(),
                data.len() as i64
            ],
        )?;
        Ok(path)
    }

    /// If a previously cached attachment was saved as `.bin` before we supported its extension
    /// (e.g. `.3gp`, `.m4a`, `.pdf`), rename it in place with the proper extension so the OS can open it.
    pub fn ensure_attachment_extension(
        &self,
        part_id: &str,
        filename: Option<&str>,
        mime_type: &str,
    ) -> Result<Option<PathBuf>> {
        let Some(existing) = self.get_cached_attachment(part_id)? else {
            return Ok(None);
        };
        let cur_ext = existing
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let wanted_ext = resolve_attachment_ext(filename, mime_type);
        if cur_ext == wanted_ext || wanted_ext == "bin" {
            return Ok(Some(existing));
        }
        let safe_id: String = part_id
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .collect();
        let new_name = if let Some(stem) = sanitize_filename_stem(filename) {
            format!("{safe_id}_{stem}.{wanted_ext}")
        } else {
            format!("{safe_id}.{wanted_ext}")
        };
        let new_path = self.data_dir.join("attachments").join(new_name);
        if existing != new_path {
            if std::fs::rename(&existing, &new_path).is_err() {
                std::fs::copy(&existing, &new_path).context("copy cached attachment with ext")?;
            }
            let conn = self.conn.lock().unwrap();
            conn.execute(
                "UPDATE attachment_cache SET local_path = ?2 WHERE part_id = ?1",
                params![part_id, new_path.to_string_lossy().as_ref()],
            )?;
        }
        Ok(Some(new_path))
    }
}

fn sanitize_filename_stem(filename: Option<&str>) -> Option<String> {
    let raw = filename?.trim();
    if raw.is_empty() {
        return None;
    }
    let stem = Path::new(raw)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(raw);
    let cleaned: String = stem
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .take(40)
        .collect();
    let trimmed = cleaned.trim_matches('_');
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

fn resolve_attachment_ext(filename: Option<&str>, mime: &str) -> String {
    if let Some(name) = filename {
        if let Some(ext) = Path::new(name).extension().and_then(|s| s.to_str()) {
            let cleaned: String = ext
                .chars()
                .filter(|c| c.is_ascii_alphanumeric())
                .map(|c| c.to_ascii_lowercase())
                .collect();
            if !cleaned.is_empty() && cleaned.len() <= 8 && cleaned != "bin" {
                return cleaned;
            }
        }
    }
    ext_for_mime(mime).to_string()
}

fn ext_for_mime(mime: &str) -> &'static str {
    match mime.to_ascii_lowercase().as_str() {
        "image/jpeg" | "image/jpg" => "jpg",
        "image/png" => "png",
        "image/gif" => "gif",
        "image/webp" => "webp",
        "image/heic" => "heic",
        "video/3gpp" | "audio/3gpp" => "3gp",
        "video/3gpp2" | "audio/3gpp2" => "3g2",
        "video/mp4" => "mp4",
        "video/quicktime" => "mov",
        "video/webm" => "webm",
        "audio/mpeg" | "audio/mp3" => "mp3",
        "audio/mp4" | "audio/m4a" | "audio/x-m4a" => "m4a",
        "audio/amr" | "audio/amr-wb" => "amr",
        "audio/ogg" | "audio/opus" => "ogg",
        "audio/wav" | "audio/x-wav" => "wav",
        "audio/aac" => "aac",
        "application/pdf" => "pdf",
        "text/x-vcard" | "text/vcard" => "vcf",
        "text/calendar" => "ics",
        "text/plain" => "txt",
        "application/zip" => "zip",
        _ => "bin",
    }
}

fn mime_for_path(path: &Path) -> &'static str {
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
        Some("bmp") => "image/bmp",
        Some("mp4") => "video/mp4",
        Some("mp3") => "audio/mpeg",
        Some("vcf") => "text/x-vcard",
        _ => "application/octet-stream",
    }
}

fn is_media_mime(mime: &str) -> bool {
    !mime.eq_ignore_ascii_case("text/plain") && !mime.eq_ignore_ascii_case("application/smil")
}

fn row_to_outbox(r: &rusqlite::Row<'_>) -> rusqlite::Result<OutboxEntry> {
    let rcpts_json: String = r.get(1)?;
    let paths_json: String = r.get(3)?;
    Ok(OutboxEntry {
        client_msg_id: r.get(0)?,
        recipients: serde_json::from_str(&rcpts_json).unwrap_or_default(),
        body: r.get(2)?,
        attachment_paths: serde_json::from_str(&paths_json).unwrap_or_default(),
        subscription_id: r.get(4)?,
        created_at_ms: r.get(5)?,
        state: r.get(6)?,
        error: r.get(7)?,
    })
}

fn upsert_thread_tx(conn: &Connection, t: &ThreadSummary) -> Result<()> {
    let recipients_json = serde_json::to_string(&t.recipients)?;
    conn.execute(
        "INSERT INTO threads
         (id, recipients_json, display_name, snippet, last_msg_ms, unread_count,
          is_group, pinned, muted, archived, read_up_to_ms, updated_at_ms)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
         ON CONFLICT(id) DO UPDATE SET
            recipients_json = excluded.recipients_json,
            display_name = excluded.display_name,
            snippet = excluded.snippet,
            last_msg_ms = excluded.last_msg_ms,
            unread_count = CASE
                WHEN excluded.unread_count > 0 AND excluded.read_up_to_ms = 0 AND excluded.updated_at_ms > threads.updated_at_ms THEN excluded.unread_count
                WHEN threads.unread_count > 0 AND threads.read_up_to_ms = 0 AND threads.updated_at_ms > excluded.updated_at_ms THEN threads.unread_count
                WHEN MAX(threads.read_up_to_ms, excluded.read_up_to_ms) >= excluded.last_msg_ms THEN 0
                ELSE excluded.unread_count
            END,
            is_group = excluded.is_group,
            pinned = CASE WHEN excluded.updated_at_ms >= threads.updated_at_ms THEN excluded.pinned ELSE threads.pinned END,
            muted = CASE WHEN excluded.updated_at_ms >= threads.updated_at_ms THEN excluded.muted ELSE threads.muted END,
            archived = CASE WHEN excluded.updated_at_ms >= threads.updated_at_ms THEN excluded.archived ELSE threads.archived END,
            read_up_to_ms = CASE
                WHEN excluded.unread_count > 0 AND excluded.read_up_to_ms = 0 AND excluded.updated_at_ms > threads.updated_at_ms THEN 0
                WHEN threads.unread_count > 0 AND threads.read_up_to_ms = 0 AND threads.updated_at_ms > excluded.updated_at_ms THEN 0
                ELSE MAX(threads.read_up_to_ms, excluded.read_up_to_ms)
            END,
            updated_at_ms = MAX(threads.updated_at_ms, excluded.updated_at_ms)",
        params![
            t.id,
            recipients_json,
            t.display_name,
            t.snippet,
            t.last_msg_ms,
            t.unread_count,
            t.is_group as i32,
            t.pinned as i32,
            t.muted as i32,
            t.archived as i32,
            t.read_up_to_ms,
            t.updated_at_ms
        ],
    )?;
    Ok(())
}

fn upsert_message_tx(conn: &Connection, m: &Message) -> Result<()> {
    // If an incoming real message from the phone replaces our provisional `SendAck` message
    // (which used `local:<cid>:<idx>` part_ids), transfer the cached local image paths onto
    // the phone's real Telephony part_ids so Desktop never flashes or re-downloads its own photo.
    let incoming_real_media: Vec<&AttachmentMeta> = m
        .attachments
        .iter()
        .filter(|a| !a.part_id.starts_with("local:") && is_media_mime(&a.mime_type))
        .collect();
    if !incoming_real_media.is_empty() {
        let prev_att_json: Option<String> = conn
            .query_row(
                "SELECT attachments_json FROM messages WHERE id = ?1",
                [&m.id],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(prev_json) = prev_att_json {
            let prev_atts: Vec<AttachmentMeta> =
                serde_json::from_str(&prev_json).unwrap_or_default();
            let prev_local: Vec<&AttachmentMeta> = prev_atts
                .iter()
                .filter(|a| a.part_id.starts_with("local:"))
                .collect();
            for (old_att, new_att) in prev_local.into_iter().zip(incoming_real_media) {
                conn.execute(
                    "INSERT OR IGNORE INTO attachment_cache(part_id, mime_type, filename, local_path, size_bytes)
                     SELECT ?1, ?2, COALESCE(?3, filename), local_path, size_bytes
                     FROM attachment_cache
                     WHERE part_id = ?4",
                    params![
                        new_att.part_id,
                        new_att.mime_type,
                        new_att.filename,
                        old_att.part_id
                    ],
                )?;
            }
        }
    }

    let attachments_json = serde_json::to_string(&m.attachments)?;
    conn.execute(
        "INSERT INTO messages
         (id, thread_id, client_msg_id, sender, sender_name, body, timestamp_ms,
          incoming, is_mms, status, error_detail, attachments_json, subscription_id)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)
         ON CONFLICT(id) DO UPDATE SET
            thread_id = excluded.thread_id,
            client_msg_id = COALESCE(excluded.client_msg_id, messages.client_msg_id),
            sender = excluded.sender,
            sender_name = excluded.sender_name,
            body = excluded.body,
            timestamp_ms = excluded.timestamp_ms,
            incoming = excluded.incoming,
            is_mms = excluded.is_mms,
            status = CASE
                WHEN excluded.incoming = 0 AND messages.status IN (1, 2) AND excluded.status = 0 THEN messages.status
                WHEN excluded.incoming = 0 AND messages.status = 2 AND excluded.status = 1 THEN messages.status
                ELSE excluded.status
            END,
            error_detail = excluded.error_detail,
            attachments_json = excluded.attachments_json,
            subscription_id = excluded.subscription_id",
        params![
            m.id,
            m.thread_id,
            m.client_msg_id,
            m.sender,
            m.sender_name,
            m.body,
            m.timestamp_ms,
            m.incoming as i32,
            m.is_mms as i32,
            m.status.as_i32(),
            m.error_detail,
            attachments_json,
            m.subscription_id
        ],
    )?;
    conn.execute("DELETE FROM messages_fts WHERE msg_id = ?1", [&m.id])?;
    conn.execute(
        "INSERT INTO messages_fts(msg_id, thread_id, sender_name, body) VALUES (?1, ?2, ?3, ?4)",
        params![
            m.id,
            m.thread_id,
            m.sender_name.as_deref().unwrap_or(&m.sender),
            m.body
        ],
    )?;
    Ok(())
}

fn row_to_thread(r: &rusqlite::Row<'_>) -> rusqlite::Result<ThreadSummary> {
    let recipients_json: String = r.get(1)?;
    Ok(ThreadSummary {
        id: r.get(0)?,
        recipients: serde_json::from_str(&recipients_json).unwrap_or_default(),
        display_name: r.get(2)?,
        snippet: r.get(3)?,
        last_msg_ms: r.get(4)?,
        unread_count: r.get(5)?,
        is_group: r.get::<_, i32>(6)? != 0,
        pinned: r.get::<_, i32>(7)? != 0,
        muted: r.get::<_, i32>(8)? != 0,
        archived: r.get::<_, i32>(9)? != 0,
        read_up_to_ms: r.get(10)?,
        updated_at_ms: r.get(11)?,
    })
}

fn row_to_message(r: &rusqlite::Row<'_>) -> rusqlite::Result<Message> {
    let att_json: String = r.get(11)?;
    let attachments: Vec<AttachmentMeta> = serde_json::from_str(&att_json).unwrap_or_default();
    Ok(Message {
        id: r.get(0)?,
        thread_id: r.get(1)?,
        client_msg_id: r.get(2)?,
        sender: r.get(3)?,
        sender_name: r.get(4)?,
        body: r.get(5)?,
        timestamp_ms: r.get(6)?,
        incoming: r.get::<_, i32>(7)? != 0,
        is_mms: r.get::<_, i32>(8)? != 0,
        status: MessageStatus::from_i32(r.get(9)?),
        error_detail: r.get(10)?,
        attachments,
        subscription_id: r.get(12)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lww_flags_monotonic_read_and_fts_search() {
        let store = SkrivStore::open_in_memory().unwrap();
        let t = ThreadSummary {
            id: 7,
            recipients: vec!["+15550001111".into()],
            display_name: "Alice".into(),
            snippet: "See you at the coffee shop".into(),
            last_msg_ms: 1_000,
            unread_count: 2,
            is_group: false,
            pinned: false,
            muted: false,
            archived: false,
            read_up_to_ms: 0,
            updated_at_ms: 500,
        };
        store.upsert_thread(&t).unwrap();

        // Advance read watermark monotonically
        store.advance_thread_read(7, 1_200).unwrap();
        store.advance_thread_read(7, 800).unwrap(); // older value must not regress
        let got = &store.list_threads().unwrap()[0];
        assert_eq!(got.read_up_to_ms, 1_200);
        assert_eq!(got.unread_count, 0);

        // LWW flags: newer wins, older ignored
        store
            .update_thread_flags(
                7,
                &ThreadFlags {
                    pinned: true,
                    muted: false,
                    archived: false,
                    updated_at_ms: 2_000,
                },
            )
            .unwrap();
        store
            .update_thread_flags(
                7,
                &ThreadFlags {
                    pinned: false,
                    muted: true,
                    archived: true,
                    updated_at_ms: 1_500, // stale!
                },
            )
            .unwrap();
        let got = &store.list_threads().unwrap()[0];
        assert!(got.pinned);
        assert!(!got.muted);
        assert_eq!(got.updated_at_ms, 2_000);

        // FTS5 search
        store
            .upsert_message(&Message {
                id: "sms:1".into(),
                thread_id: 7,
                client_msg_id: None,
                sender: "+15550001111".into(),
                sender_name: Some("Alice".into()),
                body: "See you at the coffee shop on Tuesday".into(),
                timestamp_ms: 1_000,
                incoming: true,
                is_mms: false,
                status: MessageStatus::Received,
                error_detail: None,
                attachments: vec![],
                subscription_id: -1,
            })
            .unwrap();
        let hits = store.search_messages("coffee tues", 10).unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].msg_id, "sms:1");
        assert_eq!(hits[0].thread_title, "Alice");
    }

    #[test]
    fn dedup_and_changelog_cursors() {
        let store = SkrivStore::open_in_memory().unwrap();
        assert_eq!(store.find_dedup("uuid-1").unwrap(), None);
        store.record_dedup("uuid-1", "sms:99", 4, 1234).unwrap();
        assert_eq!(
            store.find_dedup("uuid-1").unwrap(),
            Some(("sms:99".into(), 4))
        );

        let c1 = store
            .append_change(&SyncEvent::ThreadDeleted { thread_id: 1 }, 100)
            .unwrap();
        let c2 = store
            .append_change(&SyncEvent::ThreadDeleted { thread_id: 2 }, 200)
            .unwrap();
        assert!(c2.seq > c1.seq);
        let since = store.changes_since(c1.seq, 10).unwrap();
        assert_eq!(since.len(), 1);
        assert_eq!(since[0].seq, c2.seq);
    }

    #[test]
    fn loro_crdt_concurrent_draft_composition_converges() {
        let phone = SkrivStore::open_in_memory().unwrap();
        let desktop = SkrivStore::open_in_memory().unwrap();

        // Both start from the same synced draft
        let (init_upd, init_txt) = phone
            .apply_local_draft(42, "Hello world", 100)
            .unwrap()
            .unwrap();
        assert_eq!(init_txt, "Hello world");
        let (_, d_txt, _, changed) = desktop.merge_remote_draft(42, &init_upd, 101).unwrap();
        assert!(changed);
        assert_eq!(d_txt, "Hello world");

        // Concurrent offline edits:
        // Phone inserts "beautiful " in the middle; Desktop appends "!" at the end AND pastes a photo.
        let (phone_upd, p_mid) = phone
            .apply_local_draft(42, "Hello beautiful world", 200)
            .unwrap()
            .unwrap();
        assert_eq!(p_mid, "Hello beautiful world");

        let (desk_upd, d_mid) = desktop
            .apply_local_draft(42, "Hello world!", 201)
            .unwrap()
            .unwrap();
        assert_eq!(d_mid, "Hello world!");
        let (att_upd, _) = desktop
            .add_local_draft_attachment(
                42,
                &DraftAttachmentMeta {
                    id: "att-1".into(),
                    mime_type: "image/png".into(),
                    filename: "paste.png".into(),
                    size_bytes: 1234,
                },
                202,
            )
            .unwrap();

        // Exchange updates in both directions -> strong eventual consistency for text AND attachments!
        let (_, _, _, _) = phone.merge_remote_draft(42, &desk_upd, 300).unwrap();
        let (_, p_final, p_atts, _) = phone.merge_remote_draft(42, &att_upd, 301).unwrap();
        let (_, d_final, d_atts, _) = desktop.merge_remote_draft(42, &phone_upd, 302).unwrap();
        assert_eq!(p_final, "Hello beautiful world!");
        assert_eq!(d_final, "Hello beautiful world!");
        assert_eq!(p_atts.len(), 1);
        assert_eq!(d_atts.len(), 1);
        assert_eq!(p_atts[0].id, "att-1");

        // Sending clears BOTH text and staged attachments via CRDT op
        let clear_upd = desktop.clear_local_draft(42, 400).unwrap().unwrap();
        assert_eq!(
            desktop.get_draft_state(42).unwrap(),
            (String::new(), vec![])
        );
        let (_, p_cleared, p_cleared_atts, _) =
            phone.merge_remote_draft(42, &clear_upd, 401).unwrap();
        assert_eq!(p_cleared, "");
        assert!(p_cleared_atts.is_empty());
    }

    #[test]
    fn promote_outbox_transfers_local_image_cache_across_snapshot_orderings() {
        let dir = std::env::temp_dir().join(format!("skriv-store-test-{}", rand::random::<u64>()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = SkrivStore::open(&dir).unwrap();
        let img_path = store
            .save_draft_attachment_bytes("datt-1", "image/png", "photo.png", b"PNGDATA")
            .unwrap();
        let path_str = img_path.to_string_lossy().into_owned();

        // Case 1: SendAck arrives BEFORE FullSnapshot
        store
            .enqueue_outbox(&OutboxEntry {
                client_msg_id: "cid-1".into(),
                recipients: vec!["+15551234567".into()],
                body: String::new(),
                attachment_paths: vec![path_str.clone()],
                subscription_id: -1,
                created_at_ms: 1000,
                state: "queued".into(),
                error: None,
            })
            .unwrap();
        store
            .promote_outbox_to_message(
                "cid-1",
                "mms:101",
                7,
                MessageStatus::Sending,
                "",
                &[path_str.clone()],
                true,
                -1,
                1000,
            )
            .unwrap();
        assert!(store.list_all_outbox().unwrap().is_empty());
        let msgs = store.list_messages(7, 10).unwrap();
        assert_eq!(msgs.len(), 1);
        assert_eq!(msgs[0].id, "mms:101");
        assert_eq!(msgs[0].attachments.len(), 1);
        assert_eq!(
            store
                .get_cached_attachment(&msgs[0].attachments[0].part_id)
                .unwrap(),
            Some(img_path.clone())
        );

        // Now FullSnapshot arrives with real Telephony part_id "9001"
        store
            .apply_sync_event(&SyncEvent::MessageUpserted(Message {
                id: "mms:101".into(),
                thread_id: 7,
                client_msg_id: None,
                sender: String::new(),
                sender_name: None,
                body: String::new(),
                timestamp_ms: 1000,
                incoming: false,
                is_mms: true,
                status: MessageStatus::Sent,
                error_detail: None,
                attachments: vec![AttachmentMeta {
                    part_id: "9001".into(),
                    mime_type: "image/jpeg".into(),
                    filename: Some("attachment0".into()),
                    size_bytes: 7,
                    width: None,
                    height: None,
                }],
                subscription_id: -1,
            }))
            .unwrap();
        // Real part_id "9001" is ALREADY cached to the exact same local path!
        assert_eq!(
            store.get_cached_attachment("9001").unwrap(),
            Some(img_path.clone())
        );

        // Case 2: FullSnapshot arrives BEFORE SendAck
        store
            .enqueue_outbox(&OutboxEntry {
                client_msg_id: "cid-2".into(),
                recipients: vec!["+15551234567".into()],
                body: "caption".into(),
                attachment_paths: vec![path_str.clone()],
                subscription_id: -1,
                created_at_ms: 2000,
                state: "queued".into(),
                error: None,
            })
            .unwrap();
        store
            .apply_sync_event(&SyncEvent::MessageUpserted(Message {
                id: "mms:102".into(),
                thread_id: 7,
                client_msg_id: None,
                sender: String::new(),
                sender_name: None,
                body: "caption".into(),
                timestamp_ms: 2000,
                incoming: false,
                is_mms: true,
                status: MessageStatus::Sending,
                error_detail: None,
                attachments: vec![AttachmentMeta {
                    part_id: "9002".into(),
                    mime_type: "image/jpeg".into(),
                    filename: Some("attachment0".into()),
                    size_bytes: 7,
                    width: None,
                    height: None,
                }],
                subscription_id: -1,
            }))
            .unwrap();
        store
            .promote_outbox_to_message(
                "cid-2",
                "mms:102",
                7,
                MessageStatus::Sending,
                "caption",
                &[path_str],
                true,
                -1,
                2000,
            )
            .unwrap();
        assert!(store.list_all_outbox().unwrap().is_empty());
        assert_eq!(store.get_cached_attachment("9002").unwrap(), Some(img_path));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn list_messages_returns_newest_and_around_reaches_older_history() {
        let dir = std::env::temp_dir().join(format!("skriv-store-hist-{}", rand::random::<u64>()));
        let store = SkrivStore::open(&dir).unwrap();
        for i in 1..=25i64 {
            store
                .upsert_message(&Message {
                    id: format!("sms:{i}"),
                    thread_id: 9,
                    client_msg_id: None,
                    sender: "+15550001111".into(),
                    sender_name: None,
                    body: format!("message number {i}"),
                    timestamp_ms: i * 1000,
                    incoming: true,
                    is_mms: false,
                    status: MessageStatus::Received,
                    error_detail: None,
                    attachments: vec![],
                    subscription_id: -1,
                })
                .unwrap();
        }
        // list_messages returns the newest N in chronological order
        let latest = store.list_messages(9, 10).unwrap();
        assert_eq!(latest.len(), 10);
        assert_eq!(latest.first().unwrap().id, "sms:16");
        assert_eq!(latest.last().unwrap().id, "sms:25");

        // list_messages_around reaches an older message outside the default window with context
        let (around, has_newer) = store.list_messages_around(9, "sms:4", 2, 10).unwrap();
        assert!(!has_newer);
        assert_eq!(around.first().unwrap().id, "sms:2");
        assert!(around.iter().any(|m| m.id == "sms:4"));
        assert_eq!(around.last().unwrap().id, "sms:25");

        // search_messages_in_thread matches substrings chronologically within only that thread
        let hits = store.search_messages_in_thread(9, "number 2", 50).unwrap();
        let ids: Vec<&str> = hits.iter().map(|h| h.msg_id.as_str()).collect();
        assert_eq!(
            ids,
            vec![
                "sms:2", "sms:20", "sms:21", "sms:22", "sms:23", "sms:24", "sms:25"
            ]
        );

        // Global search_messages supports "<contact> <word>" multi-token filtering
        store
            .upsert_thread(&ThreadSummary {
                id: 9,
                recipients: vec!["+15550001111".into()],
                display_name: "Tyler".into(),
                snippet: "message number 25".into(),
                last_msg_ms: 25_000,
                unread_count: 0,
                is_group: false,
                pinned: false,
                muted: false,
                archived: false,
                read_up_to_ms: 25_000,
                updated_at_ms: 25_000,
            })
            .unwrap();
        let scoped = store.search_messages("tyler 25", 50).unwrap();
        assert_eq!(scoped.len(), 1);
        assert_eq!(scoped[0].msg_id, "sms:25");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn manual_mark_unread_persists_across_snapshots_and_sync_events() {
        let store = SkrivStore::open_in_memory().unwrap();
        let read_thread = ThreadSummary {
            id: 42,
            recipients: vec!["+15551112222".into()],
            display_name: "Devon".into(),
            snippet: "Sounds good".into(),
            last_msg_ms: 10_000,
            unread_count: 0,
            is_group: false,
            pinned: false,
            muted: false,
            archived: false,
            read_up_to_ms: 10_000,
            updated_at_ms: 10_000,
        };
        store.upsert_thread(&read_thread).unwrap();

        // Phone marks thread unread with a newer updated_at_ms -> Desktop honors unread_count = 1
        let remote_unread = ThreadSummary {
            unread_count: 1,
            read_up_to_ms: 0,
            updated_at_ms: 15_000,
            ..read_thread.clone()
        };
        store.upsert_thread(&remote_unread).unwrap();
        let got = &store.list_threads().unwrap()[0];
        assert_eq!(got.unread_count, 1);
        assert_eq!(got.read_up_to_ms, 0);

        // Repeated identical snapshot preserves unread_count = 1
        store.upsert_thread(&remote_unread).unwrap();
        let got = &store.list_threads().unwrap()[0];
        assert_eq!(got.unread_count, 1);

        // Marking read clears unread_count
        store.set_thread_unread(42, false, 16_000).unwrap();
        let got = &store.list_threads().unwrap()[0];
        assert_eq!(got.unread_count, 0);
        assert!(got.read_up_to_ms >= 10_000);

        // Desktop marks unread locally -> stale older read snapshot does not clobber it
        store.set_thread_unread(42, true, 20_000).unwrap();
        store.upsert_thread(&read_thread).unwrap();
        let got = &store.list_threads().unwrap()[0];
        assert_eq!(got.unread_count, 1);
        assert_eq!(got.read_up_to_ms, 0);
    }
}
