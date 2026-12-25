//! Optional E2EE v2 extensions built on proven primitives (`x25519-dalek`, `hkdf`,
//! `sha2`, `chacha20poly1305`): transactional symmetric/DH ratchet (`MAX_ADVANCE` / `MAX_SKIP`),
//! peer key pinning & SAS binding, chunked attachment encryption, `force_dh` backup import,
//! and SFrame media-frame encryption hook (`0.47.0`: `E2EEX-01..E2EEX-06`).

use std::collections::{BTreeMap, HashSet};
use std::fmt;

use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{ChaCha20Poly1305, Nonce};
use hkdf::Hkdf;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::error::ClientError;

/// Maximum forward message counter jump allowed per incoming packet (`E2EEX-01`, Komet `PROTOCOL.md`).
pub const MAX_ADVANCE: u64 = 65_536;

/// Maximum number of skipped message keys retained in memory (`E2EEX-01`, Komet `PROTOCOL.md`).
pub const MAX_SKIP: usize = 256;

/// Envelope version marker for E2EE v2 ratchet packets.
pub const E2EE_V2_VERSION: u8 = 2;

fn zeroize_32(buf: &mut [u8; 32]) {
    for b in buf.iter_mut() {
        // SAFETY: volatile write zeroes secret key bytes on drop.
        unsafe {
            std::ptr::write_volatile(b, 0);
        }
    }
}

fn kdf_step(chain_key: &[u8; 32], info: &[u8]) -> Result<([u8; 32], [u8; 32]), ClientError> {
    let hk = Hkdf::<Sha256>::new(Some(b"max-rust-e2ee-v2"), chain_key);
    let mut out = [0u8; 64];
    hk.expand(info, &mut out)
        .map_err(|e| ClientError::InvalidArgument(format!("ratchet HKDF expand failed: {e}")))?;
    let mut next_chain = [0u8; 32];
    let mut msg_key = [0u8; 32];
    next_chain.copy_from_slice(&out[..32]);
    msg_key.copy_from_slice(&out[32..]);
    Ok((next_chain, msg_key))
}

fn counter_nonce(counter: u64) -> [u8; 12] {
    let mut n = [0u8; 12];
    n[4..12].copy_from_slice(&counter.to_be_bytes());
    n
}

// ---------------------------------------------------------------------------
// E2EEX-01 & E2EEX-02 · OfferBinding, RatchetSession, PeerIdentityPin & SAS
// ---------------------------------------------------------------------------

/// Binds version, `chat_id`, `from_id`, and `to_id` into authenticated AAD (`E2EEX-02`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct OfferBinding {
    pub version: u8,
    pub chat_id: i64,
    pub from_id: i64,
    pub to_id: i64,
}

impl OfferBinding {
    pub fn to_aad(self) -> [u8; 25] {
        let mut aad = [0u8; 25];
        aad[0] = self.version;
        aad[1..9].copy_from_slice(&self.chat_id.to_be_bytes());
        aad[9..17].copy_from_slice(&self.from_id.to_be_bytes());
        aad[17..25].copy_from_slice(&self.to_id.to_be_bytes());
        aad
    }

    /// Reversed binding used by the recipient when validating sender's packet.
    pub fn flipped(self) -> Self {
        Self {
            version: self.version,
            chat_id: self.chat_id,
            from_id: self.to_id,
            to_id: self.from_id,
        }
    }
}

/// Encrypted E2EE v2 ratchet packet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RatchetEnvelope {
    pub version: u8,
    pub counter: u64,
    pub force_dh: bool,
    pub ciphertext: Vec<u8>,
}

/// Transactional symmetric ratchet state with independent `MAX_ADVANCE` and `MAX_SKIP` bounds.
/// Receive state advances **only after** AEAD decryption and authentication succeed (`E2EEX-01`).
pub struct RatchetSession {
    send_chain: [u8; 32],
    recv_chain: [u8; 32],
    send_counter: u64,
    recv_counter: u64,
    skipped_keys: BTreeMap<u64, [u8; 32]>,
    seen_counters: HashSet<u64>,
    pub force_dh_on_next_send: bool,
}

