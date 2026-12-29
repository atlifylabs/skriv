//! Pure-Rust OMA MMS 1.2 binary PDU encoder & decoder (WAP-209 / OMA-TS-MMS-ENC).
//!
//! Android 12's `SmsManager.sendMultimediaMessage()` and `downloadMultimediaMessage()`
//! handle carrier APN selection, cellular network binding, and HTTP/WAP transport
//! natively. The only piece an SMS/MMS app needs to build and parse is the binary
//! MMS PDU payload:
//! - `M-Notification.ind` (0x82): incoming WAP push notification with download URL
//! - `M-Retrieve.conf` (0x84): downloaded MMS message with headers + multipart body
//! - `M-Send.req` (0x80): outgoing 1:1 or Group MMS with multipart text & media
//! - `M-NotifyResp.ind` (0x83) / `M-Acknowledge.ind` (0x85): carrier delivery acks

use thiserror::Error;

// MMS header field assignments (high bit 0x80 set on wire)
const H_BCC: u8 = 0x81;
const H_CC: u8 = 0x82;
const H_CONTENT_LOCATION: u8 = 0x83;
const H_CONTENT_TYPE: u8 = 0x84;
const H_DATE: u8 = 0x85;
const H_DELIVERY_REPORT: u8 = 0x86;
const H_EXPIRY: u8 = 0x88;
const H_FROM: u8 = 0x89;
const H_MESSAGE_CLASS: u8 = 0x8A;
const H_MESSAGE_ID: u8 = 0x8B;
const H_MESSAGE_TYPE: u8 = 0x8C;
const H_MMS_VERSION: u8 = 0x8D;
const H_MESSAGE_SIZE: u8 = 0x8E;
const H_PRIORITY: u8 = 0x8F;
const H_READ_REPORT: u8 = 0x90;
const H_RESPONSE_STATUS: u8 = 0x92;
const H_STATUS: u8 = 0x95;
const H_SUBJECT: u8 = 0x96;
const H_TO: u8 = 0x97;
const H_TRANSACTION_ID: u8 = 0x98;

// Message types
pub const MSG_TYPE_SEND_REQ: u8 = 0x80;
pub const MSG_TYPE_SEND_CONF: u8 = 0x81;
pub const MSG_TYPE_NOTIFICATION_IND: u8 = 0x82;
pub const MSG_TYPE_NOTIFYRESP_IND: u8 = 0x83;
pub const MSG_TYPE_RETRIEVE_CONF: u8 = 0x84;
pub const MSG_TYPE_ACKNOWLEDGE_IND: u8 = 0x85;

// MMS Version 1.2 (major 1, minor 2 -> 0x92 with high bit set)
const MMS_VERSION_1_2: u8 = 0x92;

// Well-known WAP content types (short-integer = value | 0x80)
const CT_TEXT_PLAIN: u8 = 0x03;
const CT_IMAGE_GIF: u8 = 0x1D;
const CT_IMAGE_JPEG: u8 = 0x1E;
const CT_IMAGE_PNG: u8 = 0x20;
const CT_MULTIPART_MIXED: u8 = 0x23;
const CT_MULTIPART_RELATED: u8 = 0x33;

// Well-known WSP part header assignments
const WSP_CONTENT_LOCATION: u8 = 0x8E;
const WSP_CONTENT_ID: u8 = 0xC0;

// Well-known WSP Content-Type parameters
const PARAM_CHARSET: u8 = 0x81;
const PARAM_NAME_DEPRECATED: u8 = 0x85;
const PARAM_TYPE: u8 = 0x89;
const PARAM_START: u8 = 0x8A;
const PARAM_FILENAME: u8 = 0x97;

// IANA MIBenum UTF-8 = 106 (0x6A -> short int 0xEA)
const CHARSET_UTF8_SHORT: u8 = 0xEA;

