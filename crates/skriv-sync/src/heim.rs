//! Optional replica of text-only Loro documents. No messages, staged media,
//! send queue entries or telephony actions cross this boundary.
use anyhow::{Result, ensure};
use atlify_heim::{App, Home, Report};
use loro::{ContainerTrait, JsonOpContent, LoroDoc};
use serde::{Deserialize, Serialize};
use skriv_store::SkrivStore;
use std::collections::HashMap;

#[derive(Serialize, Deserialize)]
struct Revision {
    version: u8,
    // Android thread numbers can be reused. Match the originating phone
    // identity, its thread number AND the complete participant set.
    conversation: [u8; 32],
    snapshot: Vec<u8>,
}
fn thread_key(phone: &str, id: i64, recipients: &[String]) -> Option<[u8; 32]> {
    if id <= 0 || recipients.is_empty() || recipients.iter().any(|r| r.trim().is_empty()) {
        return None;
    }
    let mut names = recipients.to_vec();
    names.sort();
    Some(*blake3::hash(&postcard::to_stdvec(&(phone, id, names)).ok()?).as_bytes())
}
fn text_only(bytes: &[u8]) -> Result<bool> {
    if bytes.is_empty() || bytes.len() > atlify_heim::MAX_RECORD {
        return Ok(false);
    }
    let doc = LoroDoc::new();
    let status = doc.import(bytes)?;
    ensure!(status.pending.is_none(), "incomplete draft");
    // Checking only the current list would leak removed attachment metadata
    // from the document log. Restrict the entire history to draft text.
    let text = doc.get_text("draft").id();
    let history = doc.export_json_updates(&Default::default(), &doc.oplog_vv())?;
    Ok(!history.changes.is_empty()
        && history.changes.iter().all(|c| {
            c.msg.is_none()
                && c.ops
                    .iter()
                    .all(|op| op.container == text && matches!(op.content, JsonOpContent::Text(_)))
        }))
}
// Loro can re-encode the same operations differently after an import.
fn same_edits(left: &[u8], right: &[u8]) -> Result<bool> {
    let a = LoroDoc::new();
    let b = LoroDoc::new();
    a.import(left)?;
    b.import(right)?;
    Ok(a.oplog_vv() == b.oplog_vv())
}
// Once a draft history participates, do not reassign it if Android later
// recycles the thread number or the user pairs another phone.
fn bound(store: &SkrivStore, id: i64, conversation: [u8; 32]) -> Result<bool> {
    let key = format!("heim:conversation:{id}");
    let value = blake3::Hash::from(conversation).to_hex();
    match store.get_meta(&key)? {
        Some(old) => Ok(old == value.as_str()),
        None => {
            store.set_meta(&key, &value)?;
            Ok(true)
        }
    }
}
fn threads(store: &SkrivStore, phone: &str) -> Result<HashMap<[u8; 32], i64>> {
    Ok(store
        .list_threads()?
        .into_iter()
        .filter_map(|t| Some((thread_key(phone, t.id, &t.recipients)?, t.id)))
        .collect())
}
pub(crate) async fn sync(
    store: &SkrivStore,
    phone: &str,
    still_paired: impl Fn() -> bool,
    mut changed: impl FnMut(i64, Vec<u8>) -> Result<()>,
) -> Result<Report> {
    let home = Home::new(store.data_dir(), App::Skriv);
    ensure!(still_paired(), "Pair with the phone first");
    let mut client = home.connect()?;
    let known = threads(store, phone)?;
    ensure!(!known.is_empty(), "Wait for the first phone snapshot");
    // Pin this membership to the original phone. Never send the previous
    // phone's pending queue to a newly paired phone.
    let scope = format!("heim:phone:{}", client.device());
    match store.get_meta(&scope)? {
        Some(saved) => ensure!(saved == phone, "Heim profile is bound to a different phone"),
        None => store.set_meta(&scope, phone)?,
    }
    let by_id: HashMap<_, _> = known.iter().map(|(key, id)| (*id, *key)).collect();
    for draft in store.list_draft_snapshots()? {
        let Some(&conversation) = by_id.get(&draft.thread_id) else {
            continue;
        };
        let key = format!("{scope}:seen:{}", blake3::Hash::from(conversation));
        let digest = blake3::hash(&draft.snapshot).to_hex().to_string();
        if store.get_meta(&key)?.as_ref() == Some(&digest) {
            continue;
        }
        if !text_only(&draft.snapshot)? || !bound(store, draft.thread_id, conversation)? {
            continue;
        }
        let bytes = postcard::to_stdvec(&Revision {
            version: 1,
            conversation,
            snapshot: draft.snapshot,
        })?;
        ensure!(
            bytes.len() <= atlify_heim::MAX_RECORD,
            "Draft history is too large"
        );
        client.queue(&bytes)?;
        store.set_meta(&key, &digest)?;
    }
    ensure!(still_paired() && home.enabled(), "Heim paused");
    client
        .sync(|bytes| {
            let (rev, tail) = postcard::take_from_bytes::<Revision>(bytes)?;
            ensure!(
                rev.version == 1 && tail.is_empty() && text_only(&rev.snapshot)?,
                "unsupported draft"
            );
            ensure!(still_paired() && home.enabled(), "Heim paused");
            if let Some(&id) = known.get(&rev.conversation)
                && threads(store, phone)?.get(&rev.conversation) == Some(&id)
                && bound(store, id, rev.conversation)?
            {
                let (snapshot, _, _, is_changed) =
                    store.merge_remote_draft(id, &rev.snapshot, crate::now_ms())?;
                // Suppress only exact echoes. A concurrently edited document is queued on the next pass.
                if snapshot == rev.snapshot || same_edits(&snapshot, &rev.snapshot)? {
                    let key = format!("{scope}:seen:{}", blake3::Hash::from(rev.conversation));
                    store.set_meta(&key, &blake3::hash(&snapshot).to_hex())?;
                }
                if is_changed {
                    changed(id, snapshot)?
                }
            }
            Ok(())
        })
        .await
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_address_and_phone_binding() {
        let a = thread_key("one", 1, &["a".into(), "b".into()]);
        assert_eq!(a, thread_key("one", 1, &["b".into(), "a".into()]));
        assert_ne!(a, thread_key("two", 1, &["a".into(), "b".into()]));
        assert_ne!(a, thread_key("one", 1, &["a".into()]));
        assert_eq!(None, thread_key("one", 1, &[]));
    }
    #[test]
    fn accepts_clears_and_rejects_removed_attachment_history() -> Result<()> {
        let store = SkrivStore::open_in_memory()?;
        store.apply_local_draft(1, "hello", 100)?;
        assert!(text_only(&store.export_draft_snapshot(1)?)?);
        store.clear_local_draft(1, 110)?;
        assert!(text_only(&store.export_draft_snapshot(1)?)?);
        let doc = LoroDoc::new();
        doc.get_text("draft").insert(0, "private")?;
        let list = doc.get_list("attachments");
        list.push("private-file")?;
        doc.commit();
        list.delete(0, 1)?;
        assert!(!text_only(&doc.export(loro::ExportMode::Snapshot)?)?);
        Ok(())
    }
}