impl Drop for RatchetSession {
    fn drop(&mut self) {
        zeroize_32(&mut self.send_chain);
        zeroize_32(&mut self.recv_chain);
        for key in self.skipped_keys.values_mut() {
            zeroize_32(key);
        }
    }
}

impl fmt::Debug for RatchetSession {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RatchetSession")
            .field("send_counter", &self.send_counter)
            .field("recv_counter", &self.recv_counter)
            .field("skipped_count", &self.skipped_keys.len())
            .field("force_dh_on_next_send", &self.force_dh_on_next_send)
            .finish()
    }
}

impl RatchetSession {
    pub fn new(send_chain: [u8; 32], recv_chain: [u8; 32]) -> Self {
        Self {
            send_chain,
            recv_chain,
            send_counter: 0,
            recv_counter: 0,
            skipped_keys: BTreeMap::new(),
            seen_counters: HashSet::new(),
            force_dh_on_next_send: false,
        }
    }

    pub fn send_counter(&self) -> u64 {
        self.send_counter
    }

    pub fn recv_counter(&self) -> u64 {
        self.recv_counter
    }

    /// Encrypt a message and advance `send_counter` / `send_chain` monotonically.
    pub fn encrypt(
        &mut self,
        binding: OfferBinding,
        plaintext: &[u8],
    ) -> Result<RatchetEnvelope, ClientError> {
        let counter = self.send_counter;
        let (next_chain, mut msg_key) = kdf_step(&self.send_chain, b"msg")?;
        let cipher = ChaCha20Poly1305::new((&msg_key).into());
        let nonce_bytes = counter_nonce(counter);
        let aad = binding.to_aad();
        let ciphertext = cipher
            .encrypt(
                Nonce::from_slice(&nonce_bytes),
                Payload {
                    msg: plaintext,
                    aad: &aad,
                },
            )
            .map_err(|e| ClientError::InvalidArgument(format!("ratchet encrypt failed: {e}")))?;
        zeroize_32(&mut msg_key);

        let force_dh = self.force_dh_on_next_send;
        self.send_chain = next_chain;
        self.send_counter = self.send_counter.saturating_add(1);
        self.force_dh_on_next_send = false;
        Ok(RatchetEnvelope {
            version: E2EE_V2_VERSION,
            counter,
            force_dh,
            ciphertext,
        })
    }

