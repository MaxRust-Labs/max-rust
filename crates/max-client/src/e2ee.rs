use std::collections::HashMap;
use std::sync::RwLock;

use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{ChaCha20Poly1305, Nonce};
use hkdf::Hkdf;
use rand_core::{OsRng, RngCore};
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use x25519_dalek::{PublicKey, StaticSecret};

use crate::error::ClientError;
#[cfg(feature = "sqlite")]
use crate::store::SqliteStore;
#[cfg(feature = "sqlite")]
use max_core::{Clock, SystemClock};

pub const E2EE_WIRE_PREFIX: &str = "MAXE2EE1:";
const HKDF_INFO: &[u8] = b"max-rust-e2ee-v1";

/// Versioned E2EE envelope serialized over standard MAX text messages.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct E2eeEnvelope {
    pub v: u8,
    pub sender_id: i64,
    pub sender_pub: Vec<u8>,
    pub nonce: Vec<u8>,
    pub ciphertext: Vec<u8>,
}

impl E2eeEnvelope {
    pub fn to_wire_string(&self) -> Result<String, ClientError> {
        let json = serde_json::to_vec(self)
            .map_err(|e| ClientError::InvalidArgument(format!("E2EE serialize error: {e}")))?;
        Ok(format!("{E2EE_WIRE_PREFIX}{}", encode_hex(&json)))
    }

    pub fn from_wire_string(wire: &str) -> Result<Self, ClientError> {
        let hex_part = wire.strip_prefix(E2EE_WIRE_PREFIX).ok_or_else(|| {
            ClientError::InvalidArgument("not a MAXE2EE1 message envelope".to_owned())
        })?;
        let json = decode_hex(hex_part)?;
        let env: Self = serde_json::from_slice(&json)
            .map_err(|e| ClientError::InvalidArgument(format!("E2EE parse error: {e}")))?;
        if env.v != 1 || env.sender_pub.len() != 32 || env.nonce.len() != 12 {
            return Err(ClientError::InvalidArgument(
                "invalid E2EE envelope version or key/nonce length".to_owned(),
            ));
        }
        Ok(env)
    }

    pub fn is_e2ee_message(text: &str) -> bool {
        text.starts_with(E2EE_WIRE_PREFIX)
    }
}

/// Custom client-side End-to-End Encryption manager (`X25519` + `HKDF-SHA256` + `ChaCha20-Poly1305`).
pub struct E2eeManager {
    my_id: i64,
    secret: StaticSecret,
    public: PublicKey,
    peer_keys: RwLock<HashMap<i64, [u8; 32]>>,
}

impl E2eeManager {
    pub fn generate(my_id: i64) -> Self {
        let secret = StaticSecret::random_from_rng(OsRng);
        let public = PublicKey::from(&secret);
        Self {
            my_id,
            secret,
            public,
            peer_keys: RwLock::new(HashMap::new()),
        }
    }

    pub fn from_secret_bytes(my_id: i64, secret_bytes: [u8; 32]) -> Self {
        let secret = StaticSecret::from(secret_bytes);
        let public = PublicKey::from(&secret);
        Self {
            my_id,
            secret,
            public,
            peer_keys: RwLock::new(HashMap::new()),
        }
    }

    pub fn my_id(&self) -> i64 {
        self.my_id
    }

    pub fn public_key_bytes(&self) -> [u8; 32] {
        self.public.to_bytes()
    }

    pub fn secret_key_bytes(&self) -> [u8; 32] {
        self.secret.to_bytes()
    }

    pub fn public_key_hex(&self) -> String {
        encode_hex(&self.public.to_bytes())
    }

    pub fn register_peer_key(&self, peer_id: i64, pub_bytes: [u8; 32]) {
        self.peer_keys.write().unwrap().insert(peer_id, pub_bytes);
    }

    pub fn peer_key(&self, peer_id: i64) -> Option<[u8; 32]> {
        self.peer_keys.read().unwrap().get(&peer_id).copied()
    }

    fn derive_cipher(
        &self,
        peer_pub_bytes: [u8; 32],
        chat_id: i64,
    ) -> Result<ChaCha20Poly1305, ClientError> {
        let peer_pub = PublicKey::from(peer_pub_bytes);
        let shared = self.secret.diffie_hellman(&peer_pub);
        let hk = Hkdf::<Sha256>::new(Some(&chat_id.to_be_bytes()), shared.as_bytes());
        let mut okm = [0u8; 32];
        hk.expand(HKDF_INFO, &mut okm)
            .map_err(|e| ClientError::InvalidArgument(format!("HKDF expand failed: {e}")))?;
        Ok(ChaCha20Poly1305::new((&okm).into()))
    }

    /// Encrypt `plaintext` for `peer_id` inside `chat_id` into a wire-ready `MAXE2EE1:` string.
    pub fn encrypt_for_peer(
        &self,
        peer_id: i64,
        chat_id: i64,
        plaintext: &[u8],
    ) -> Result<String, ClientError> {
        let peer_pub = self.peer_key(peer_id).ok_or_else(|| {
            ClientError::InvalidArgument(format!("missing E2EE public key for peer {peer_id}"))
        })?;
        let cipher = self.derive_cipher(peer_pub, chat_id)?;

        let mut nonce_bytes = [0u8; 12];
        OsRng.fill_bytes(&mut nonce_bytes);
        let nonce = Nonce::from_slice(&nonce_bytes);
        let aad = build_aad(self.my_id, peer_id, chat_id);

        let ciphertext = cipher
            .encrypt(
                nonce,
                Payload {
                    msg: plaintext,
                    aad: &aad,
                },
            )
            .map_err(|e| ClientError::InvalidArgument(format!("E2EE encrypt failed: {e}")))?;

        let env = E2eeEnvelope {
            v: 1,
            sender_id: self.my_id,
            sender_pub: self.public.to_bytes().to_vec(),
            nonce: nonce_bytes.to_vec(),
            ciphertext,
        };
        env.to_wire_string()
    }

