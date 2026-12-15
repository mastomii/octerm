//! Sync cryptography, all on `ring`.
//!
//! - The **vault key** (32 random bytes) seals every synced item with ChaCha20-Poly1305. A fresh
//!   96-bit random nonce goes in front of each ciphertext; the item's `kind/id` is bound in as
//!   associated data so rows cannot be swapped on the server.
//! - The **recovery key** is 20 random bytes shown as `XXXX-XXXX-…` (Crockford base32). HKDF turns
//!   it into a login secret for the server and a key that wraps the vault key.
//! - **Pairing** uses ephemeral X25519 and ML-KEM-768 (hybrid, post-quantum) between the two devices; the server only relays public keys
//!   and the wrapped vault key. Both screens show a six-digit check code derived from both keys.

use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use base64::Engine;
use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, CHACHA20_POLY1305, NONCE_LEN};
use ml_kem::kem::{Decapsulate, DecapsulationKey, Encapsulate, EncapsulationKey};
use ml_kem::{Kem, KeyExport, MlKem768, TryKeyInit};
use ring::agreement::{self, EphemeralPrivateKey, UnparsedPublicKey, X25519};
use ring::digest::{digest, SHA256};
use ring::hkdf;
use ring::rand::{SecureRandom, SystemRandom};

pub type Key = [u8; 32];

pub fn random<const N: usize>() -> [u8; N] {
    let mut b = [0u8; N];
    SystemRandom::new().fill(&mut b).expect("system random");
    b
}

pub fn new_key() -> Key {
    random::<32>()
}

/// Random URL-safe token, for device logins.
pub fn token() -> String {
    URL_SAFE_NO_PAD.encode(random::<32>())
}

pub fn sha256_hex(data: &[u8]) -> String {
    digest(&SHA256, data).as_ref().iter().map(|b| format!("{:02x}", b)).collect()
}

pub fn b64(data: &[u8]) -> String {
    STANDARD.encode(data)
}

pub fn unb64(s: &str) -> Result<Vec<u8>, String> {
    STANDARD.decode(s.trim()).map_err(|_| "bad base64".to_string())
}

pub fn key_from(bytes: &[u8]) -> Result<Key, String> {
    bytes.try_into().map_err(|_| "a key must be 32 bytes".to_string())
}

/// Seal `plain` under `key`; returns base64(nonce ‖ ciphertext ‖ tag).
pub fn seal(key: &Key, aad: &str, plain: &[u8]) -> String {
    let k = LessSafeKey::new(UnboundKey::new(&CHACHA20_POLY1305, key).expect("key length"));
    let nonce = random::<NONCE_LEN>();
    let mut buf = plain.to_vec();
    k.seal_in_place_append_tag(Nonce::assume_unique_for_key(nonce), Aad::from(aad.as_bytes()), &mut buf).expect("seal");
    let mut out = nonce.to_vec();
    out.extend_from_slice(&buf);
    b64(&out)
}

pub fn open(key: &Key, aad: &str, sealed: &str) -> Result<Vec<u8>, String> {
    let raw = unb64(sealed)?;
    if raw.len() < NONCE_LEN + 16 {
        return Err("sealed data is too short".into());
    }
    let (nonce, rest) = raw.split_at(NONCE_LEN);
    let k = LessSafeKey::new(UnboundKey::new(&CHACHA20_POLY1305, key).expect("key length"));
    let mut buf = rest.to_vec();
    let nonce = Nonce::try_assume_unique_for_key(nonce).map_err(|_| "bad nonce".to_string())?;
    let plain = k.open_in_place(nonce, Aad::from(aad.as_bytes()), &mut buf).map_err(|_| "could not decrypt (wrong key?)".to_string())?;
    Ok(plain.to_vec())
}

struct Len(usize);
impl hkdf::KeyType for Len {
    fn len(&self) -> usize {
        self.0
    }
}

pub fn hkdf32(salt: &[u8], ikm: &[u8], info: &str) -> Key {
    let prk = hkdf::Salt::new(hkdf::HKDF_SHA256, salt).extract(ikm);
    let info = [info.as_bytes()];
    let okm = prk.expand(&info, Len(32)).expect("hkdf length");
    let mut out = [0u8; 32];
    okm.fill(&mut out).expect("hkdf fill");
    out
}

// --- recovery key ------------------------------------------------------------------------

const CROCKFORD: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