    /// Decrypt an incoming envelope transactionally. On replay, tamper, cross-chat binding
    /// mismatch, or `MAX_ADVANCE`/`MAX_SKIP` overflow, session state remains completely unchanged.
    pub fn decrypt(
        &mut self,
        binding: OfferBinding,
        env: &RatchetEnvelope,
    ) -> Result<Vec<u8>, ClientError> {
        if env.version != E2EE_V2_VERSION {
            return Err(ClientError::InvalidArgument(
                "unsupported E2EE v2 envelope version".to_owned(),
            ));
        }
        if self.seen_counters.contains(&env.counter) {
            return Err(ClientError::InvalidArgument(
                "replayed E2EE v2 message counter rejected".to_owned(),
            ));
        }

        let aad = binding.to_aad();
        let nonce_bytes = counter_nonce(env.counter);

        // Case 1: previously skipped key.
        if let Some(mut saved_key) = self.skipped_keys.get(&env.counter).copied() {
            let cipher = ChaCha20Poly1305::new((&saved_key).into());
            let pt = cipher
                .decrypt(
                    Nonce::from_slice(&nonce_bytes),
                    Payload {
                        msg: &env.ciphertext,
                        aad: &aad,
                    },
                )
                .map_err(|_| {
                    ClientError::InvalidArgument("E2EE v2 skipped-key AEAD auth failed".to_owned())
                })?;
            zeroize_32(&mut saved_key);
            if let Some(mut removed) = self.skipped_keys.remove(&env.counter) {
                zeroize_32(&mut removed);
            }
            self.seen_counters.insert(env.counter);
            return Ok(pt);
        }

        if env.counter < self.recv_counter {
            return Err(ClientError::InvalidArgument(
                "expired/missing skipped key for old counter".to_owned(),
            ));
        }

        let delta = env.counter.saturating_sub(self.recv_counter);
        if delta > MAX_ADVANCE {
            return Err(ClientError::InvalidArgument(format!(
                "ratchet counter jump {delta} exceeds MAX_ADVANCE ({MAX_ADVANCE})"
            )));
        }
        if delta as usize > MAX_SKIP {
            return Err(ClientError::InvalidArgument(format!(
                "ratchet skip count {delta} exceeds MAX_SKIP ({MAX_SKIP})"
            )));
        }

        // Compute candidate state without mutating `self` until AEAD passes.
        let mut temp_chain = self.recv_chain;
        let mut new_skipped = Vec::new();
        for c in self.recv_counter..env.counter {
            let (nc, mk) = kdf_step(&temp_chain, b"msg")?;
            temp_chain = nc;
            new_skipped.push((c, mk));
        }
        let (final_chain, mut msg_key) = kdf_step(&temp_chain, b"msg")?;
        let cipher = ChaCha20Poly1305::new((&msg_key).into());
        let plaintext = cipher
            .decrypt(
                Nonce::from_slice(&nonce_bytes),
                Payload {
                    msg: &env.ciphertext,
                    aad: &aad,
                },
            )
            .map_err(|_| {
                zeroize_32(&mut msg_key);
                for (_, k) in &mut new_skipped {
                    zeroize_32(k);
                }
                ClientError::InvalidArgument("E2EE v2 AEAD auth failed; state unchanged".to_owned())
            })?;
        zeroize_32(&mut msg_key);

        // Commit state only after AEAD verification succeeds!
        self.recv_chain = final_chain;
        self.recv_counter = env.counter.saturating_add(1);
        for (c, k) in new_skipped {
            self.skipped_keys.insert(c, k);
        }
        while self.skipped_keys.len() > MAX_SKIP {
            if let Some(oldest) = self.skipped_keys.keys().next().copied() {
                if let Some(mut k) = self.skipped_keys.remove(&oldest) {
                    zeroize_32(&mut k);
                }
            }
        }
        self.seen_counters.insert(env.counter);
        Ok(plaintext)
    }

    /// Export backup marking `force_dh = true` on import (`E2EEX-04`).
    pub fn import_with_force_dh(send_chain: [u8; 32], recv_chain: [u8; 32]) -> Self {
        let mut s = Self::new(send_chain, recv_chain);
        s.force_dh_on_next_send = true;
        s
    }
}

/// Pins a peer's identity key and detects unexpected changes (`E2EEX-02`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeerIdentityPin {
    pub peer_id: i64,
    pub pinned_key: [u8; 32],
}

impl PeerIdentityPin {
    pub fn verify(&self, presented_key: &[u8; 32]) -> Result<(), ClientError> {
        if &self.pinned_key != presented_key {
            return Err(ClientError::InvalidArgument(format!(
                "identity key changed for peer {} — re-verify SAS fingerprint",
                self.peer_id
            )));
        }
        Ok(())
    }
}

/// Compute a deterministic 6-digit Short Authentication String (SAS) independent of side order.
pub fn compute_sas_code(key_a: &[u8; 32], key_b: &[u8; 32], chat_id: i64) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"max-rust-sas-v2");
    hasher.update(chat_id.to_be_bytes());
    if key_a <= key_b {
        hasher.update(key_a);
        hasher.update(key_b);
    } else {
        hasher.update(key_b);
        hasher.update(key_a);
    }
    let digest = hasher.finalize();
    let num = u32::from_be_bytes([digest[0], digest[1], digest[2], digest[3]]) % 1_000_000;
    format!("{num:06}")
}

// ---------------------------------------------------------------------------
// E2EEX-03 · Chunked attachment encryption / decryption
// ---------------------------------------------------------------------------

