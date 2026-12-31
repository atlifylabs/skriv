//! Loro CRDT draft composition engine for per-thread text + staged attachments synchronization.
//!
//! Each thread owns a `LoroDoc` containing:
//! - `LoroText("draft")`: character-level CRDT text with minimal Unicode prefix/suffix splices
//! - `LoroList("attachments")`: ordered list of JSON-encoded `DraftAttachmentMeta` entries
//!
//! Concurrent text edits AND staged photos/files on Kompakt and Desktop merge cleanly
//! conflict-free across live and offline periods.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use anyhow::{Context, Result};
use loro::{ExportMode, LoroDoc, LoroValue};
use rusqlite::{Connection, OptionalExtension, params};
use skriv_proto::{DraftAttachmentMeta, DraftSnapshot};

const DRAFT_TEXT_CONTAINER: &str = "draft";
const DRAFT_ATTACHMENTS_CONTAINER: &str = "attachments";

pub(crate) struct DraftCrdtState {
    peer_id: u64,
    docs: HashMap<i64, LoroDoc>,
}

impl DraftCrdtState {
    pub(crate) fn new(peer_id: u64) -> Self {
        Self {
            peer_id,
            docs: HashMap::new(),
        }
    }

    fn get_or_load_doc(&mut self, conn: &Connection, thread_id: i64) -> Result<&LoroDoc> {
        if !self.docs.contains_key(&thread_id) {
            let doc = LoroDoc::new();
            doc.set_peer_id(self.peer_id)
                .map_err(|e| anyhow::anyhow!("set loro peer_id: {e}"))?;
            let saved: Option<Vec<u8>> = conn
                .query_row(
                    "SELECT snapshot FROM draft_crdts WHERE thread_id = ?1",
                    [thread_id],
                    |r| r.get(0),
                )
                .optional()?;
            if let Some(bytes) = saved {
                if !bytes.is_empty() {
                    doc.import(&bytes)
                        .map_err(|e| anyhow::anyhow!("import draft snapshot: {e}"))?;
                }
            }
            self.docs.insert(thread_id, doc);
        }
        Ok(self.docs.get(&thread_id).unwrap())
    }
}

