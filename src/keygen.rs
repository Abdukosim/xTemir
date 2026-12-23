//! The key generator of the Tools page: OpenSSH keys and PuTTY .ppk keys.

use anyhow::{Result, anyhow};
use argon2::{Algorithm as Argon, Argon2, Params, Version};
use hmac::{Hmac, KeyInit, Mac};
use rand_core::OsRng;
use sha2::Sha256;
use ssh_key::{Algorithm, LineEnding, PrivateKey, private::KeypairData};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum KeyType {
    Ed25519,
    Rsa2048,
    Rsa3072,
    Rsa4096,
}

impl KeyType {
    pub const ALL: [(Self, &'static str); 4] = [
        (Self::Ed25519, "Ed25519 (recommended)"),
        (Self::Rsa2048, "RSA 2048"),
        (Self::Rsa3072, "RSA 3072"),
        (Self::Rsa4096, "RSA 4096"),
    ];

    /// The part of the default file name: id_ed25519, id_rsa.
    pub fn file_stem(self) -> &'static str {
        match self {
            Self::Ed25519 => "id_ed25519",
            _ => "id_rsa",
        }
    }
}

/// A made key in both formats.
pub struct Generated {
    /// `ssh-ed25519 AAAA… comment`
    pub public: String,
    pub fingerprint: String,
    pub openssh_private: String,
    pub ppk: String,
}

pub fn generate(kind: KeyType, passphrase: &str, comment: &str) -> Result<Generated> {
    let mut key = match kind {
        KeyType::Ed25519 => PrivateKey::random(&mut OsRng, Algorithm::Ed25519),
        KeyType::Rsa2048 | KeyType::Rsa3072 | KeyType::Rsa4096 => {
            let bits = match kind {
                KeyType::Rsa2048 => 2048,
                KeyType::Rsa3072 => 3072,
                _ => 4096,
            };
            let pair = ssh_key::private::RsaKeypair::random(&mut OsRng, bits)
                .map_err(|e| anyhow!("{e}"))?;
            PrivateKey::new(KeypairData::Rsa(pair), "")
        }
    }
    .map_err(|e| anyhow!("{e}"))?;
    key.set_comment(comment);
    let public = key.public_key().to_openssh().map_err(|e| anyhow!("{e}"))?;
    let fingerprint = key.fingerprint(ssh_key::HashAlg::Sha256).to_string();
    let ppk = to_ppk(&key, passphrase, comment)?;
    let stored = if passphrase.is_empty() {
        key
    } else {
        key.encrypt(&mut OsRng, passphrase)
            .map_err(|e| anyhow!("{e}"))?
    };
    let openssh_private = stored
        .to_openssh(LineEnding::LF)
        .map_err(|e| anyhow!("{e}"))?
        .to_string();
    Ok(Generated {
        public,
        fingerprint,
        openssh_private,
        ppk,
    })
}

fn put_string(out: &mut Vec<u8>, data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(data);
}

fn put_mpint(out: &mut Vec<u8>, positive: &[u8]) {
    let start = positive
        .iter()
        .position(|b| *b != 0)
        .unwrap_or(positive.len());
    let bytes = &positive[start..];
    let pad = bytes.first().is_some_and(|b| b & 0x80 != 0);
    out.extend_from_slice(&(bytes.len() as u32 + pad as u32).to_be_bytes());
    if pad {
        out.push(0);
    }
    out.extend_from_slice(bytes);
}

fn hex(data: &[u8]) -> String {
    data.iter().map(|b| format!("{b:02x}")).collect()
}

fn wrap64(blob: &[u8]) -> (usize, String) {
    use base64::Engine;
    let text = base64::engine::general_purpose::STANDARD.encode(blob);
    let lines: Vec<&str> = text
        .as_bytes()
        .chunks(64)
        .map(|c| std::str::from_utf8(c).unwrap_or(""))
        .collect();
    (lines.len(), lines.join("\n"))
}