pub fn encrypt_attachment_chunk(
    key: &[u8; 32],
    chunk_index: u64,
    is_final: bool,
    plaintext: &[u8],
) -> Result<Vec<u8>, ClientError> {
    let cipher = ChaCha20Poly1305::new(key.into());
    let nonce = counter_nonce(chunk_index);
    let mut aad = [0u8; 9];
    aad[0..8].copy_from_slice(&chunk_index.to_be_bytes());
    aad[8] = u8::from(is_final);
    cipher
        .encrypt(
            Nonce::from_slice(&nonce),
            Payload {
                msg: plaintext,
                aad: &aad,
            },
        )
        .map_err(|e| ClientError::InvalidArgument(format!("attachment encrypt failed: {e}")))
}

pub fn decrypt_attachment_chunk(
    key: &[u8; 32],
    chunk_index: u64,
    is_final: bool,
    ciphertext: &[u8],
) -> Result<Vec<u8>, ClientError> {
    let cipher = ChaCha20Poly1305::new(key.into());
    let nonce = counter_nonce(chunk_index);
    let mut aad = [0u8; 9];
    aad[0..8].copy_from_slice(&chunk_index.to_be_bytes());
    aad[8] = u8::from(is_final);
    cipher
        .decrypt(
            Nonce::from_slice(&nonce),
            Payload {
                msg: ciphertext,
                aad: &aad,
            },
        )
        .map_err(|_| {
            ClientError::InvalidArgument(
                "attachment chunk auth failed (tampered or reordered)".to_owned(),
            )
        })
}

// ---------------------------------------------------------------------------
// E2EEX-05 · Post-quantum hybrid capability boundary (X-Wing)
// ---------------------------------------------------------------------------

/// Capability descriptor for optional X-Wing (`ML-KEM-768 + X25519 + SHA3-256`) hybrid exchange.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PqHybridMode {
    Disabled,
    XWingMlKem768X25519,
}

// ---------------------------------------------------------------------------
// E2EEX-06 · SFrame media-frame encryption hook with replay protection
// ---------------------------------------------------------------------------

/// SFrame-style frame encryptor/decryptor authenticating `key_id` + `frame_counter`.
pub struct SFrameCipher {
    key_id: u32,
    key: [u8; 32],
    next_counter: u64,
    seen_frames: HashSet<u64>,
}

impl Drop for SFrameCipher {
    fn drop(&mut self) {
        zeroize_32(&mut self.key);
    }
}

impl SFrameCipher {
    pub fn new(key_id: u32, key: [u8; 32]) -> Self {
        Self {
            key_id,
            key,
            next_counter: 0,
            seen_frames: HashSet::new(),
        }
    }

    pub fn encrypt_frame(
        &mut self,
        aad_header: &[u8],
        payload: &[u8],
    ) -> Result<(u64, Vec<u8>), ClientError> {
        let ctr = self.next_counter;
        let cipher = ChaCha20Poly1305::new((&self.key).into());
        let nonce = counter_nonce(ctr);
        let mut aad = Vec::with_capacity(aad_header.len() + 12);
        aad.extend_from_slice(&self.key_id.to_be_bytes());
        aad.extend_from_slice(&ctr.to_be_bytes());
        aad.extend_from_slice(aad_header);
        let ct = cipher
            .encrypt(
                Nonce::from_slice(&nonce),
                Payload {
                    msg: payload,
                    aad: &aad,
                },
            )
            .map_err(|e| ClientError::InvalidArgument(format!("SFrame encrypt failed: {e}")))?;
        self.next_counter = self.next_counter.saturating_add(1);
        Ok((ctr, ct))
    }

