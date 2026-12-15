//! The keychain: generate keys, import existing ones (OpenSSH, PEM, PuTTY PPK) and install a
//! public key on a server's `authorized_keys`.

use russh::keys::ssh_key::private::{KeypairData, RsaKeypair};
use russh::keys::ssh_key::LineEnding;
use russh::keys::{Algorithm, EcdsaCurve, HashAlg, PrivateKey};

use crate::conn::{self, Asker, Target};
use crate::model::{new_id, now_ms, SshKey};

pub const KINDS: &[(&str, &str)] = &[
    ("ED25519", "ED25519 (recommended)"),
    ("ECDSA-256", "ECDSA P-256"),
    ("ECDSA-384", "ECDSA P-384"),
    ("ECDSA-521", "ECDSA P-521"),
    ("RSA-3072", "RSA 3072"),
    ("RSA-4096", "RSA 4096"),
    ("RSA-2048", "RSA 2048 (legacy)"),
];

fn family(alg: &Algorithm) -> &'static str {
    match alg {
        Algorithm::Ed25519 => "ED25519",
        Algorithm::Rsa { .. } => "RSA",
        Algorithm::Ecdsa { .. } => "ECDSA",
        Algorithm::Dsa => "DSA",
        _ => "OTHER",
    }
}

/// Generate a key. Slow for RSA: call it off the UI thread.
pub fn generate(kind: &str, label: &str, comment: &str, passphrase: &str) -> Result<SshKey, String> {
    let mut rng = rand::rng();
    let comment = if comment.trim().is_empty() { label.trim().to_string() } else { comment.trim().to_string() };
    let mut key = match kind {
        "ECDSA-256" => PrivateKey::random(&mut rng, Algorithm::Ecdsa { curve: EcdsaCurve::NistP256 }),
        "ECDSA-384" => PrivateKey::random(&mut rng, Algorithm::Ecdsa { curve: EcdsaCurve::NistP384 }),
        "ECDSA-521" => PrivateKey::random(&mut rng, Algorithm::Ecdsa { curve: EcdsaCurve::NistP521 }),
        k if k.starts_with("RSA") => {
            let bits: usize = k.trim_start_matches("RSA-").parse().unwrap_or(3072);
            let pair = RsaKeypair::random(&mut rng, bits).map_err(|e| e.to_string())?;
            PrivateKey::new(KeypairData::from(pair), comment.clone())
        }
        _ => PrivateKey::random(&mut rng, Algorithm::Ed25519),
    }
    .map_err(|e| format!("Key generation failed: {}", e))?;
    key.set_comment(comment.clone());
    let public = key.public_key().to_openssh().map_err(|e| e.to_string())?;
    let fingerprint = key.public_key().fingerprint(HashAlg::Sha256).to_string();
    let algorithm = family(&key.algorithm()).to_string();
    let encrypted = !passphrase.is_empty();
    let stored = if encrypted { key.encrypt(&mut rng, passphrase).map_err(|e| e.to_string())? } else { key };
    let private = stored.to_openssh(LineEnding::LF).map_err(|e| e.to_string())?.to_string();
    Ok(SshKey {
        id: new_id("key"),
        label: if label.trim().is_empty() { format!("id_{}", algorithm.to_lowercase()) } else { label.trim().to_string() },
        algorithm,
        private,
        public,
        fingerprint,
        passphrase: String::new(),
        encrypted,
        comment,
        created: now_ms(),
    })
}

/// Import a private key in any format russh reads. `passphrase` is needed for encrypted PEM
/// and PPK files; encrypted OpenSSH keys import without it (it is asked when connecting).
pub fn import(label: &str, text: &str, passphrase: &str, save_passphrase: bool) -> Result<SshKey, String> {
    let text = text.trim();
    if text.is_empty() {
        return Err("Paste a private key or choose a key file.".into());
    }
    let (private, public, fingerprint, algorithm, encrypted, comment) = match PrivateKey::from_openssh(text) {
        Ok(k) => {
            let pk = k.public_key();
            (
                format!("{}\n", text),
                pk.to_openssh().map_err(|e| e.to_string())?,
                pk.fingerprint(HashAlg::Sha256).to_string(),
                family(&k.algorithm()).to_string(),
                k.is_encrypted(),
                k.comment().to_string(),
            )
        }
        Err(_) => {
            let pass = if passphrase.is_empty() { None } else { Some(passphrase) };
            let k = russh::keys::decode_secret_key(text, pass).map_err(|e| match e {
                russh::keys::Error::KeyIsEncrypted => "This key is protected: enter its passphrase.".to_string(),
                e => format!("Not a private key Octerm can read: {}", e),
            })?;
            let mut rng = rand::rng();
            let encrypted = !passphrase.is_empty();
            let stored = if encrypted { k.encrypt(&mut rng, passphrase).map_err(|e| e.to_string())? } else { k.clone() };
            (
                stored.to_openssh(LineEnding::LF).map_err(|e| e.to_string())?.to_string(),
                k.public_key().to_openssh().map_err(|e| e.to_string())?,
                k.public_key().fingerprint(HashAlg::Sha256).to_string(),
                family(&k.algorithm()).to_string(),
                encrypted,
                k.comment().to_string(),
            )
        }
    };
    if encrypted && !passphrase.is_empty() {
        // Verify the passphrase now rather than at the first connection.
        russh::keys::decode_secret_key(&private, Some(passphrase)).map_err(|_| "The passphrase does not open this key.".to_string())?;
    }
    let label = if label.trim().is_empty() {
        if comment.is_empty() { format!("imported {}", algorithm.to_lowercase()) } else { comment.clone() }
    } else {
        label.trim().to_string()
    };
    Ok(SshKey {
        id: new_id("key"),
        label,
        algorithm,
        private,
        public,
        fingerprint,
        passphrase: if save_passphrase { passphrase.to_string() } else { String::new() },
        encrypted,
        comment,
        created: now_ms(),
    })
}

/// Append `public` to `~/.ssh/authorized_keys` on the target (once). Runs on the runtime and
/// reports through `done`.
pub fn install(public: String, t: Target, asker: Asker, done: impl FnOnce(Result<String, String>) + Send + 'static, ctx: egui::Context) {
    conn::runtime().spawn(async move {
        let r = async {
            let s = conn::connect(&t, &asker, None, &|_| {}).await?;
            let key = public.trim().replace('\'', "");
            let cmd = format!(
                "umask 077; mkdir -p ~/.ssh && touch ~/.ssh/authorized_keys && (grep -qxF '{k}' ~/.ssh/authorized_keys || echo '{k}' >> ~/.ssh/authorized_keys) && chmod 600 ~/.ssh/authorized_keys && echo ok",
                k = key
            );
            let (code, out) = conn::exec(&s.handle, &cmd).await?;
            s.close().await;
            if code == 0 && out.contains("ok") {
                Ok(format!("The key was added to {}.", t.label))
            } else {
                Err(format!("The server answered: {}", out.trim()))
            }
        }
        .await;
        done(r);
        ctx.request_repaint();
    });
}