#[cfg(test)]
mod interoperability {
    use super::*;
    use anyhow::{Result, ensure};
    use atlify_heim::{App, Home, write_invitation};
    use std::{
        io::{BufRead, BufReader},
        net::UdpSocket,
        process::{Command, Stdio},
    };
    struct Process(std::process::Child);
    impl Drop for Process {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    #[tokio::test]
    #[ignore = "requires the HEIM_TEST_BIN executable"]
    async fn paired_apps_resume_through_home() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let app = App::Skriv;
        let endpoint = UdpSocket::bind("127.0.0.1:0")?.local_addr()?;
        let bin = std::env::var_os("HEIM_TEST_BIN").expect("set HEIM_TEST_BIN");
        let node = || {
            let mut c = Command::new(&bin);
            c.env("HEIM_DATA_DIR", dir.path().join("node"))
                .env_remove("HEIM_SCOPED")
                .env_remove("HEIM_BIND")
                .env_remove("HEIM_LOCAL_ONLY")
                .env_remove("HEIM_QUOTA_MB");
            c
        };
        let ticket = node().arg("pair").output()?;
        ensure!(ticket.status.success());
        let setup = dir.path().join("private.heim");
        write_invitation(
            &setup,
            app,
            endpoint,
            std::str::from_utf8(&ticket.stdout)?,
            None,
        )?;
        let enroll = |name: &str| -> Result<Home> {
            let path = dir.path().join(name);
            std::fs::create_dir(&path)?;
            let home = Home::new(&path, app);
            let id = home.import_file(&setup)?;
            ensure!(!home.enabled() && node().args(["allow", &id]).output()?.status.success());
            home.set_enabled(true)?;
            Ok(home)
        };
        let a = enroll("a")?;
        let b = enroll("b")?;
        let mut process = Process(
            node()
                .args(["start", "--local-only", "--bind", &endpoint.to_string()])
                .stdout(Stdio::piped())
                .spawn()?,
        );
        let mut line = String::new();
        // Keep the pipe open while Heim finishes writing its startup banner.
        BufReader::new(process.0.stdout.as_mut().unwrap()).read_line(&mut line)?;
        ensure!(line.contains("online"));