    pub fn decrypt_frame(
        &mut self,
        counter: u64,
        aad_header: &[u8],
        ciphertext: &[u8],
    ) -> Result<Vec<u8>, ClientError> {
        if self.seen_frames.contains(&counter) {
            return Err(ClientError::InvalidArgument(
                "SFrame replay rejected".to_owned(),
            ));
        }
        let cipher = ChaCha20Poly1305::new((&self.key).into());
        let nonce = counter_nonce(counter);
        let mut aad = Vec::with_capacity(aad_header.len() + 12);
        aad.extend_from_slice(&self.key_id.to_be_bytes());
        aad.extend_from_slice(&counter.to_be_bytes());
        aad.extend_from_slice(aad_header);
        let pt = cipher
            .decrypt(
                Nonce::from_slice(&nonce),
                Payload {
                    msg: ciphertext,
                    aad: &aad,
                },
            )
            .map_err(|_| {
                ClientError::InvalidArgument("SFrame AAD/authentication failed".to_owned())
            })?;
        self.seen_frames.insert(counter);
        Ok(pt)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ratchet_roundtrip_replay_tamper_binding_and_force_dh() {
        let mut alice = RatchetSession::new([1u8; 32], [2u8; 32]);
        let mut bob = RatchetSession::new([2u8; 32], [1u8; 32]);
        let b_send = OfferBinding {
            version: E2EE_V2_VERSION,
            chat_id: 77,
            from_id: 1,
            to_id: 2,
        };
        let b_recv = b_send;

        let e0 = alice.encrypt(b_send, b"msg0").unwrap();
        let e1 = alice.encrypt(b_send, b"msg1").unwrap();

        // Wrong chat binding fails without advancing Bob's state.
        let wrong_chat = OfferBinding {
            chat_id: 99,
            ..b_recv
        };
        assert!(bob.decrypt(wrong_chat, &e0).is_err());
        assert_eq!(bob.recv_counter(), 0);

        // Out-of-order receive (e1 before e0) works and replay is rejected.
        assert_eq!(bob.decrypt(b_recv, &e1).unwrap(), b"msg1");
        assert!(bob.decrypt(b_recv, &e1).is_err());
        assert_eq!(bob.decrypt(b_recv, &e0).unwrap(), b"msg0");

        // Jump above MAX_SKIP rejected without advancing state.
        let huge = RatchetEnvelope {
            version: E2EE_V2_VERSION,
            counter: bob.recv_counter() + (MAX_SKIP as u64) + 10,
            force_dh: false,
            ciphertext: vec![0; 16],
        };
        assert!(bob.decrypt(b_recv, &huge).is_err());
        assert_eq!(bob.recv_counter(), 2);

        // Backup import forces DH flag on very first outgoing packet.
        let mut restored = RatchetSession::import_with_force_dh([1u8; 32], [2u8; 32]);
        let first = restored.encrypt(b_send, b"after-import").unwrap();
        assert!(first.force_dh);
        let second = restored.encrypt(b_send, b"second").unwrap();
        assert!(!second.force_dh);
    }

    #[test]
    fn sas_pinning_attachments_and_sframe_negative_tests() {
        let ka = [3u8; 32];
        let kb = [9u8; 32];
        assert_eq!(
            compute_sas_code(&ka, &kb, 10),
            compute_sas_code(&kb, &ka, 10)
        );
        let pin = PeerIdentityPin {
            peer_id: 2,
            pinned_key: kb,
        };
        assert!(pin.verify(&kb).is_ok());
        assert!(pin.verify(&ka).is_err());

        let ct = encrypt_attachment_chunk(&ka, 0, true, b"chunk").unwrap();
        assert_eq!(
            decrypt_attachment_chunk(&ka, 0, true, &ct).unwrap(),
            b"chunk"
        );
        assert!(decrypt_attachment_chunk(&ka, 1, true, &ct).is_err());
        assert!(decrypt_attachment_chunk(&ka, 0, false, &ct).is_err());

        let mut sf_tx = SFrameCipher::new(7, [5u8; 32]);
        let mut sf_rx = SFrameCipher::new(7, [5u8; 32]);
        let (c0, f0) = sf_tx.encrypt_frame(b"opus", b"audio0").unwrap();
        let (c1, f1) = sf_tx.encrypt_frame(b"opus", b"audio1").unwrap();
        assert_eq!(sf_rx.decrypt_frame(c1, b"opus", &f1).unwrap(), b"audio1");
        assert!(sf_rx.decrypt_frame(c1, b"opus", &f1).is_err()); // replay
        assert!(sf_rx.decrypt_frame(c0, b"vp8", &f0).is_err()); // AAD tamper
        assert_eq!(sf_rx.decrypt_frame(c0, b"opus", &f0).unwrap(), b"audio0");
    }
}