/// 20 random bytes → `XXXX-XXXX-XXXX-XXXX-XXXX-XXXX-XXXX-XXXX`.
pub fn recovery_text(secret: &[u8; 20]) -> String {
    let mut bits = 0u32;
    let mut n = 0;
    let mut chars = String::new();
    for b in secret {
        bits = (bits << 8) | *b as u32;
        n += 8;
        while n >= 5 {
            n -= 5;
            chars.push(CROCKFORD[((bits >> n) & 31) as usize] as char);
        }
    }
    chars.as_bytes().chunks(4).map(|c| std::str::from_utf8(c).unwrap()).collect::<Vec<_>>().join("-")
}

/// Read a recovery key back; forgiving about case, spaces, dashes and look-alike letters.
pub fn recovery_parse(text: &str) -> Result<[u8; 20], String> {
    let mut bits = 0u64;
    let mut n = 0;
    let mut out = Vec::new();
    let mut count = 0;
    for c in text.chars() {
        let c = match c.to_ascii_uppercase() {
            'O' => '0',
            'I' | 'L' => '1',
            'U' => 'V',
            c => c,
        };
        if c == '-' || c.is_whitespace() {
            continue;
        }
        let Some(v) = CROCKFORD.iter().position(|x| *x as char == c) else {
            return Err(format!("\"{}\" is not part of a recovery key", c));
        };
        count += 1;
        bits = (bits << 5) | v as u64;
        n += 5;
        if n >= 8 {
            n -= 8;
            out.push((bits >> n) as u8);
        }
    }
    if count != 32 || out.len() != 20 {
        return Err("A recovery key has 32 characters (8 groups of 4).".into());
    }
    Ok(out.try_into().unwrap())
}

/// What the server is told (its SHA-256 is stored) and the key that wraps the vault key.
pub fn recovery_parts(secret: &[u8; 20]) -> (String, Key) {
    let auth = hkdf32(b"octerm-sync", secret, "recovery auth");
    let wrap = hkdf32(b"octerm-sync", secret, "recovery wrap");
    (URL_SAFE_NO_PAD.encode(auth), wrap)
}

// --- pairing -----------------------------------------------------------------------------

/// One side of a pairing. Both sides use X25519 and ML-KEM-768 together, so the key they agree
/// on stays secret unless both are broken: a recording of the exchange cannot be opened later by
/// a quantum computer. The owner's public part is `x25519.mlkem_encapsulation_key`, the joiner's
/// `x25519.mlkem_ciphertext` (base64, joined by a dot).
pub struct Ephemeral {
    private: EphemeralPrivateKey,
    pub public: String,
    /// The owner's ML-KEM decapsulation key.
    dk: Option<Box<DecapsulationKey<MlKem768>>>,
    /// The joiner's ML-KEM shared secret.
    pq: Option<[u8; 32]>,
}

fn x25519() -> (EphemeralPrivateKey, String) {
    let rng = SystemRandom::new();
    let private = EphemeralPrivateKey::generate(&X25519, &rng).expect("x25519");
    let public = b64(private.compute_public_key().expect("public key").as_ref());
    (private, public)
}

/// The owner's side: an X25519 key and an ML-KEM key pair.
pub fn ephemeral() -> Ephemeral {
    let (private, x) = x25519();
    let (dk, ek) = MlKem768::generate_keypair_from_rng(&mut rand::rng());
    let public = format!("{}.{}", x, b64(&ek.to_bytes()));
    Ephemeral { private, public, dk: Some(Box::new(dk)), pq: None }
}

/// The joiner's side, answering the owner's public part `owner_pub`.
pub fn ephemeral_for(owner_pub: &str) -> Result<Ephemeral, String> {
    let (_, ek) = owner_pub.split_once('.').ok_or_else(|| OLD_PEER.to_string())?;
    let ek = EncapsulationKey::<MlKem768>::new_from_slice(&unb64(ek)?).map_err(|_| "The other device sent a bad pairing key.".to_string())?;
    let (ct, ss) = ek.encapsulate_with_rng(&mut rand::rng());
    let (private, x) = x25519();
    let mut pq = [0u8; 32];
    pq.copy_from_slice(ss.as_slice());
    Ok(Ephemeral { private, public: format!("{}.{}", x, b64(ct.as_slice())), dk: None, pq: Some(pq) })
}

const OLD_PEER: &str = "The other device runs an older Octerm without post-quantum pairing. Update Octerm on both devices.";