/// The PuTTY private key file (version 3).
fn to_ppk(key: &PrivateKey, passphrase: &str, comment: &str) -> Result<String> {
    use aes::cipher::{BlockEncryptMut, KeyIvInit, block_padding::NoPadding};
    let (name, public_blob, mut private_blob) = match key.key_data() {
        KeypairData::Ed25519(pair) => {
            let mut private = Vec::new();
            // PuTTY keeps the seed as a little-endian number.
            let mut seed = pair.private.to_bytes();
            seed.reverse();
            put_mpint(&mut private, &seed);
            ("ssh-ed25519", key.public_key().to_bytes()?, private)
        }
        KeypairData::Rsa(pair) => {
            let mut private = Vec::new();
            for number in [
                &pair.private.d,
                &pair.private.p,
                &pair.private.q,
                &pair.private.iqmp,
            ] {
                put_mpint(&mut private, number.as_positive_bytes().unwrap_or(&[]));
            }
            ("ssh-rsa", key.public_key().to_bytes()?, private)
        }
        _ => return Err(anyhow!("this key type cannot be saved as .ppk")),
    };
    let encrypted = !passphrase.is_empty();
    let encryption = if encrypted { "aes256-cbc" } else { "none" };
    let (memory, passes) = (8192u32, 13u32);
    let mut salt = [0u8; 16];
    getrandom::fill(&mut salt).map_err(|e| anyhow!("{e}"))?;
    let (mut cipher_key, mut iv, mut mac_key) = ([0u8; 32], [0u8; 16], Vec::new());
    if encrypted {
        let params = Params::new(memory, passes, 1, Some(80)).map_err(|e| anyhow!("{e}"))?;
        let mut derived = [0u8; 80];
        Argon2::new(Argon::Argon2id, Version::V0x13, params)
            .hash_password_into(passphrase.as_bytes(), &salt, &mut derived)
            .map_err(|e| anyhow!("{e}"))?;
        cipher_key.copy_from_slice(&derived[..32]);
        iv.copy_from_slice(&derived[32..48]);
        mac_key = derived[48..].to_vec();
        // The padding is random, as the file is encrypted anyway.
        while private_blob.len() % 16 != 0 {
            let mut b = [0u8; 1];
            getrandom::fill(&mut b).map_err(|e| anyhow!("{e}"))?;
            private_blob.push(b[0]);
        }
    }
    let mut signed = Vec::new();
    put_string(&mut signed, name.as_bytes());
    put_string(&mut signed, encryption.as_bytes());
    put_string(&mut signed, comment.as_bytes());
    put_string(&mut signed, &public_blob);
    put_string(&mut signed, &private_blob);
    let mut mac =
        <Hmac<Sha256> as KeyInit>::new_from_slice(&mac_key).map_err(|e| anyhow!("{e}"))?;
    mac.update(&signed);
    let mac = hex(&mac.finalize().into_bytes());
    let stored = if encrypted {
        let len = private_blob.len();
        let mut buffer = private_blob.clone();
        cbc::Encryptor::<aes::Aes256>::new(&cipher_key.into(), &iv.into())
            .encrypt_padded_mut::<NoPadding>(&mut buffer, len)
            .map_err(|e| anyhow!("{e}"))?;
        buffer
    } else {
        private_blob
    };
    let (public_lines, public_text) = wrap64(&public_blob);
    let (private_lines, private_text) = wrap64(&stored);
    let mut out = format!(
        "PuTTY-User-Key-File-3: {name}\nEncryption: {encryption}\nComment: {comment}\n\
         Public-Lines: {public_lines}\n{public_text}\n"
    );
    if encrypted {
        out += &format!(
            "Key-Derivation: Argon2id\nArgon2-Memory: {memory}\nArgon2-Passes: {passes}\n\
             Argon2-Parallelism: 1\nArgon2-Salt: {}\n",
            hex(&salt)
        );
    }
    out += &format!("Private-Lines: {private_lines}\n{private_text}\nPrivate-MAC: {mac}\n");
    Ok(out)
}