    /// Decrypt an incoming `MAXE2EE1:` envelope received in `chat_id`.
    pub fn decrypt_in_chat(&self, chat_id: i64, wire: &str) -> Result<(i64, Vec<u8>), ClientError> {
        let env = E2eeEnvelope::from_wire_string(wire)?;
        let mut sender_pub = [0u8; 32];
        sender_pub.copy_from_slice(&env.sender_pub);

        // If we already pinned a key for this sender, enforce key consistency.
        if let Some(known) = self.peer_key(env.sender_id) {
            if known != sender_pub {
                return Err(ClientError::InvalidArgument(format!(
                    "E2EE sender public key mismatch for user {}",
                    env.sender_id
                )));
            }
        }

        let cipher = self.derive_cipher(sender_pub, chat_id)?;
        let nonce = Nonce::from_slice(&env.nonce);
        let aad = build_aad(env.sender_id, self.my_id, chat_id);
        let plaintext = cipher
            .decrypt(
                nonce,
                Payload {
                    msg: &env.ciphertext,
                    aad: &aad,
                },
            )
            .map_err(|_| {
                ClientError::InvalidArgument("E2EE decryption/authentication failed".to_owned())
            })?;

        Ok((env.sender_id, plaintext))
    }

    #[cfg(feature = "sqlite")]
    pub async fn load_or_init_sqlite(my_id: i64, store: &SqliteStore) -> Result<Self, ClientError> {
        if let Some((priv_bytes, _pub_bytes)) = store.load_e2ee_identity().await? {
            if priv_bytes.len() == 32 {
                let mut arr = [0u8; 32];
                arr.copy_from_slice(&priv_bytes);
                return Ok(Self::from_secret_bytes(my_id, arr));
            }
        }
        let mgr = Self::generate(my_id);
        store
            .save_e2ee_identity(
                &mgr.secret_key_bytes(),
                &mgr.public_key_bytes(),
                SystemClock.now_millis(),
            )
            .await?;
        Ok(mgr)
    }

    #[cfg(feature = "sqlite")]
    pub async fn save_peer_key_sqlite(
        &self,
        peer_id: i64,
        pub_bytes: [u8; 32],
        store: &SqliteStore,
    ) -> Result<(), ClientError> {
        self.register_peer_key(peer_id, pub_bytes);
        store
            .save_e2ee_peer_key(peer_id, &pub_bytes, None, SystemClock.now_millis())
            .await?;
        Ok(())
    }

    #[cfg(feature = "sqlite")]
    pub async fn load_peer_key_sqlite(
        &self,
        peer_id: i64,
        store: &SqliteStore,
    ) -> Result<bool, ClientError> {
        if let Some((pub_bytes, _)) = store.load_e2ee_peer_key(peer_id).await? {
            if pub_bytes.len() == 32 {
                let mut arr = [0u8; 32];
                arr.copy_from_slice(&pub_bytes);
                self.register_peer_key(peer_id, arr);
                return Ok(true);
            }
        }
        Ok(false)
    }
}

fn build_aad(sender_id: i64, recipient_id: i64, chat_id: i64) -> [u8; 24] {
    let mut aad = [0u8; 24];
    aad[0..8].copy_from_slice(&sender_id.to_be_bytes());
    aad[8..16].copy_from_slice(&recipient_id.to_be_bytes());
    aad[16..24].copy_from_slice(&chat_id.to_be_bytes());
    aad
}

fn encode_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0F) as usize] as char);
    }
    out
}

fn decode_hex(s: &str) -> Result<Vec<u8>, ClientError> {
    if !s.len().is_multiple_of(2) {
        return Err(ClientError::InvalidArgument("odd hex length".to_owned()));
    }
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len() / 2);
    for &pair in bytes.as_chunks::<2>().0 {
        let hi = hex_nibble(pair[0])?;
        let lo = hex_nibble(pair[1])?;
        out.push((hi << 4) | lo);
    }
    Ok(out)
}

fn hex_nibble(b: u8) -> Result<u8, ClientError> {
    match b {
        b'0'..=b'9' => Ok(b - b'0'),
        b'a'..=b'f' => Ok(b - b'a' + 10),
        b'A'..=b'F' => Ok(b - b'A' + 10),
        _ => Err(ClientError::InvalidArgument("invalid hex digit".to_owned())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn e2ee_x25519_aead_roundtrip_and_tamper_detection() {
        let alice = E2eeManager::generate(100);
        let bob = E2eeManager::generate(200);

        alice.register_peer_key(200, bob.public_key_bytes());
        bob.register_peer_key(100, alice.public_key_bytes());

        let wire = alice
            .encrypt_for_peer(200, 500, "Секретное сообщение!".as_bytes())
            .unwrap();
        assert!(E2eeEnvelope::is_e2ee_message(&wire));

        let (sender, plain) = bob.decrypt_in_chat(500, &wire).unwrap();
        assert_eq!(sender, 100);
        assert_eq!(String::from_utf8(plain).unwrap(), "Секретное сообщение!");

        // Wrong chat_id fails AAD verification
        assert!(bob.decrypt_in_chat(999, &wire).is_err());

        // Tampered ciphertext fails AEAD tag
        let mut env = E2eeEnvelope::from_wire_string(&wire).unwrap();
        env.ciphertext[0] ^= 0xFF;
        let tampered = env.to_wire_string().unwrap();
        assert!(bob.decrypt_in_chat(500, &tampered).is_err());
    }
}
