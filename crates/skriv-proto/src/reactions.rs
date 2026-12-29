//! Multi-protocol SMS/MMS emoji reaction parser, folder, and formatter.
//!
//! Supports:
//! - Apple iMessage Tapbacks (`Loved "…"`, `Liked "…"`, `Disliked "…"`, `Laughed at "…"`,
//!   `Emphasized "…"`, `Questioned "…"` and `Removed a heart from "…"`, etc.)
//! - Google Messages & iOS 18 custom emoji reactions (`Reacted 🔥 to "…"`, `🔥 to "…"`,
//!   `Removed 🔥 from "…"`)
//! - Straight quotes, curly double/single quotes, guillemets, truncated quotes (`…` / `...`),
//!   and media attachment targets (`an image`, `a photo`, `a video`, `an attachment`).

use std::collections::BTreeMap;

use crate::Message;

/// Canonical quick-reaction emojis offered in Desktop & Kompakt pickers.
pub const QUICK_REACTIONS: &[&str] = &["❤️", "👍", "👎", "😂", "‼️", "❓", "🔥"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReactionOp {
    Add,
    Remove,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReactionTarget {
    /// Quoted body text (possibly truncated with `…` or `...`).
    Quote { text: String, truncated: bool },
    /// Generic media target ("an image", "a photo", "a video", "an attachment", "a movie").
    Media,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedReaction {
    pub op: ReactionOp,
    pub emoji: String,
    pub target: ReactionTarget,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReactionChip {
    pub emoji: String,
    pub count: u32,
    pub reacted_by_me: bool,
    pub senders: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct FoldedMessage {
    pub message: Message,
    pub reactions: Vec<ReactionChip>,
}

const TAPBACK_VERBS: &[(&str, &str, &str)] = &[
    ("Loved", "Removed a heart from", "❤️"),
    ("Liked", "Removed a like from", "👍"),
    ("Disliked", "Removed a dislike from", "👎"),
    ("Laughed at", "Removed a laugh from", "😂"),
    ("Emphasized", "Removed an emphasis from", "‼️"),
    ("Questioned", "Removed a question mark from", "❓"),
];

/// Normalizes minor emoji presentation variants (e.g. `❤` -> `❤️`, `‼` -> `‼️`).
pub fn normalize_emoji(raw: &str) -> String {
    match raw.trim() {
        "❤" | "❤️" | "♥" | "♥️" => "❤️".to_string(),
        "‼" | "‼️" | "❗" | "❗️" => "‼️".to_string(),
        "👍" | "👍🏻" | "👍🏼" | "👍🏽" | "👍🏾" | "👍🏿" => "👍".to_string(),
        "👎" | "👎🏻" | "👎🏼" | "👎🏽" | "👎🏾" | "👎🏿" => "👎".to_string(),
        other => other.to_string(),
    }
}

/// Parses an SMS body as an iMessage Tapback or Google Messages / RCS fallback reaction.
pub fn parse_sms_reaction(body: &str) -> Option<ParsedReaction> {
    let trimmed = body.trim();
    if trimmed.is_empty() {
        return None;
    }

    // 1. Classic Apple iMessage Tapbacks (Add & Remove)
    for &(add_verb, rem_verb, emoji) in TAPBACK_VERBS {
        if let Some(rest) = strip_prefix_space(trimmed, add_verb) {
            if let Some(target) = parse_target(rest) {
                return Some(ParsedReaction {
                    op: ReactionOp::Add,
                    emoji: emoji.to_string(),
                    target,
                });
            }
        }
        if let Some(rest) = strip_prefix_space(trimmed, rem_verb) {
            if let Some(target) = parse_target(rest) {
                return Some(ParsedReaction {
                    op: ReactionOp::Remove,
                    emoji: emoji.to_string(),
                    target,
                });
            }
        }
    }

    // 2. Google Messages & iOS 18 custom emoji: "Reacted <emoji> to <target>"
    if let Some(rest) = strip_prefix_space(trimmed, "Reacted") {
        if let Some((emoji_raw, target_str)) = split_emoji_connector(rest, " to ") {
            if let Some(target) = parse_target(target_str) {
                return Some(ParsedReaction {
                    op: ReactionOp::Add,
                    emoji: normalize_emoji(emoji_raw),
                    target,
                });
            }
        }
    }

    // 3. Removal of custom emoji: "Removed <emoji> from <target>" or "Removed a <emoji> reaction from <target>"
    if let Some(rest) = strip_prefix_space(trimmed, "Removed") {
        if let Some((emoji_raw, target_str)) = split_emoji_connector(rest, " from ") {
            let candidate = emoji_raw
                .trim()
                .trim_start_matches("a ")
                .trim_end_matches(" reaction")
                .trim();
            if is_likely_emoji(candidate) {
                if let Some(target) = parse_target(target_str) {
                    return Some(ParsedReaction {
                        op: ReactionOp::Remove,
                        emoji: normalize_emoji(candidate),
                        target,
                    });
                }
            }
        }
    }

    // 4. Short Google Messages format: "<emoji> to <target>" (e.g. "🔥 to “See you there”")
    if let Some((emoji_raw, target_str)) = split_emoji_connector(trimmed, " to ") {
        if is_likely_emoji(emoji_raw) {
            if let Some(target) = parse_target(target_str) {
                return Some(ParsedReaction {
                    op: ReactionOp::Add,
                    emoji: normalize_emoji(emoji_raw),
                    target,
                });
            }
        }
    }

    None
}

fn strip_prefix_space<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    let rest = s.strip_prefix(prefix)?;
    if rest.starts_with(char::is_whitespace) {
        Some(rest.trim_start())
    } else {
        None
    }
}

fn split_emoji_connector<'a>(s: &'a str, connector: &str) -> Option<(&'a str, &'a str)> {
    let idx = s.find(connector)?;
    let left = s[..idx].trim();
    let right = s[idx + connector.len()..].trim();
    if left.is_empty() || right.is_empty() || left.chars().count() > 16 {
        return None;
    }
    Some((left, right))
}

fn is_likely_emoji(s: &str) -> bool {
    let t = s.trim();
    if t.is_empty() || t.chars().count() > 10 || t.chars().any(char::is_whitespace) {
        return false;
    }
    // Must contain at least one non-ASCII symbol/emoji character (excludes plain words)
    t.chars().any(|c| !c.is_ascii())
}

fn parse_target(raw: &str) -> Option<ReactionTarget> {
    let t = raw.trim();
    if t.is_empty() {
        return None;
    }

    // Quoted text: “...”, "...", «...», ‘...’
    let quote_pairs = [
        ('\u{201C}', '\u{201D}'), // “ ”
        ('"', '"'),
        ('\u{00AB}', '\u{00BB}'), // « »
        ('\u{2018}', '\u{2019}'), // ‘ ’
    ];
    for (open, close) in quote_pairs {
        if let Some(inner) = t.strip_prefix(open).and_then(|s| s.strip_suffix(close)) {
            if let Some(prefix) = inner.strip_suffix('…') {
                return Some(ReactionTarget::Quote {
                    text: prefix.to_string(),
                    truncated: true,
                });
            }
            if let Some(prefix) = inner.strip_suffix("...") {
                return Some(ReactionTarget::Quote {
                    text: prefix.to_string(),
                    truncated: true,
                });
            }
            return Some(ReactionTarget::Quote {
                text: inner.to_string(),
                truncated: false,
            });
        }
    }

    // Media targets (iOS & Google Messages)
    let lower = t.trim_end_matches('.').to_ascii_lowercase();
    if matches!(
        lower.as_str(),
        "an image"
            | "a photo"
            | "a picture"
            | "a video"
            | "a movie"
            | "an audio message"
            | "an attachment"
            | "a file"
            | "a sticker"
            | "a gif"
    ) {
        return Some(ReactionTarget::Media);
    }

    None
}

fn target_matches(target: &ReactionTarget, msg: &Message) -> bool {
    match target {
        ReactionTarget::Media => !msg.attachments.is_empty(),
        ReactionTarget::Quote { text, truncated } => {
            let body = msg.body.trim();
            let q = text.trim();
            if body.is_empty() || q.is_empty() {
                return false;
            }
            if *truncated {
                body.starts_with(q)
                    || body
                        .to_lowercase()
                        .starts_with(&q.to_lowercase())
            } else {
                body == q
                    || body.eq_ignore_ascii_case(q)
                    || (q.len() >= 12 && body.starts_with(q))
            }
        }
    }
}

/// Folds reaction SMS messages onto their target messages and hides raw reaction fallback rows.
pub fn fold_reactions(messages: &[Message]) -> Vec<FoldedMessage> {
    let mut visible: Vec<Message> = Vec::with_capacity(messages.len());
    // Per visible message index: map of (sender_key, emoji) -> (by_me, display_name)
    let mut per_msg: Vec<BTreeMap<(String, String), (bool, String)>> =
        Vec::with_capacity(messages.len());

    for msg in messages {
        if msg.attachments.is_empty() {
            if let Some(parsed) = parse_sms_reaction(&msg.body) {
                // Find the most recent preceding visible message matching target
                let matched_idx = visible
                    .iter()
                    .enumerate()
                    .rev()
                    .find(|(_, candidate)| target_matches(&parsed.target, candidate))
                    .map(|(idx, _)| idx);

                if let Some(target_idx) = matched_idx {
                    let (sender_key, sender_label) = if msg.incoming {
                        let label = msg
                            .sender_name
                            .as_deref()
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .unwrap_or(&msg.sender)
                            .to_string();
                        (msg.sender.clone(), label)
                    } else {
                        ("__me__".to_string(), "You".to_string())
                    };
                    let key = (sender_key, parsed.emoji);
                    match parsed.op {
                        ReactionOp::Add => {
                            per_msg[target_idx].insert(key, (!msg.incoming, sender_label));
                        }
                        ReactionOp::Remove => {
                            per_msg[target_idx].remove(&key);
                        }
                    }
                    continue;
                }
            }
        }
        visible.push(msg.clone());
        per_msg.push(BTreeMap::new());
    }

    visible
        .into_iter()
        .zip(per_msg)
        .map(|(message, rx_map)| {
            // Aggregate by emoji preserving deterministic order
            let mut by_emoji: BTreeMap<String, (u32, bool, Vec<String>)> = BTreeMap::new();
            for ((_, emoji), (by_me, label)) in rx_map {
                let entry = by_emoji.entry(emoji).or_insert((0, false, Vec::new()));
                entry.0 += 1;
                entry.1 |= by_me;
                if !label.is_empty() && !entry.2.contains(&label) {
                    entry.2.push(label);
                }
            }
            let reactions = by_emoji
                .into_iter()
                .map(|(emoji, (count, reacted_by_me, mut senders))| {
                    // Put "You" last or first consistently (others sorted, then "You")
                    senders.sort_by(|a, b| match (a.as_str() == "You", b.as_str() == "You") {
                        (true, false) => std::cmp::Ordering::Greater,
                        (false, true) => std::cmp::Ordering::Less,
                        _ => a.cmp(b),
                    });
                    ReactionChip {
                        emoji,
                        count,
                        reacted_by_me,
                        senders,
                    }
                })
                .collect();
            FoldedMessage { message, reactions }
        })
        .collect()
}

/// Formats an outgoing SMS reaction compatible with Apple iMessage Tapbacks, Google Messages, and Skriv.
pub fn format_outgoing_reaction(
    emoji: &str,
    target_body: &str,
    is_media: bool,
    remove: bool,
) -> String {
    let norm = normalize_emoji(emoji);
    let target_clean = target_body.trim();
    let target_ref = if target_clean.is_empty() && is_media {
        "an image".to_string()
    } else {
        let chars: Vec<char> = target_clean.chars().collect();
        if chars.len() > 64 {
            let clipped: String = chars[..64].iter().collect();
            format!("\u{201C}{clipped}…\u{201D}")
        } else {
            format!("\u{201C}{target_clean}\u{201D}")
        }
    };

    for &(add_verb, rem_verb, canonical) in TAPBACK_VERBS {
        if norm == canonical {
            return if remove {
                format!("{rem_verb} {target_ref}")
            } else {
                format!("{add_verb} {target_ref}")
            };
        }
    }

    if remove {
        format!("Removed {norm} from {target_ref}")
    } else {
        format!("Reacted {norm} to {target_ref}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AttachmentMeta, MessageStatus};

    fn make_msg(id: &str, sender: &str, incoming: bool, body: &str) -> Message {
        Message {
            id: id.into(),
            thread_id: 1,
            client_msg_id: None,
            sender: sender.into(),
            sender_name: None,
            body: body.into(),
            timestamp_ms: 1_000,
            incoming,
            is_mms: false,
            status: MessageStatus::Received,
            error_detail: None,
            attachments: vec![],
            subscription_id: -1,
        }
    }

    #[test]
    fn parses_imessage_google_and_removal_reactions() {
        let r1 = parse_sms_reaction("Loved \u{201C}See you at 7am!\u{201D}").unwrap();
        assert_eq!(r1.op, ReactionOp::Add);
        assert_eq!(r1.emoji, "❤️");
        assert_eq!(
            r1.target,
            ReactionTarget::Quote {
                text: "See you at 7am!".into(),
                truncated: false
            }
        );

        let r2 = parse_sms_reaction("Reacted 🔥 to \"Trailhead is clear...\"").unwrap();
        assert_eq!(r2.op, ReactionOp::Add);
        assert_eq!(r2.emoji, "🔥");
        assert_eq!(
            r2.target,
            ReactionTarget::Quote {
                text: "Trailhead is clear".into(),
                truncated: true
            }
        );

        let r3 = parse_sms_reaction("Removed a heart from “See you at 7am!”").unwrap();
        assert_eq!(r3.op, ReactionOp::Remove);
        assert_eq!(r3.emoji, "❤️");

        let r4 = parse_sms_reaction("Laughed at an image").unwrap();
        assert_eq!(r4.op, ReactionOp::Add);
        assert_eq!(r4.emoji, "😂");
        assert_eq!(r4.target, ReactionTarget::Media);

        let r5 = parse_sms_reaction("Removed 🔥 from \"Trailhead\"").unwrap();
        assert_eq!(r5.op, ReactionOp::Remove);
        assert_eq!(r5.emoji, "🔥");

        let r6 = parse_sms_reaction("🎉 to “We made it!”").unwrap();
        assert_eq!(r6.op, ReactionOp::Add);
        assert_eq!(r6.emoji, "🎉");

        assert!(parse_sms_reaction("I loved that movie!").is_none());
    }

    #[test]
    fn folds_reactions_adds_removes_and_roundtrips_outgoing() {
        let mut photo_msg = make_msg("mms:1", "+15551112222", true, "");
        photo_msg.attachments.push(AttachmentMeta {
            part_id: "p1".into(),
            mime_type: "image/jpeg".into(),
            filename: Some("view.jpg".into()),
            size_bytes: 1000,
            width: None,
            height: None,
        });

        let add_from_me = format_outgoing_reaction("🔥", "Are we still on for 7am?", false, false);
        let love_from_her = format_outgoing_reaction("❤️", "Are we still on for 7am?", false, false);
        let remove_love = format_outgoing_reaction("❤️", "Are we still on for 7am?", false, true);
        let like_photo = format_outgoing_reaction("👍", "", true, false);

        let msgs = vec![
            make_msg("sms:1", "+15551112222", true, "Are we still on for 7am?"),
            photo_msg,
            make_msg("sms:2", "", false, &add_from_me),
            make_msg("sms:3", "+15551112222", true, &love_from_her),
            make_msg("sms:4", "+15551112222", true, &remove_love),
            make_msg("sms:5", "", false, &like_photo),
        ];

        let folded = fold_reactions(&msgs);
        assert_eq!(folded.len(), 2, "all 4 reaction SMS should fold onto targets");
        assert_eq!(folded[0].reactions.len(), 1);
        assert_eq!(folded[0].reactions[0].emoji, "🔥");
        assert_eq!(folded[0].reactions[0].count, 1);
        assert!(folded[0].reactions[0].reacted_by_me);

        assert_eq!(folded[1].reactions.len(), 1);
        assert_eq!(folded[1].reactions[0].emoji, "👍");
        assert!(folded[1].reactions[0].reacted_by_me);
    }
}