#[derive(Debug, Error)]
pub enum MmsPduError {
    #[error("unexpected end of PDU at offset {0}")]
    Truncated(usize),
    #[error("unexpected message type: expected 0x{expected:02x}, got 0x{actual:02x}")]
    UnexpectedMessageType { expected: u8, actual: u8 },
    #[error("missing required field: {0}")]
    MissingField(&'static str),
    #[error("invalid PDU encoding: {0}")]
    Invalid(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MmsNotification {
    pub transaction_id: String,
    pub content_location: String,
    pub from: Option<String>,
    pub subject: Option<String>,
    pub message_size: u64,
    pub expiry_secs: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MmsPart {
    pub content_type: String,
    pub content_id: Option<String>,
    pub filename: Option<String>,
    pub data: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MmsRetrieve {
    pub transaction_id: Option<String>,
    pub message_id: Option<String>,
    pub from: Option<String>,
    pub to: Vec<String>,
    pub cc: Vec<String>,
    pub subject: Option<String>,
    pub date_secs: Option<i64>,
    pub parts: Vec<MmsPart>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MmsSendInput {
    pub transaction_id: String,
    pub recipients: Vec<String>,
    pub subject: Option<String>,
    pub text: Option<String>,
    pub attachments: Vec<MmsPart>,
}

// --- Low-level WAP primitives ---

struct Cursor<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> Cursor<'a> {
    fn new(buf: &'a [u8]) -> Self {
        Self { buf, pos: 0 }
    }

    fn remaining(&self) -> usize {
        self.buf.len().saturating_sub(self.pos)
    }

    fn peek(&self) -> Option<u8> {
        self.buf.get(self.pos).copied()
    }

    fn read_u8(&mut self) -> Result<u8, MmsPduError> {
        let b = *self
            .buf
            .get(self.pos)
            .ok_or(MmsPduError::Truncated(self.pos))?;
        self.pos += 1;
        Ok(b)
    }

    fn read_bytes(&mut self, n: usize) -> Result<&'a [u8], MmsPduError> {
        if self.pos + n > self.buf.len() {
            return Err(MmsPduError::Truncated(self.pos));
        }
        let s = &self.buf[self.pos..self.pos + n];
        self.pos += n;
        Ok(s)
    }

    fn read_uintvar(&mut self) -> Result<u64, MmsPduError> {
        let mut val = 0u64;
        for _ in 0..5 {
            let b = self.read_u8()?;
            val = (val << 7) | u64::from(b & 0x7F);
            if b & 0x80 == 0 {
                return Ok(val);
            }
        }
        Err(MmsPduError::Invalid("uintvar exceeds 5 bytes".into()))
    }

    fn read_value_length(&mut self) -> Result<usize, MmsPduError> {
        let b = self.read_u8()?;
        if b <= 30 {
            Ok(b as usize)
        } else if b == 31 {
            Ok(self.read_uintvar()? as usize)
        } else {
            Err(MmsPduError::Invalid(format!(
                "invalid value-length byte 0x{b:02x}"
            )))
        }
    }

    fn read_long_integer(&mut self) -> Result<u64, MmsPduError> {
        let len = self.read_u8()? as usize;
        if len > 8 {
            return Err(MmsPduError::Invalid(format!(
                "long-integer length {len} > 8"
            )));
        }
        let bytes = self.read_bytes(len)?;
        let mut val = 0u64;
        for &b in bytes {
            val = (val << 8) | u64::from(b);
        }
        Ok(val)
    }

    fn read_integer_value(&mut self) -> Result<u64, MmsPduError> {
        let p = self.peek().ok_or(MmsPduError::Truncated(self.pos))?;
        if p & 0x80 != 0 {
            self.pos += 1;
            Ok(u64::from(p & 0x7F))
        } else {
            self.read_long_integer()
        }
    }

    fn read_text_string(&mut self) -> Result<String, MmsPduError> {
        // Optional Quote (0x7F) prefix in WSP
        if self.peek() == Some(0x7F) {
            self.pos += 1;
        }
        let start = self.pos;
        while self.pos < self.buf.len() && self.buf[self.pos] != 0 {
            self.pos += 1;
        }
        let slice = &self.buf[start..self.pos];
        if self.pos < self.buf.len() && self.buf[self.pos] == 0 {
            self.pos += 1;
        }
        Ok(String::from_utf8_lossy(slice).into_owned())
    }

    fn read_encoded_string(&mut self) -> Result<String, MmsPduError> {
        let p = self.peek().ok_or(MmsPduError::Truncated(self.pos))?;
        if p <= 31 {
            let vlen = self.read_value_length()?;
            let end = self.pos + vlen;
            if end > self.buf.len() {
                return Err(MmsPduError::Truncated(self.pos));
            }
            let _charset = self.read_integer_value()?;
            let remaining = end.saturating_sub(self.pos);
            let raw = self.read_bytes(remaining)?;
            let trimmed = raw.strip_suffix(&[0]).unwrap_or(raw);
            Ok(String::from_utf8_lossy(trimmed).into_owned())
        } else {
            self.read_text_string()
        }
    }

    fn read_from_value(&mut self) -> Result<Option<String>, MmsPduError> {
        let vlen = self.read_value_length()?;
        let end = self.pos + vlen;
        if end > self.buf.len() {
            return Err(MmsPduError::Truncated(self.pos));
        }
        let token = self.read_u8()?;
        let res = if token == 0x80 {
            // Address-present-token
            Some(clean_mms_address(&self.read_encoded_string()?))
        } else {
            // 0x81 = Insert-address-token
            None
        };
        self.pos = end;
        Ok(res)
    }

    fn read_content_type(&mut self) -> Result<(String, Option<String>), MmsPduError> {
        let p = self.peek().ok_or(MmsPduError::Truncated(self.pos))?;
        if p & 0x80 != 0 {
            self.pos += 1;
            return Ok((well_known_content_type(p & 0x7F).to_string(), None));
        }
        if p > 31 {
            return Ok((self.read_text_string()?, None));
        }
        // Content-general-form: Value-length Media-type *(Parameter)
        let vlen = self.read_value_length()?;
        let end = self.pos + vlen;
        if end > self.buf.len() {
            return Err(MmsPduError::Truncated(self.pos));
        }
        let first = self.peek().ok_or(MmsPduError::Truncated(self.pos))?;
        let ct = if first & 0x80 != 0 {
            self.pos += 1;
            well_known_content_type(first & 0x7F).to_string()
        } else {
            self.read_text_string()?
        };
        let mut filename: Option<String> = None;
        while self.pos < end {
            let param = self.peek().unwrap_or(0);
            if param & 0x80 != 0 {
                self.pos += 1;
                match param {
                    PARAM_CHARSET => {
                        let _ = self.read_integer_value();
                    }
                    PARAM_NAME_DEPRECATED | PARAM_FILENAME => {
                        if let Ok(name) = self.read_text_string() {
                            if !name.is_empty() {
                                filename = Some(name);
                            }
                        }
                    }
                    PARAM_TYPE | PARAM_START => {
                        if self.peek().is_some_and(|b| b & 0x80 != 0) {
                            let _ = self.read_u8();
                        } else {
                            let _ = self.read_text_string();
                        }
                    }
                    _ => {
                        // Skip unknown well-known param value
                        if self.peek().is_some_and(|b| b & 0x80 != 0) {
                            let _ = self.read_u8();
                        } else if self.peek().is_some_and(|b| b <= 31) {
                            if let Ok(l) = self.read_value_length() {
                                self.pos = (self.pos + l).min(end);
                            } else {
                                break;
                            }
                        } else {
                            let _ = self.read_text_string();
                        }
                    }
                }
            } else {
                // Untyped parameter name=value
                let name = self.read_text_string()?;
                let val = self.read_text_string()?;
                if name.eq_ignore_ascii_case("name") || name.eq_ignore_ascii_case("filename") {
                    filename = Some(val);
                }
            }
        }
        self.pos = end;
        Ok((ct, filename))
    }

    fn skip_unknown_header(&mut self) -> Result<(), MmsPduError> {
        let p = self.peek().ok_or(MmsPduError::Truncated(self.pos))?;
        if p & 0x80 != 0 {
            self.pos += 1;
        } else if p <= 31 {
            let l = self.read_value_length()?;
            let _ = self.read_bytes(l)?;
        } else {
            let _ = self.read_text_string()?;
        }
        Ok(())
    }
}

fn well_known_content_type(code: u8) -> &'static str {
    match code {
        0x00 => "*/*",
        0x01 => "text/*",
        0x02 => "text/html",
        0x03 => "text/plain",
        0x07 => "text/x-vCard",
        0x1C => "image/*",
        0x1D => "image/gif",
        0x1E => "image/jpeg",
        0x1F => "image/tiff",
        0x20 => "image/png",
        0x23 => "application/vnd.wap.multipart.mixed",
        0x33 => "application/vnd.wap.multipart.related",
        0x34 => "application/smil",
        _ => "application/octet-stream",
    }
}

fn short_code_for_content_type(ct: &str) -> Option<u8> {
    match ct.to_ascii_lowercase().as_str() {
        "text/plain" => Some(CT_TEXT_PLAIN),
        "image/gif" => Some(CT_IMAGE_GIF),
        "image/jpeg" | "image/jpg" => Some(CT_IMAGE_JPEG),
        "image/png" => Some(CT_IMAGE_PNG),
        "application/vnd.wap.multipart.mixed" => Some(CT_MULTIPART_MIXED),
        "application/vnd.wap.multipart.related" => Some(CT_MULTIPART_RELATED),
        _ => None,
    }
}

/// Strips carrier `/TYPE=PLMN` suffix from MMS addresses.
pub fn clean_mms_address(raw: &str) -> String {
    let trimmed = raw.trim();
    if let Some(idx) = trimmed.to_ascii_uppercase().find("/TYPE=") {
        trimmed[..idx].trim().to_string()
    } else {
        trimmed.to_string()
    }
}

fn write_uintvar(out: &mut Vec<u8>, mut val: u64) {
    let mut tmp = [0u8; 5];
    let mut idx = 4usize;
    tmp[idx] = (val & 0x7F) as u8;
    val >>= 7;
    while val > 0 && idx > 0 {
        idx -= 1;
        tmp[idx] = ((val & 0x7F) as u8) | 0x80;
        val >>= 7;
    }
    out.extend_from_slice(&tmp[idx..]);
}

fn write_value_length(out: &mut Vec<u8>, len: usize) {
    if len <= 30 {
        out.push(len as u8);
    } else {
        out.push(31);
        write_uintvar(out, len as u64);
    }
}

fn write_text_string(out: &mut Vec<u8>, s: &str) {
    if s.as_bytes().first().is_some_and(|&b| b >= 0x80) {
        out.push(0x7F);
    }
    out.extend_from_slice(s.as_bytes());
    out.push(0x00);
}

fn write_encoded_utf8_string(out: &mut Vec<u8>, s: &str) {
    if s.is_ascii() {
        write_text_string(out, s);
    } else {
        let mut inner = Vec::with_capacity(s.len() + 3);
        inner.push(CHARSET_UTF8_SHORT);
        inner.extend_from_slice(s.as_bytes());
        inner.push(0x00);
        write_value_length(out, inner.len());
        out.extend_from_slice(&inner);
    }
}

// --- Public Decoders ---

/// Decode an incoming `M-Notification.ind` WAP Push PDU.
pub fn decode_notification_ind(pdu: &[u8]) -> Result<MmsNotification, MmsPduError> {
    let mut c = Cursor::new(pdu);
    let mut msg_type: Option<u8> = None;
    let mut transaction_id: Option<String> = None;
    let mut content_location: Option<String> = None;
    let mut from: Option<String> = None;
    let mut subject: Option<String> = None;
    let mut message_size = 0u64;
    let mut expiry_secs = 0u64;

    while c.remaining() > 0 {
        let hdr = c.read_u8()?;
        match hdr {
            H_MESSAGE_TYPE => msg_type = Some(c.read_u8()?),
            H_TRANSACTION_ID => transaction_id = Some(c.read_text_string()?),
            H_MMS_VERSION => {
                let _ = c.read_u8()?;
            }
            H_FROM => from = c.read_from_value()?,
            H_SUBJECT => subject = Some(c.read_encoded_string()?),
            H_MESSAGE_CLASS => {
                if c.peek().is_some_and(|b| b & 0x80 != 0) {
                    let _ = c.read_u8()?;
                } else {
                    let _ = c.read_text_string()?;
                }
            }
            H_MESSAGE_SIZE => message_size = c.read_long_integer()?,
            H_EXPIRY => {
                let vlen = c.read_value_length()?;
                let end = c.pos + vlen;
                let _token = c.read_u8()?; // 0x80 absolute or 0x81 relative
                expiry_secs = c.read_long_integer().unwrap_or(0);
                c.pos = end.min(pdu.len());
            }
            H_CONTENT_LOCATION => content_location = Some(c.read_text_string()?),
            _ => c.skip_unknown_header()?,
        }
    }

    let actual = msg_type.ok_or(MmsPduError::MissingField("X-Mms-Message-Type"))?;
    if actual != MSG_TYPE_NOTIFICATION_IND {
        return Err(MmsPduError::UnexpectedMessageType {
            expected: MSG_TYPE_NOTIFICATION_IND,
            actual,
        });
    }

    Ok(MmsNotification {
        transaction_id: transaction_id.ok_or(MmsPduError::MissingField("X-Mms-Transaction-Id"))?,
        content_location: content_location
            .ok_or(MmsPduError::MissingField("X-Mms-Content-Location"))?,
        from,
        subject,
        message_size,
        expiry_secs,
    })
}

/// Decode a downloaded `M-Retrieve.conf` MMS PDU including all multipart body parts.
pub fn decode_retrieve_conf(pdu: &[u8]) -> Result<MmsRetrieve, MmsPduError> {
    let mut c = Cursor::new(pdu);
    let mut msg_type: Option<u8> = None;
    let mut transaction_id: Option<String> = None;
    let mut message_id: Option<String> = None;
    let mut from: Option<String> = None;
    let mut to = Vec::new();
    let mut cc = Vec::new();
    let mut subject: Option<String> = None;
    let mut date_secs: Option<i64> = None;
    let mut root_ct: Option<String> = None;

    while c.remaining() > 0 {
        let hdr = c.read_u8()?;
        match hdr {
            H_MESSAGE_TYPE => msg_type = Some(c.read_u8()?),
            H_TRANSACTION_ID => transaction_id = Some(c.read_text_string()?),
            H_MMS_VERSION => {
                let _ = c.read_u8()?;
            }
            H_MESSAGE_ID => message_id = Some(c.read_text_string()?),
            H_DATE => date_secs = Some(c.read_long_integer()? as i64),
            H_FROM => from = c.read_from_value()?,
            H_TO => to.push(clean_mms_address(&c.read_encoded_string()?)),
            H_CC => cc.push(clean_mms_address(&c.read_encoded_string()?)),
            H_BCC => {
                let _ = c.read_encoded_string()?;
            }
            H_SUBJECT => subject = Some(c.read_encoded_string()?),
            H_PRIORITY | H_DELIVERY_REPORT | H_READ_REPORT | H_STATUS | H_RESPONSE_STATUS => {
                let _ = c.read_u8()?;
            }
            H_MESSAGE_CLASS => {
                if c.peek().is_some_and(|b| b & 0x80 != 0) {
                    let _ = c.read_u8()?;
                } else {
                    let _ = c.read_text_string()?;
                }
            }
            H_CONTENT_TYPE => {
                let (ct, _) = c.read_content_type()?;
                root_ct = Some(ct);
                // Content-Type is ALWAYS the last MMS header before the body!
                break;
            }
            _ => c.skip_unknown_header()?,
        }
    }

    let actual = msg_type.ok_or(MmsPduError::MissingField("X-Mms-Message-Type"))?;
    if actual != MSG_TYPE_RETRIEVE_CONF && actual != MSG_TYPE_SEND_REQ {
        return Err(MmsPduError::UnexpectedMessageType {
            expected: MSG_TYPE_RETRIEVE_CONF,
            actual,
        });
    }

    let mut parts = Vec::new();
    let root_ct_str = root_ct.as_deref().unwrap_or("");
    if root_ct_str.contains("multipart") && c.remaining() > 0 {
        let count = c.read_uintvar()? as usize;
        for _ in 0..count {
            let headers_len = c.read_uintvar()? as usize;
            let data_len = c.read_uintvar()? as usize;
            let hdr_end = c.pos + headers_len;
            if hdr_end > pdu.len() {
                return Err(MmsPduError::Truncated(c.pos));
            }
            let (part_ct, mut filename) = c.read_content_type()?;
            let mut content_id: Option<String> = None;
            while c.pos < hdr_end {
                let ph = c.read_u8()?;
                match ph {
                    WSP_CONTENT_ID => {
                        let cid = c.read_text_string()?;
                        content_id = Some(cid.trim_matches(['<', '>']).to_string());
                    }
                    WSP_CONTENT_LOCATION => {
                        let loc = c.read_text_string()?;
                        if filename.is_none() && !loc.is_empty() {
                            filename = Some(loc);
                        }
                    }
                    b if b & 0x80 != 0 => {
                        // Skip other well-known part headers
                        if c.peek().is_some_and(|x| x & 0x80 != 0) {
                            let _ = c.read_u8();
                        } else if c.peek().is_some_and(|x| x <= 31) {
                            if let Ok(l) = c.read_value_length() {
                                c.pos = (c.pos + l).min(hdr_end);
                            } else {
                                break;
                            }
                        } else {
                            let _ = c.read_text_string();
                        }
                    }
                    _ => {
                        // Text header name + value
                        c.pos -= 1;
                        let name = c.read_text_string()?;
                        let val = c.read_text_string()?;
                        if name.eq_ignore_ascii_case("Content-Location") && filename.is_none() {
                            filename = Some(val);
                        } else if name.eq_ignore_ascii_case("Content-ID") && content_id.is_none() {
                            content_id = Some(val.trim_matches(['<', '>']).to_string());
                        }
                    }
                }
            }
            c.pos = hdr_end;
            let data = c.read_bytes(data_len)?.to_vec();
            parts.push(MmsPart {
                content_type: part_ct,
                content_id,
                filename,
                data,
            });
        }
    } else if c.remaining() > 0 {
        // Single-part body
        let data = c.read_bytes(c.remaining())?.to_vec();
        parts.push(MmsPart {
            content_type: root_ct.unwrap_or_else(|| "text/plain".into()),
            content_id: None,
            filename: None,
            data,
        });
    }

    Ok(MmsRetrieve {
        transaction_id,
        message_id,
        from,
        to,
        cc,
        subject,
        date_secs,
        parts,
    })
}

// --- Public Encoders ---

/// Encode an outgoing `M-Send.req` PDU supporting 1:1 and Group MMS with text and media parts.
pub fn encode_send_req(input: &MmsSendInput) -> Result<Vec<u8>, MmsPduError> {
    if input.recipients.is_empty() {
        return Err(MmsPduError::MissingField("To"));
    }
    let mut out = Vec::with_capacity(512);
    // 1. X-Mms-Message-Type: m-send-req
    out.push(H_MESSAGE_TYPE);
    out.push(MSG_TYPE_SEND_REQ);
    // 2. X-Mms-Transaction-Id
    out.push(H_TRANSACTION_ID);
    write_text_string(&mut out, &input.transaction_id);
    // 3. X-Mms-MMS-Version: 1.2
    out.push(H_MMS_VERSION);
    out.push(MMS_VERSION_1_2);
    // 4. From: Insert-address-token (carrier fills sender MSISDN)
    out.push(H_FROM);
    out.push(0x01); // value-length = 1
    out.push(0x81); // insert-address-token
    // 5. To: one header per recipient with /TYPE=PLMN for phone numbers
    for rcpt in &input.recipients {
        out.push(H_TO);
        let formatted = if rcpt.contains('@') {
            rcpt.clone()
        } else {
            format!("{}/TYPE=PLMN", clean_mms_address(rcpt))
        };
        write_text_string(&mut out, &formatted);
    }
    // 6. Optional Subject
    if let Some(subj) = &input.subject {
        if !subj.is_empty() {
            out.push(H_SUBJECT);
            write_encoded_utf8_string(&mut out, subj);
        }
    }
    // 7. Message-Class: Personal (0x80)
    out.push(H_MESSAGE_CLASS);
    out.push(0x80);

    // 8. Content-Type: application/vnd.wap.multipart.mixed (broadest carrier compatibility)
    out.push(H_CONTENT_TYPE);
    out.push(CT_MULTIPART_MIXED | 0x80);

    // Build part list (optional UTF-8 text + media parts)
    let mut all_parts: Vec<MmsPart> = Vec::new();
    if let Some(text) = &input.text {
        if !text.is_empty() {
            all_parts.push(MmsPart {
                content_type: "text/plain".into(),
                content_id: Some("text0".into()),
                filename: Some("text0.txt".into()),
                data: text.as_bytes().to_vec(),
            });
        }
    }
    all_parts.extend(input.attachments.iter().cloned());

    write_uintvar(&mut out, all_parts.len() as u64);
    for (idx, part) in all_parts.iter().enumerate() {
        let mut hdr = Vec::with_capacity(64);
        let is_text = part.content_type.eq_ignore_ascii_case("text/plain");
        if is_text {
            // Content-Type: text/plain; charset=utf-8
            let ct_inner = [CT_TEXT_PLAIN | 0x80, PARAM_CHARSET, CHARSET_UTF8_SHORT];
            write_value_length(&mut hdr, ct_inner.len());
            hdr.extend_from_slice(&ct_inner);
        } else if let Some(code) = short_code_for_content_type(&part.content_type) {
            if let Some(fname) = &part.filename {
                let mut ct_inner = Vec::with_capacity(fname.len() + 4);
                ct_inner.push(code | 0x80);
                ct_inner.push(PARAM_NAME_DEPRECATED);
                write_text_string(&mut ct_inner, fname);
                write_value_length(&mut hdr, ct_inner.len());
                hdr.extend_from_slice(&ct_inner);
            } else {
                hdr.push(code | 0x80);
            }
        } else {
            write_text_string(&mut hdr, &part.content_type);
        }

        // Content-ID
        let cid = part
            .content_id
            .clone()
            .unwrap_or_else(|| format!("part{idx}"));
        hdr.push(WSP_CONTENT_ID);
        hdr.push(0x22); // quoted-string quote byte (optional in WSP) or direct text
        // Use clean standard `<cid>` text-string format expected by Android/carriers
        hdr.pop();
        write_text_string(&mut hdr, &format!("<{cid}>"));

        // Content-Location
        if let Some(fname) = &part.filename {
            hdr.push(WSP_CONTENT_LOCATION);
            write_text_string(&mut hdr, fname);
        }

        write_uintvar(&mut out, hdr.len() as u64);
        write_uintvar(&mut out, part.data.len() as u64);
        out.extend_from_slice(&hdr);
        out.extend_from_slice(&part.data);
    }

    Ok(out)
}

/// Encode `M-NotifyResp.ind` (status = Retrieved 0x81) to send after downloading an MMS.
pub fn encode_notify_resp(transaction_id: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(transaction_id.len() + 12);
    out.push(H_MESSAGE_TYPE);
    out.push(MSG_TYPE_NOTIFYRESP_IND);
    out.push(H_TRANSACTION_ID);
    write_text_string(&mut out, transaction_id);
    out.push(H_MMS_VERSION);
    out.push(MMS_VERSION_1_2);
    out.push(H_STATUS);
    out.push(0x81); // Retrieved
    out
}

/// Encode `M-Acknowledge.ind` to confirm MMS receipt.
pub fn encode_acknowledge(transaction_id: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(transaction_id.len() + 10);
    out.push(H_MESSAGE_TYPE);
    out.push(MSG_TYPE_ACKNOWLEDGE_IND);
    out.push(H_TRANSACTION_ID);
    write_text_string(&mut out, transaction_id);
    out.push(H_MMS_VERSION);
    out.push(MMS_VERSION_1_2);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encode_and_decode_group_mms_with_jpeg() {
        let jpeg_stub = vec![0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10, 0x4A, 0x46, 0x49, 0x46];
        let input = MmsSendInput {
            transaction_id: "tx-42".into(),
            recipients: vec!["+15551112222".into(), "+15553334444".into()],
            subject: Some("Trail photos".into()),
            text: Some("Made it to the summit!".into()),
            attachments: vec![MmsPart {
                content_type: "image/jpeg".into(),
                content_id: Some("img0".into()),
                filename: Some("summit.jpg".into()),
                data: jpeg_stub.clone(),
            }],
        };
        let pdu = encode_send_req(&input).unwrap();
        let parsed = decode_retrieve_conf(&pdu).unwrap();
        assert_eq!(parsed.transaction_id.as_deref(), Some("tx-42"));
        assert_eq!(parsed.to, vec!["+15551112222", "+15553334444"]);
        assert_eq!(parsed.subject.as_deref(), Some("Trail photos"));
        assert_eq!(parsed.parts.len(), 2);
        assert_eq!(parsed.parts[0].content_type, "text/plain");
        assert_eq!(
            String::from_utf8_lossy(&parsed.parts[0].data),
            "Made it to the summit!"
        );
        assert_eq!(parsed.parts[1].content_type, "image/jpeg");
        assert_eq!(parsed.parts[1].filename.as_deref(), Some("summit.jpg"));
        assert_eq!(parsed.parts[1].data, jpeg_stub);
    }

    #[test]
    fn decode_wap_notification_ind() {
        let mut pdu = Vec::new();
        pdu.extend_from_slice(&[H_MESSAGE_TYPE, MSG_TYPE_NOTIFICATION_IND]);
        pdu.push(H_TRANSACTION_ID);
        write_text_string(&mut pdu, "abc123");
        pdu.extend_from_slice(&[H_MMS_VERSION, MMS_VERSION_1_2]);
        // From: +15559998888/TYPE=PLMN
        let from_str = "+15559998888/TYPE=PLMN";
        pdu.push(H_FROM);
        write_value_length(&mut pdu, 1 + from_str.len() + 1);
        pdu.push(0x80);
        write_text_string(&mut pdu, from_str);
        // Message-Size: 65536 (0x010000)
        pdu.extend_from_slice(&[H_MESSAGE_SIZE, 3, 0x01, 0x00, 0x00]);
        // Content-Location
        pdu.push(H_CONTENT_LOCATION);
        write_text_string(&mut pdu, "http://mms.carrier.example/m/abc123");

        let notif = decode_notification_ind(&pdu).unwrap();
        assert_eq!(notif.transaction_id, "abc123");
        assert_eq!(notif.from.as_deref(), Some("+15559998888"));
        assert_eq!(notif.message_size, 65536);
        assert_eq!(
            notif.content_location,
            "http://mms.carrier.example/m/abc123"
        );
    }

    #[test]
    fn encode_acks() {
        let resp = encode_notify_resp("tx-9");
        assert_eq!(resp[0], H_MESSAGE_TYPE);
        assert_eq!(resp[1], MSG_TYPE_NOTIFYRESP_IND);
        let ack = encode_acknowledge("tx-9");
        assert_eq!(ack[0], H_MESSAGE_TYPE);
        assert_eq!(ack[1], MSG_TYPE_ACKNOWLEDGE_IND);
    }
}