        let left = SkrivStore::open(dir.path().join("a"))?;
        let right = SkrivStore::open(dir.path().join("b"))?;
        let thread = |recipient: &str| skriv_proto::ThreadSummary {
            id: 7,
            recipients: vec![recipient.into()],
            display_name: String::new(),
            snippet: String::new(),
            last_msg_ms: 0,
            unread_count: 0,
            is_group: false,
            pinned: false,
            muted: false,
            archived: false,
            read_up_to_ms: 0,
            updated_at_ms: 0,
        };
        left.upsert_thread(&thread("one"))?;
        right.upsert_thread(&thread("one"))?;
        left.apply_local_draft(7, "Test", 1)?;
        assert_eq!(sync(&left, "phone", || true, |_, _| Ok(())).await?.sent, 1);
        sync(&right, "phone", || true, |_, _| Ok(())).await?;
        assert_eq!(right.get_draft_text(7)?, "Test");
        assert_eq!(sync(&right, "phone", || true, |_, _| Ok(())).await?.sent, 0);
        left.apply_local_draft(7, "Test again", 2)?;
        right.apply_local_draft(7, "A Test", 2)?;
        for db in [&left, &right, &left] {
            sync(db, "phone", || true, |_, _| Ok(())).await?;
        }
        assert_eq!(left.get_draft_text(7)?, "A Test again");
        assert_eq!(left.get_draft_text(7)?, right.get_draft_text(7)?);
        left.clear_local_draft(7, 3)?;
        for db in [&left, &right] {
            sync(db, "phone", || true, |_, _| Ok(())).await?;
        }
        assert!(right.get_draft_text(7)?.is_empty());
        assert!(
            sync(&right, "another", || true, |_, _| Ok(()))
                .await
                .is_err()
        );
        right.upsert_thread(&thread("different"))?;
        left.apply_local_draft(7, "Private", 4)?;
        for db in [&left, &right] {
            sync(db, "phone", || true, |_, _| Ok(())).await?;
        }
        assert!(right.get_draft_text(7)?.is_empty());
        right.apply_local_draft(7, "Another address", 5)?;
        assert_eq!(sync(&right, "phone", || true, |_, _| Ok(())).await?.sent, 0);
        assert!(a.enabled());

        b.set_enabled(false)?;
        assert!(b.connect().is_err());
        Ok(())
    }
}