/// Six digits both devices show, from the owner's and the joiner's public keys.
pub fn check_code(owner_pub: &str, joiner_pub: &str) -> String {
    let d = digest(&SHA256, format!("{}|{}", owner_pub, joiner_pub).as_bytes());
    let v = u32::from_be_bytes([d.as_ref()[0], d.as_ref()[1], d.as_ref()[2], d.as_ref()[3]]) % 1_000_000;
    format!("{:03} {:03}", v / 1000, v % 1000)
}

/// The key both sides arrive at, from the X25519 and the ML-KEM secrets together. `mine` is
/// consumed; `owner_pub`/`joiner_pub` salt it.
pub fn pair_key(mine: Ephemeral, peer_pub: &str, owner_pub: &str, joiner_pub: &str) -> Result<Key, String> {
    let (peer_x, peer_pq) = peer_pub.split_once('.').ok_or_else(|| OLD_PEER.to_string())?;
    let pq: [u8; 32] = match (&mine.dk, mine.pq) {
        (Some(dk), _) => {
            let ct = ml_kem::Ciphertext::<MlKem768>::try_from(unb64(peer_pq)?.as_slice()).map_err(|_| "The other device sent a bad pairing key.".to_string())?;
            let ss = dk.decapsulate(&ct);
            let mut a = [0u8; 32];
            a.copy_from_slice(ss.as_slice());
            a
        }
        (None, Some(pq)) => pq,
        _ => return Err("pairing state is incomplete".into()),
    };
    let salt = format!("{}|{}", owner_pub, joiner_pub);
    agreement::agree_ephemeral(mine.private, &UnparsedPublicKey::new(&X25519, unb64(peer_x)?), |shared| {
        let mut ikm = Vec::with_capacity(64);
        ikm.extend_from_slice(shared);
        ikm.extend_from_slice(&pq);
        hkdf32(salt.as_bytes(), &ikm, "pair-x25519-mlkem768")
    })
    .map_err(|_| "key agreement failed".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_round_trip_and_binding() {
        let k = new_key();
        let s = seal(&k, "host/1", b"hello");
        assert_eq!(open(&k, "host/1", &s).unwrap(), b"hello");
        assert!(open(&k, "host/2", &s).is_err(), "aad must bind the row");
        assert!(open(&new_key(), "host/1", &s).is_err());
    }

    #[test]
    fn recovery_round_trip() {
        let secret = random::<20>();
        let text = recovery_text(&secret);
        assert_eq!(text.len(), 39);
        assert_eq!(recovery_parse(&text).unwrap(), secret);
        assert_eq!(recovery_parse(&text.to_lowercase().replace('-', " ")).unwrap(), secret);
        assert!(recovery_parse("ABCD-EFGH").is_err());
    }

    #[test]
    fn pairing_agrees() {
        let owner = ephemeral();
        let op = owner.public.clone();
        let joiner = ephemeral_for(&op).unwrap();
        let jp = joiner.public.clone();
        // X25519 public (32) + ML-KEM-768 encapsulation key (1184) / ciphertext (1088).
        assert_eq!(unb64(op.split('.').nth(1).unwrap()).unwrap().len(), 1184);
        assert_eq!(unb64(jp.split('.').nth(1).unwrap()).unwrap().len(), 1088);
        let a = pair_key(owner, &jp, &op, &jp).unwrap();
        let b = pair_key(joiner, &op, &op, &jp).unwrap();
        assert_eq!(a, b);
        assert_eq!(check_code(&op, &jp).len(), 7);
    }

    #[test]
    fn pairing_needs_both_halves() {
        // A joiner whose ML-KEM ciphertext was swapped ends with a different key.
        let owner = ephemeral();
        let op = owner.public.clone();
        let joiner = ephemeral_for(&op).unwrap();
        let other = ephemeral_for(&op).unwrap();
        let jp = joiner.public.clone();
        let forged = format!("{}.{}", jp.split('.').next().unwrap(), other.public.split('.').nth(1).unwrap());
        let a = pair_key(owner, &forged, &op, &jp).unwrap();
        let b = pair_key(joiner, &op, &op, &jp).unwrap();
        assert_ne!(a, b);
        // A peer without the post-quantum half is refused.
        let x_only = ephemeral().public.split('.').next().unwrap().to_string();
        assert!(ephemeral_for(&x_only).is_err());
    }
}
