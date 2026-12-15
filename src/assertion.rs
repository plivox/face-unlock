//! Signed assertion issued after a successful recognition.
//!
//! Format: `face1.<payload>.<signature>`, in base64url without padding.
//! The Ed25519 signature covers `face1.<payload>`. The application
//! server verifies it with the public key (`GET /v1/keys`), checks
//! `exp`, `aud`, `site`, `device` and accepts each `jti` only once
//! (docs/assertions.md).

use anyhow::{Context, Result, bail};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use ed25519_dalek::{Signature, Signer as _, SigningKey, Verifier as _, VerifyingKey};
use rand::RngCore;
use serde_json::Value;
use sha2::{Digest, Sha256};

pub const PREFIX: &str = "face1";

pub struct Signer {
    key: SigningKey,
    pub key_id: String,
}

impl Signer {
    pub fn from_seed(seed: [u8; 32]) -> Self {
        let key = SigningKey::from_bytes(&seed);
        let digest = Sha256::digest(key.verifying_key().as_bytes());
        let key_id = digest.iter().take(4).map(|b| format!("{b:02x}")).collect();
        Self { key, key_id }
    }

    /// Key taken from FACE_UNLOCK_SIGNING_KEY (32 bytes in base64url), otherwise a random
    /// key, valid until restart.
    pub fn from_env() -> Result<(Self, bool)> {
        match std::env::var("FACE_UNLOCK_SIGNING_KEY") {
            Ok(v) => {
                let bytes = URL_SAFE_NO_PAD.decode(v.trim()).context("FACE_UNLOCK_SIGNING_KEY: base64url expected")?;
                let seed: [u8; 32] = bytes.try_into().map_err(|_| anyhow::anyhow!("FACE_UNLOCK_SIGNING_KEY: 32 bytes expected"))?;
                Ok((Self::from_seed(seed), true))
            }
            Err(_) => {
                let mut seed = [0u8; 32];
                rand::rng().fill_bytes(&mut seed);
                Ok((Self::from_seed(seed), false))
            }
        }
    }

    pub fn public_key(&self) -> String {
        URL_SAFE_NO_PAD.encode(self.key.verifying_key().as_bytes())
    }

    pub fn sign(&self, claims: &Value) -> String {
        let payload = URL_SAFE_NO_PAD.encode(serde_json::to_vec(claims).expect("JSON"));
        let signed = format!("{PREFIX}.{payload}");
        let sig = self.key.sign(signed.as_bytes());
        format!("{signed}.{}", URL_SAFE_NO_PAD.encode(sig.to_bytes()))
    }
}

/// Verifies the signature and returns the payload (without checking `exp`).
pub fn verify(token: &str, public_key: &str) -> Result<Value> {
    let (signed, sig) = token.rsplit_once('.').context("format")?;
    let (prefix, payload) = signed.split_once('.').context("format")?;
    if prefix != PREFIX {
        bail!("unknown prefix");
    }
    let pk: [u8; 32] = URL_SAFE_NO_PAD.decode(public_key)?.try_into().map_err(|_| anyhow::anyhow!("key length"))?;
    let sig: [u8; 64] = URL_SAFE_NO_PAD.decode(sig)?.try_into().map_err(|_| anyhow::anyhow!("signature"))?;
    VerifyingKey::from_bytes(&pk)?.verify(signed.as_bytes(), &Signature::from_bytes(&sig))?;
    Ok(serde_json::from_slice(&URL_SAFE_NO_PAD.decode(payload)?)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sign_and_verify() {
        let s = Signer::from_seed([7; 32]);
        let token = s.sign(&serde_json::json!({"sub": "p001", "exp": 1}));
        assert_eq!(verify(&token, &s.public_key()).unwrap()["sub"], "p001");

        // Modified payload: refused.
        let (_, rest) = token.split_once('.').unwrap();
        let (_, sig) = rest.rsplit_once('.').unwrap();
        let forged = format!("{PREFIX}.{}.{sig}", URL_SAFE_NO_PAD.encode(br#"{"sub":"p002","exp":1}"#));
        assert!(verify(&forged, &s.public_key()).is_err());

        // Another key: refused.
        assert!(verify(&token, &Signer::from_seed([8; 32]).public_key()).is_err());
    }
}
