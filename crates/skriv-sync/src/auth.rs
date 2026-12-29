//! Iroh 1.7 `EndpointHooks` peer allowlist + one-time pairing window state.

use std::collections::HashSet;
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use iroh::EndpointId;
use iroh::endpoint::{AfterHandshakeOutcome, Connection, EndpointHooks};
use skriv_proto::{PAIR_ALPN, POST_ALPN, REVERSE_PAIR_ALPN};
use subtle::ConstantTimeEq;

#[derive(Debug, Clone)]
struct ActivePairing {
    secret: [u8; 16],
    expires_at: Instant,
}

#[derive(Debug, Default)]
pub struct AuthState {
    allowed: RwLock<HashSet<EndpointId>>,
    pairing: Mutex<Option<ActivePairing>>,
}

impl AuthState {
    pub fn new(initial: impl IntoIterator<Item = EndpointId>) -> Arc<Self> {
        Arc::new(Self {
            allowed: RwLock::new(initial.into_iter().collect()),
            pairing: Mutex::new(None),
        })
    }

    pub fn allow(&self, id: EndpointId) {
        self.allowed.write().unwrap().insert(id);
    }

    pub fn revoke(&self, id: &EndpointId) -> bool {
        self.allowed.write().unwrap().remove(id)
    }

    pub fn is_allowed(&self, id: &EndpointId) -> bool {
        self.allowed.read().unwrap().contains(id)
    }

    pub fn open_pairing(&self, secret: [u8; 16], ttl: Duration) {
        let mut guard = self.pairing.lock().unwrap();
        *guard = Some(ActivePairing {
            secret,
            expires_at: Instant::now() + ttl,
        });
    }

    pub fn cancel_pairing(&self) {
        *self.pairing.lock().unwrap() = None;
    }

    pub fn is_pairing_open(&self) -> bool {
        let mut guard = self.pairing.lock().unwrap();
        if let Some(p) = &*guard {
            if Instant::now() <= p.expires_at {
                return true;
            }
            *guard = None;
        }
        false
    }

    /// Constant-time check & consume of the active one-time pairing secret.
    pub fn verify_and_consume_pairing(&self, provided: &[u8; 16]) -> bool {
        let mut guard = self.pairing.lock().unwrap();
        let Some(active) = guard.as_ref() else {
            return false;
        };
        if Instant::now() > active.expires_at {
            *guard = None;
            return false;
        }
        let ok = bool::from(active.secret.ct_eq(provided));
        if ok {
            *guard = None;
        }
        ok
    }
}

#[derive(Debug, Clone)]
pub struct PostAuthHook {
    state: Arc<AuthState>,
}

impl PostAuthHook {
    pub fn new(state: Arc<AuthState>) -> Self {
        Self { state }
    }
}

impl EndpointHooks for PostAuthHook {
    async fn after_handshake<'a>(&'a self, conn: &'a Connection) -> AfterHandshakeOutcome {
        let alpn = conn.alpn();
        if alpn == PAIR_ALPN {
            if self.state.is_pairing_open() {
                AfterHandshakeOutcome::Accept
            } else {
                AfterHandshakeOutcome::Reject {
                    error_code: 403u32.into(),
                    reason: b"pairing window closed".to_vec(),
                }
            }
        } else if alpn == REVERSE_PAIR_ALPN {
            // Outbound reverse-pairing dialed by the phone after scanning a desktop QR code.
            // The phone's Router does not accept REVERSE_PAIR_ALPN inbound.
            AfterHandshakeOutcome::Accept
        } else if alpn == POST_ALPN {
            if self.state.is_allowed(&conn.remote_id()) {
                AfterHandshakeOutcome::Accept
            } else {
                AfterHandshakeOutcome::Reject {
                    error_code: 403u32.into(),
                    reason: b"peer not paired".to_vec(),
                }
            }
        } else {
            AfterHandshakeOutcome::Reject {
                error_code: 404u32.into(),
                reason: b"unknown alpn".to_vec(),
            }
        }
    }
}
