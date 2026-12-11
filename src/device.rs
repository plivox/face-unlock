//! Device proof: the browser keeps a **non-exportable** ECDSA P-256 key
//! (WebCrypto, in IndexedDB). The script itself cannot read it, only use
//! it to sign. At each session, the service sends a random number; the
//! browser signs it. Copying a device's identifier is therefore not enough:
//! the device itself is needed.
//!
//! WebCrypto formats: `raw` public key (uncompressed SEC1 point, 65
//! bytes) and IEEE P1363 signature (r ‖ s, 64 bytes), in base64url without
//! padding. The signed message is `face1-device|<site>|<random number>`.

use anyhow::{Context, Result, bail};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD as B64};
use p256::ecdsa::{Signature, VerifyingKey, signature::Verifier};
use sha2::{Digest, Sha256};

/// The message the browser signs for a session.
pub fn message(site: &str, nonce: &str) -> String {
    format!("face1-device|{site}|{nonce}")
}

/// Stable identifier of a public key: `k-` and 12 hex digits of its SHA-256 digest.
pub fn key_id(public_key: &[u8]) -> String {
    let h = Sha256::digest(public_key);
    format!("k-{}", h.iter().take(6).map(|b| format!("{b:02x}")).collect::<String>())
}

/// Verifies the signature of `message` by the key `public_key`; returns the key identifier.
pub fn verify(public_key: &str, message: &str, signature: &str) -> Result<String> {
    let pk = B64.decode(public_key).context("clé publique illisible")?;
    if pk.len() != 65 || pk[0] != 0x04 {
        bail!("clé publique P-256 non compressée attendue (65 octets)");
    }
    let key = VerifyingKey::from_sec1_bytes(&pk).context("clé publique invalide")?;
    let sig = Signature::from_slice(&B64.decode(signature).context("signature illisible")?).context("signature invalide")?;
    key.verify(message.as_bytes(), &sig).context("signature fausse")?;
    Ok(key_id(&pk))
}

#[cfg(test)]
mod tests {
    use p256::ecdsa::{SigningKey, signature::Signer};

    use super::*;

    fn device(seed: u8) -> (SigningKey, String) {
        let sk = SigningKey::from_slice(&[seed; 32]).unwrap();
        let pk = sk.verifying_key().to_sec1_point(false);
        (sk, B64.encode(pk.as_bytes()))
    }

    fn sign(sk: &SigningKey, msg: &str) -> String {
        let sig: Signature = sk.sign(msg.as_bytes());
        B64.encode(sig.to_bytes())
    }

    #[test]
    fn a_device_proves_its_key_and_nobody_else_can() {
        let (sk, pk) = device(7);
        let msg = message("demo", "a1b2c3");
        let id = verify(&pk, &msg, &sign(&sk, &msg)).unwrap();
        assert!(id.starts_with("k-") && id.len() == 14, "{id}");
        // Same key, another session: same identifier.
        let msg2 = message("demo", "d4e5f6");
        assert_eq!(verify(&pk, &msg2, &sign(&sk, &msg2)).unwrap(), id);
        // Replaying the old signature on a new random number: refused.
        assert!(verify(&pk, &msg2, &sign(&sk, &msg)).is_err());
        // Claiming another device's key without holding its private key: refused.
        let (thief, _) = device(9);
        assert!(verify(&pk, &msg, &sign(&thief, &msg)).is_err());
        // Malformed key.
        assert!(verify("AAAA", &msg, &sign(&sk, &msg)).is_err());
    }
}
