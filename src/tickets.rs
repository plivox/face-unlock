//! Session tickets: a one-time permission for one `/v1/live` session, signed by
//! the calling application with a secret it shares with the service
//! (`FACE_UNLOCK_TICKET_SECRET`).
//!
//! Format: `ft1.<payload>.<mac>`, in base64url without padding, where `mac` is
//! HMAC-SHA256 of `ft1.<payload>` with the secret. The payload is JSON:
//!
//! ```json
//! {"jti":"…","mode":"enroll","site":"hq","person_id":"e1042","name":"Ada","exp":1767225600}
//! ```
//!
//! The browser carries the ticket but cannot make or change one. The service
//! checks the signature and `exp`, then accepts each `jti` only once; the
//! assertion of an identification carries the `jti` back as `ticket`, so the
//! application knows the assertion answers its own request (docs/tickets.md).

use std::{
    collections::HashMap,
    sync::Mutex,
    time::{SystemTime, UNIX_EPOCH},
};

use anyhow::{Result, bail};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use sha2::Sha256;

pub const PREFIX: &str = "ft1";
/// Longest lifetime accepted for a ticket: it also bounds how long a used
/// `jti` must be remembered.
pub const MAX_TTL_S: u64 = 600;
/// Shortest secret accepted, in bytes.
pub const MIN_SECRET_LEN: usize = 32;

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum TicketMode {
    Identify,
    Enroll,
}

impl TicketMode {
    pub fn as_str(self) -> &'static str {
        match self {
            TicketMode::Identify => "identify",
            TicketMode::Enroll => "enroll",
        }
    }
}

/// What a ticket allows. `person_id` and `name` are required to enrol and
/// not allowed to identify.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Ticket {
    pub jti: String,
    pub mode: TicketMode,
    pub site: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub person_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Expiry, in Unix seconds.
    pub exp: u64,
}

impl Ticket {
    /// Checks the fields, whatever the signature: returns the faulty field.
    pub fn check(&self) -> Result<(), &'static str> {
        let token_like = |s: &str| {
            !s.is_empty() && s.len() <= 128 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        };
        if !token_like(&self.jti) {
            return Err("jti");
        }
        if self.site.trim().is_empty() || self.site.len() > 128 {
            return Err("site");
        }
        match self.mode {
            TicketMode::Enroll => {
                if !self.person_id.as_deref().is_some_and(crate::gallery::valid_id) {
                    return Err("person_id");
                }
                if !self.name.as_deref().is_some_and(|n| !n.trim().is_empty() && n.len() <= 200) {
                    return Err("name");
                }
            }
            TicketMode::Identify => {
                if self.person_id.is_some() {
                    return Err("person_id");
                }
                if self.name.is_some() {
                    return Err("name");
                }
            }
        }
        Ok(())
    }
}

/// Why a ticket is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TicketError {
    /// Not a ticket, or a field is wrong.
    Malformed,
    /// The signature does not match: another secret, or a changed ticket.
    BadSignature,
    Expired,
    /// `exp` is further away than `MAX_TTL_S`.
    TooLong,
    AlreadyUsed,
}

impl TicketError {
    /// Code sent to the client.
    pub fn code(self) -> &'static str {
        match self {
            TicketError::Expired => "ticket_expired",
            TicketError::AlreadyUsed => "ticket_already_used",
            TicketError::Malformed | TicketError::BadSignature | TicketError::TooLong => "invalid_ticket",
        }
    }

    /// Security counter (`/metrics`).
    pub fn metric(self) -> &'static str {
        match self {
            TicketError::Malformed => "ticket_malformed",
            TicketError::BadSignature => "ticket_bad_signature",
            TicketError::Expired => "ticket_expired",
            TicketError::TooLong => "ticket_too_long",
            TicketError::AlreadyUsed => "ticket_replayed",
        }
    }
}

pub struct Tickets {
    key: Vec<u8>,
    /// `jti` already accepted, with their expiry: forgotten once expired.
    used: Mutex<HashMap<String, u64>>,
}

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

impl Tickets {
    pub fn new(secret: &[u8]) -> Result<Self> {
        if secret.len() < MIN_SECRET_LEN {
            bail!("FACE_UNLOCK_TICKET_SECRET : au moins {MIN_SECRET_LEN} octets attendus");
        }
        Ok(Self { key: secret.to_vec(), used: Mutex::new(HashMap::new()) })
    }

    /// From `FACE_UNLOCK_TICKET_SECRET`; `None` when it is absent or empty.
    pub fn from_env() -> Result<Option<Self>> {
        match std::env::var("FACE_UNLOCK_TICKET_SECRET") {
            Ok(s) if !s.is_empty() => Self::new(s.as_bytes()).map(Some),
            _ => Ok(None),
        }
    }

    fn mac(&self) -> Hmac<Sha256> {
        Hmac::<Sha256>::new_from_slice(&self.key).expect("HMAC takes any key length")
    }

    /// Signs a ticket (the admin API, tests). The caller checks the fields first.
    pub fn issue(&self, ticket: &Ticket) -> String {
        let payload = URL_SAFE_NO_PAD.encode(serde_json::to_vec(ticket).expect("JSON"));
        let signed = format!("{PREFIX}.{payload}");
        let mut mac = self.mac();
        mac.update(signed.as_bytes());
        format!("{signed}.{}", URL_SAFE_NO_PAD.encode(mac.finalize().into_bytes()))
    }

