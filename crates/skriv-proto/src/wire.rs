//! Length-prefixed postcard framing over QUIC streams + PairingTicket encoding.

use anyhow::{Context, Result, anyhow, bail};
use data_encoding::BASE32_NOPAD;
use iroh::EndpointAddr;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

const TICKET_PREFIX: &str = "skriv-pair:";

/// Compact pairing ticket shown on the Kompakt and pasted/scanned on Desktop.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairingTicket {
    pub version: u8,
    pub addr: EndpointAddr,
    pub secret: [u8; 16],
}

impl PairingTicket {
    pub fn new(addr: EndpointAddr, secret: [u8; 16]) -> Self {
        Self {
            version: 1,
            addr,
            secret,
        }
    }

    pub fn encode(&self) -> Result<String> {
        let bytes = postcard::to_stdvec(self).context("encode pairing ticket")?;
        let encoded = BASE32_NOPAD.encode(&bytes).to_ascii_lowercase();
        Ok(format!("{TICKET_PREFIX}{encoded}"))
    }

    pub fn decode(input: &str) -> Result<Self> {
        let trimmed = input.trim();
        let body = trimmed
            .strip_prefix(TICKET_PREFIX)
            .ok_or_else(|| anyhow!("ticket must start with '{TICKET_PREFIX}'"))?;
        let cleaned: String = body
            .chars()
            .filter(|c| !c.is_whitespace() && *c != '-')
            .map(|c| c.to_ascii_uppercase())
            .collect();
        let bytes = BASE32_NOPAD
            .decode(cleaned.as_bytes())
            .context("invalid base32 in pairing ticket")?;
        let ticket: Self =
            postcard::from_bytes(&bytes).context("invalid pairing ticket payload")?;
        if ticket.version != 1 {
            bail!("unsupported pairing ticket version {}", ticket.version);
        }
        Ok(ticket)
    }
}

/// Write a `[u32 big-endian length][postcard payload]` frame.
pub async fn write_frame<W, T>(writer: &mut W, value: &T, max_bytes: usize) -> Result<()>
where
    W: AsyncWrite + Unpin,
    T: Serialize,
{
    let bytes = postcard::to_stdvec(value).context("serialize frame")?;
    if bytes.len() > max_bytes {
        bail!("frame too large: {} > {}", bytes.len(), max_bytes);
    }
    let len = (bytes.len() as u32).to_be_bytes();
    writer.write_all(&len).await.context("write frame length")?;
    writer
        .write_all(&bytes)
        .await
        .context("write frame payload")?;
    Ok(())
}

/// Read a `[u32 big-endian length][postcard payload]` frame.
/// Returns `Ok(None)` on clean EOF before the 4-byte length prefix.
pub async fn read_frame<R, T>(reader: &mut R, max_bytes: usize) -> Result<Option<T>>
where
    R: AsyncRead + Unpin,
    T: DeserializeOwned,
{
    let mut len_buf = [0u8; 4];
    let mut read = 0usize;
    while read < 4 {
        let n = reader
            .read(&mut len_buf[read..])
            .await
            .context("read frame length")?;
        if n == 0 {
            if read == 0 {
                return Ok(None);
            }
            bail!("unexpected EOF inside frame length");
        }
        read += n;
    }
    let len = u32::from_be_bytes(len_buf) as usize;
    if len == 0 || len > max_bytes {
        bail!("invalid frame length: {len} (max {max_bytes})");
    }
    let mut buf = vec![0u8; len];
    reader
        .read_exact(&mut buf)
        .await
        .context("read frame payload")?;
    let val = postcard::from_bytes(&buf).context("deserialize frame payload")?;
    Ok(Some(val))
}

#[cfg(test)]
mod tests {
    use super::*;
    use iroh::SecretKey;

    #[test]
    fn pairing_ticket_roundtrip_with_whitespace() {
        let sk = SecretKey::generate();
        let addr = EndpointAddr::from(sk.public());
        let secret = [0xAB; 16];
        let ticket = PairingTicket::new(addr.clone(), secret);
        let s = ticket.encode().unwrap();
        assert!(s.starts_with("skriv-pair:"));
        // Allow formatting with dashes/spaces for easy manual entry
        let spaced = format!("skriv-pair: {} ", &s["skriv-pair:".len()..]);
        let decoded = PairingTicket::decode(&spaced).unwrap();
        assert_eq!(decoded.addr.id, addr.id);
        assert_eq!(decoded.secret, secret);
    }

    #[tokio::test]
    async fn frame_roundtrip() {
        let req = crate::ClientRequest::SendSms {
            client_msg_id: "c1".into(),
            recipients: vec!["+15551234567".into()],
            body: "hello kompakt".into(),
            subscription_id: -1,
        };
        let mut buf = Vec::new();
        write_frame(&mut buf, &req, crate::MAX_RPC_FRAME_BYTES)
            .await
            .unwrap();
        let mut slice = buf.as_slice();
        let got: Option<crate::ClientRequest> =
            read_frame(&mut slice, crate::MAX_RPC_FRAME_BYTES)
                .await
                .unwrap();
        assert_eq!(got, Some(req));
        let eof: Option<crate::ClientRequest> =
            read_frame(&mut slice, crate::MAX_RPC_FRAME_BYTES)
                .await
                .unwrap();
        assert_eq!(eof, None);
    }
}