pub(crate) fn load_or_create_peer_id(conn: &Connection) -> Result<u64> {
    let existing: Option<String> = conn
        .query_row(
            "SELECT value FROM meta WHERE key = 'loro_peer_id'",
            [],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(s) = existing {
        if let Ok(id) = s.parse::<u64>() {
            if id != 0 {
                return Ok(id);
            }
        }
    }
    let mut id = rand::random::<u64>();
    if id == 0 {
        id = 1;
    }
    conn.execute(
        "INSERT OR REPLACE INTO meta(key, value) VALUES ('loro_peer_id', ?1)",
        [id.to_string()],
    )?;
    Ok(id)
}

pub(crate) fn minimal_unicode_edit(old: &str, new: &str) -> Option<(usize, usize, String)> {
    if old == new {
        return None;
    }
    let old_chars: Vec<char> = old.chars().collect();
    let new_chars: Vec<char> = new.chars().collect();

    let mut prefix = 0usize;
    while prefix < old_chars.len()
        && prefix < new_chars.len()
        && old_chars[prefix] == new_chars[prefix]
    {
        prefix += 1;
    }

    let mut old_end = old_chars.len();
    let mut new_end = new_chars.len();
    while old_end > prefix && new_end > prefix && old_chars[old_end - 1] == new_chars[new_end - 1] {
        old_end -= 1;
        new_end -= 1;
    }

    let del_len = old_end - prefix;
    let insert_str: String = new_chars[prefix..new_end].iter().collect();
    Some((prefix, del_len, insert_str))
}

fn read_doc_attachments(doc: &LoroDoc) -> Vec<DraftAttachmentMeta> {
    let list = doc.get_list(DRAFT_ATTACHMENTS_CONTAINER);
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for i in 0..list.len() {
        if let Some(v) = list.get(i) {
            if let Some(LoroValue::String(s)) = v.into_value().ok() {
                if let Ok(meta) = serde_json::from_str::<DraftAttachmentMeta>(&s) {
                    if seen.insert(meta.id.clone()) {
                        out.push(meta);
                    }
                }
            }
        }
    }
    out
}

fn persist_snapshot(
    conn: &Connection,
    thread_id: i64,
    doc: &LoroDoc,
    now_ms: i64,
) -> Result<Vec<u8>> {
    let snapshot = doc
        .export(ExportMode::Snapshot)
        .map_err(|e| anyhow::anyhow!("export loro snapshot: {e}"))?;
    conn.execute(
        "INSERT OR REPLACE INTO draft_crdts(thread_id, snapshot, updated_at_ms)
         VALUES (?1, ?2, ?3)",
        params![thread_id, &snapshot, now_ms],
    )
    .context("persist draft crdt snapshot")?;
    Ok(snapshot)
}

pub(crate) fn apply_local_draft_text(
    conn_mtx: &Arc<Mutex<Connection>>,
    drafts_mtx: &Arc<Mutex<DraftCrdtState>>,
    thread_id: i64,
    new_text: &str,
    now_ms: i64,
) -> Result<Option<(Vec<u8>, String)>> {
    let conn = conn_mtx.lock().unwrap();
    let mut state = drafts_mtx.lock().unwrap();
    let doc = state.get_or_load_doc(&conn, thread_id)?;
    let text = doc.get_text(DRAFT_TEXT_CONTAINER);
    let current = text.to_string();

    let Some((pos, del_len, ins)) = minimal_unicode_edit(&current, new_text) else {
        return Ok(None);
    };

    let before_vv = doc.oplog_vv();
    if del_len > 0 {
        text.delete(pos, del_len)
            .map_err(|e| anyhow::anyhow!("loro text delete: {e}"))?;
    }
    if !ins.is_empty() {
        text.insert(pos, &ins)
            .map_err(|e| anyhow::anyhow!("loro text insert: {e}"))?;
    }
    doc.commit();

    let update = doc
        .export(ExportMode::updates(&before_vv))
        .map_err(|e| anyhow::anyhow!("export loro update: {e}"))?;
    let _snapshot = persist_snapshot(&conn, thread_id, doc, now_ms)?;
    let resulting = text.to_string();
    Ok(Some((update, resulting)))
}

pub(crate) fn add_local_draft_attachment(
    conn_mtx: &Arc<Mutex<Connection>>,
    drafts_mtx: &Arc<Mutex<DraftCrdtState>>,
    thread_id: i64,
    meta: &DraftAttachmentMeta,
    now_ms: i64,
) -> Result<(Vec<u8>, Vec<DraftAttachmentMeta>)> {
    let conn = conn_mtx.lock().unwrap();
    let mut state = drafts_mtx.lock().unwrap();
    let doc = state.get_or_load_doc(&conn, thread_id)?;
    let existing = read_doc_attachments(doc);
    let before_vv = doc.oplog_vv();
    if !existing.iter().any(|a| a.id == meta.id) {
        let list = doc.get_list(DRAFT_ATTACHMENTS_CONTAINER);
        let json = serde_json::to_string(meta)?;
        list.push(json)
            .map_err(|e| anyhow::anyhow!("loro list push: {e}"))?;
        doc.commit();
    }
    let update = doc
        .export(ExportMode::updates(&before_vv))
        .map_err(|e| anyhow::anyhow!("export loro attachment update: {e}"))?;
    let _ = persist_snapshot(&conn, thread_id, doc, now_ms)?;
    let all = read_doc_attachments(doc);
    Ok((update, all))
}

pub(crate) fn remove_local_draft_attachment(
    conn_mtx: &Arc<Mutex<Connection>>,
    drafts_mtx: &Arc<Mutex<DraftCrdtState>>,
    thread_id: i64,
    att_id: &str,
    now_ms: i64,
) -> Result<Option<(Vec<u8>, Vec<DraftAttachmentMeta>)>> {
    let conn = conn_mtx.lock().unwrap();
    let mut state = drafts_mtx.lock().unwrap();
    let doc = state.get_or_load_doc(&conn, thread_id)?;
    let list = doc.get_list(DRAFT_ATTACHMENTS_CONTAINER);

    let mut remove_indices = Vec::new();
    for i in 0..list.len() {
        if let Some(v) = list.get(i) {
            if let Some(LoroValue::String(s)) = v.into_value().ok() {
                if let Ok(meta) = serde_json::from_str::<DraftAttachmentMeta>(&s) {
                    if meta.id == att_id {
                        remove_indices.push(i);
                    }
                }
            }
        }
    }
    if remove_indices.is_empty() {
        return Ok(None);
    }

    let before_vv = doc.oplog_vv();
    for idx in remove_indices.into_iter().rev() {
        list.delete(idx, 1)
            .map_err(|e| anyhow::anyhow!("loro list delete: {e}"))?;
    }
    doc.commit();
    let update = doc
        .export(ExportMode::updates(&before_vv))
        .map_err(|e| anyhow::anyhow!("export loro attachment remove: {e}"))?;
    let _ = persist_snapshot(&conn, thread_id, doc, now_ms)?;
    let all = read_doc_attachments(doc);
    Ok(Some((update, all)))
}

pub(crate) fn clear_local_draft(
    conn_mtx: &Arc<Mutex<Connection>>,
    drafts_mtx: &Arc<Mutex<DraftCrdtState>>,
    thread_id: i64,
    now_ms: i64,
) -> Result<Option<Vec<u8>>> {
    let conn = conn_mtx.lock().unwrap();
    let mut state = drafts_mtx.lock().unwrap();
    let doc = state.get_or_load_doc(&conn, thread_id)?;
    let text = doc.get_text(DRAFT_TEXT_CONTAINER);
    let list = doc.get_list(DRAFT_ATTACHMENTS_CONTAINER);

    let text_len = text.to_string().chars().count();
    let list_len = list.len();
    if text_len == 0 && list_len == 0 {
        return Ok(None);
    }

    let before_vv = doc.oplog_vv();
    if text_len > 0 {
        text.delete(0, text_len)
            .map_err(|e| anyhow::anyhow!("loro clear text: {e}"))?;
    }
    if list_len > 0 {
        list.delete(0, list_len)
            .map_err(|e| anyhow::anyhow!("loro clear attachments: {e}"))?;
    }
    doc.commit();
    let update = doc
        .export(ExportMode::updates(&before_vv))
        .map_err(|e| anyhow::anyhow!("export loro clear: {e}"))?;
    let _ = persist_snapshot(&conn, thread_id, doc, now_ms)?;
    Ok(Some(update))
}

pub(crate) fn merge_remote_draft(
    conn_mtx: &Arc<Mutex<Connection>>,
    drafts_mtx: &Arc<Mutex<DraftCrdtState>>,
    thread_id: i64,
    update: &[u8],
    now_ms: i64,
) -> Result<(Vec<u8>, String, Vec<DraftAttachmentMeta>, bool)> {
    let conn = conn_mtx.lock().unwrap();
    let mut state = drafts_mtx.lock().unwrap();
    let doc = state.get_or_load_doc(&conn, thread_id)?;
    let before_text = doc.get_text(DRAFT_TEXT_CONTAINER).to_string();
    let before_atts = read_doc_attachments(doc);
    if !update.is_empty() {
        doc.import(update)
            .map_err(|e| anyhow::anyhow!("import loro update: {e}"))?;
    }
    let after_text = doc.get_text(DRAFT_TEXT_CONTAINER).to_string();
    let after_atts = read_doc_attachments(doc);
    let snapshot = persist_snapshot(&conn, thread_id, doc, now_ms)?;
    let changed = before_text != after_text || before_atts != after_atts;
    Ok((snapshot, after_text, after_atts, changed))
}

pub(crate) fn get_draft_state(
    conn_mtx: &Arc<Mutex<Connection>>,
    drafts_mtx: &Arc<Mutex<DraftCrdtState>>,
    thread_id: i64,
) -> Result<(String, Vec<DraftAttachmentMeta>)> {
    let conn = conn_mtx.lock().unwrap();
    let mut state = drafts_mtx.lock().unwrap();
    let doc = state.get_or_load_doc(&conn, thread_id)?;
    Ok((
        doc.get_text(DRAFT_TEXT_CONTAINER).to_string(),
        read_doc_attachments(doc),
    ))
}

pub(crate) fn list_all_drafts(
    conn_mtx: &Arc<Mutex<Connection>>,
    drafts_mtx: &Arc<Mutex<DraftCrdtState>>,
) -> Result<HashMap<i64, (String, Vec<DraftAttachmentMeta>)>> {
    let conn = conn_mtx.lock().unwrap();
    let mut stmt = conn.prepare("SELECT thread_id FROM draft_crdts")?;
    let ids: Vec<i64> = stmt
        .query_map([], |r| r.get(0))?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    let mut state = drafts_mtx.lock().unwrap();
    let mut out = HashMap::new();
    for tid in ids {
        let doc = state.get_or_load_doc(&conn, tid)?;
        let txt = doc.get_text(DRAFT_TEXT_CONTAINER).to_string();
        let atts = read_doc_attachments(doc);
        if !txt.is_empty() || !atts.is_empty() {
            out.insert(tid, (txt, atts));
        }
    }
    Ok(out)
}

pub(crate) fn export_draft_snapshot(
    conn_mtx: &Arc<Mutex<Connection>>,
    drafts_mtx: &Arc<Mutex<DraftCrdtState>>,
    thread_id: i64,
) -> Result<Vec<u8>> {
    let conn = conn_mtx.lock().unwrap();
    let mut state = drafts_mtx.lock().unwrap();
    let doc = state.get_or_load_doc(&conn, thread_id)?;
    doc.export(ExportMode::Snapshot)
        .map_err(|e| anyhow::anyhow!("export loro draft snapshot: {e}"))
}

pub(crate) fn list_draft_snapshots(
    conn_mtx: &Arc<Mutex<Connection>>,
) -> Result<Vec<DraftSnapshot>> {
    let conn = conn_mtx.lock().unwrap();
    let mut stmt = conn.prepare("SELECT thread_id, snapshot FROM draft_crdts")?;
    let rows = stmt.query_map([], |r| {
        Ok(DraftSnapshot {
            thread_id: r.get(0)?,
            snapshot: r.get(1)?,
        })
    })?;
    Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
}

// --- Local blob store for staged draft attachments ---

fn sanitize_id(id: &str) -> String {
    id.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

fn ext_for_mime(mime: &str, filename: &str) -> &'static str {
    if let Some(ext) = Path::new(filename)
        .extension()
        .and_then(|s| s.to_str())
        .map(|s| s.to_ascii_lowercase())
    {
        match ext.as_str() {
            "png" => return "png",
            "jpg" | "jpeg" => return "jpg",
            "gif" => return "gif",
            "webp" => return "webp",
            "mp4" => return "mp4",
            _ => {}
        }
    }
    match mime.to_ascii_lowercase().as_str() {
        "image/png" => "png",
        "image/jpeg" | "image/jpg" => "jpg",
        "image/gif" => "gif",
        "image/webp" => "webp",
        "video/mp4" => "mp4",
        _ => "bin",
    }
}

pub(crate) fn save_draft_blob(
    conn_mtx: &Arc<Mutex<Connection>>,
    data_dir: &Path,
    id: &str,
    mime_type: &str,
    filename: &str,
    data: &[u8],
) -> Result<PathBuf> {
    let dir = data_dir.join("draft_attachments");
    std::fs::create_dir_all(&dir)?;
    let ext = ext_for_mime(mime_type, filename);
    let path = dir.join(format!("{}.{}", sanitize_id(id), ext));
    std::fs::write(&path, data)?;
    let conn = conn_mtx.lock().unwrap();
    conn.execute(
        "INSERT OR REPLACE INTO attachment_cache(part_id, mime_type, filename, local_path, size_bytes)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![
            format!("draft:{id}"),
            mime_type,
            filename,
            path.to_string_lossy().to_string(),
            data.len() as i64
        ],
    )?;
    Ok(path)
}

pub(crate) fn get_draft_blob_meta(
    conn_mtx: &Arc<Mutex<Connection>>,
    id: &str,
) -> Result<Option<(String, String, PathBuf)>> {
    let conn = conn_mtx.lock().unwrap();
    let row: Option<(String, Option<String>, String)> = conn
        .query_row(
            "SELECT mime_type, filename, local_path FROM attachment_cache WHERE part_id = ?1",
            [format!("draft:{id}")],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    if let Some((mime, name, path)) = row {
        let pb = PathBuf::from(path);
        if pb.exists() {
            return Ok(Some((mime, name.unwrap_or_else(|| "photo.png".into()), pb)));
        }
    }
    Ok(None)
}