    /// Checks the signature, the fields and the expiry, without using the ticket.
    pub fn verify(&self, token: &str, now: u64) -> Result<Ticket, TicketError> {
        let (signed, sig) = token.rsplit_once('.').ok_or(TicketError::Malformed)?;
        let (prefix, payload) = signed.split_once('.').ok_or(TicketError::Malformed)?;
        if prefix != PREFIX {
            return Err(TicketError::Malformed);
        }
        let sig = URL_SAFE_NO_PAD.decode(sig).map_err(|_| TicketError::Malformed)?;
        let mut mac = self.mac();
        mac.update(signed.as_bytes());
        // Constant-time comparison.
        mac.verify_slice(&sig).map_err(|_| TicketError::BadSignature)?;
        let bytes = URL_SAFE_NO_PAD.decode(payload).map_err(|_| TicketError::Malformed)?;
        let ticket: Ticket = serde_json::from_slice(&bytes).map_err(|_| TicketError::Malformed)?;
        ticket.check().map_err(|_| TicketError::Malformed)?;
        if ticket.exp <= now {
            return Err(TicketError::Expired);
        }
        if ticket.exp > now + MAX_TTL_S {
            return Err(TicketError::TooLong);
        }
        Ok(ticket)
    }

    /// Checks the ticket and uses it: the same `jti` is refused afterwards.
    pub fn redeem(&self, token: &str, now: u64) -> Result<Ticket, TicketError> {
        let ticket = self.verify(token, now)?;
        let mut used = self.used.lock().expect("tickets");
        used.retain(|_, exp| *exp > now);
        if used.contains_key(&ticket.jti) {
            return Err(TicketError::AlreadyUsed);
        }
        used.insert(ticket.jti.clone(), ticket.exp);
        Ok(ticket)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECRET: &[u8] = b"0123456789abcdef0123456789abcdef";

    fn enroll(jti: &str, exp: u64) -> Ticket {
        Ticket {
            jti: jti.into(),
            mode: TicketMode::Enroll,
            site: "hq".into(),
            person_id: Some("e1042".into()),
            name: Some("Ada".into()),
            exp,
        }
    }

    #[test]
    fn a_ticket_is_accepted_once() {
        let t = Tickets::new(SECRET).unwrap();
        let token = t.issue(&enroll("a1", 1_000 + 120));
        assert_eq!(t.redeem(&token, 1_000), Ok(enroll("a1", 1_120)));
        assert_eq!(t.redeem(&token, 1_001), Err(TicketError::AlreadyUsed));
    }

    #[test]
    fn a_changed_or_foreign_ticket_is_refused() {
        let t = Tickets::new(SECRET).unwrap();
        let token = t.issue(&enroll("a1", 1_120));
        // Another person, same signature.
        let (signed, sig) = token.rsplit_once('.').unwrap();
        let mut other = enroll("a1", 1_120);
        other.person_id = Some("e0001".into());
        let payload = URL_SAFE_NO_PAD.encode(serde_json::to_vec(&other).unwrap());
        assert!(signed.starts_with("ft1."));
        assert_eq!(t.verify(&format!("ft1.{payload}.{sig}"), 1_000), Err(TicketError::BadSignature));
        // Another secret.
        let foreign = Tickets::new(b"another secret of at least 32 bytes").unwrap().issue(&enroll("a1", 1_120));
        assert_eq!(t.verify(&foreign, 1_000), Err(TicketError::BadSignature));
        assert_eq!(t.verify("face1.abc.def", 1_000), Err(TicketError::Malformed));
        assert_eq!(t.verify("nonsense", 1_000), Err(TicketError::Malformed));
    }

    #[test]
    fn expiry_and_lifetime_are_checked() {
        let t = Tickets::new(SECRET).unwrap();
        assert_eq!(t.verify(&t.issue(&enroll("a", 1_000)), 1_000), Err(TicketError::Expired));
        assert_eq!(t.verify(&t.issue(&enroll("b", 1_000 + MAX_TTL_S + 1)), 1_000), Err(TicketError::TooLong));
        assert!(t.verify(&t.issue(&enroll("c", 1_000 + MAX_TTL_S)), 1_000).is_ok());
    }

    #[test]
    fn the_fields_depend_on_the_mode() {
        let mut e = enroll("a", 9);
        assert_eq!(e.check(), Ok(()));
        e.person_id = Some("with space".into());
        assert_eq!(e.check(), Err("person_id"));
        e.person_id = Some("e1".into());
        e.name = Some("  ".into());
        assert_eq!(e.check(), Err("name"));
        let mut i = Ticket { mode: TicketMode::Identify, person_id: None, name: None, ..enroll("a", 9) };
        assert_eq!(i.check(), Ok(()));
        i.person_id = Some("e1".into());
        assert_eq!(i.check(), Err("person_id"));
        // A signed ticket with a wrong field is refused as malformed.
        let t = Tickets::new(SECRET).unwrap();
        assert_eq!(t.verify(&t.issue(&i), 1), Err(TicketError::Malformed));
    }

    #[test]
    fn used_tickets_are_forgotten_once_expired() {
        let t = Tickets::new(SECRET).unwrap();
        t.redeem(&t.issue(&enroll("old", 1_100)), 1_000).unwrap();
        t.redeem(&t.issue(&enroll("new", 1_300)), 1_200).unwrap();
        assert_eq!(t.used.lock().unwrap().len(), 1);
    }

    #[test]
    fn a_short_secret_is_refused() {
        assert!(Tickets::new(b"short").is_err());
    }
}
