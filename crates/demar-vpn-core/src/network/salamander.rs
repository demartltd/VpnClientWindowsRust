//! Hysteria2 salamander UDP obfuscation — parity C# `SalamanderObfs`.

use blake2::{digest::consts::U32, Blake2b, Digest};

type Blake2b256 = Blake2b<U32>;

pub const SALT_LEN: usize = 8;

/// `salt(8) + XOR(blake2b-256(password‖salt))`.
pub fn wrap(payload: &[u8], password: &str) -> Vec<u8> {
    let mut salt = [0u8; SALT_LEN];
    getrandom::fill(&mut salt).expect("os rng");
    wrap_with_salt(payload, password, &salt)
}

fn wrap_with_salt(payload: &[u8], password: &str, salt: &[u8; SALT_LEN]) -> Vec<u8> {
    let mut msg = Vec::with_capacity(password.len() + SALT_LEN);
    msg.extend_from_slice(password.as_bytes());
    msg.extend_from_slice(salt);
    let key = blake2b256(&msg);
    let mut out = Vec::with_capacity(SALT_LEN + payload.len());
    out.extend_from_slice(salt);
    for (i, b) in payload.iter().enumerate() {
        out.push(b ^ key[i % 32]);
    }
    out
}

pub fn blake2b256(message: &[u8]) -> [u8; 32] {
    let mut hasher = Blake2b256::new();
    hasher.update(message);
    let dig = hasher.finalize();
    let mut out = [0u8; 32];
    out.copy_from_slice(&dig);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex_lower(b: &[u8]) -> String {
        b.iter().map(|x| format!("{x:02x}")).collect()
    }

    #[test]
    fn blake2b256_empty_and_obfs_vectors() {
        assert_eq!(
            hex_lower(&blake2b256(&[])),
            "0e5751c026e543b2e8ab2eb06099daa1d1e5df47778f7787faab45cdf12fe3a8"
        );
        let mut msg = b"obfs-pass".to_vec();
        msg.extend_from_slice(&[1, 2, 3, 4, 5, 6, 7, 8]);
        assert_eq!(
            hex_lower(&blake2b256(&msg)),
            "df660a36d9734cd21f02e6db3ce7d3a24f2b18597d12dfe116cb8e5d70807b0a"
        );
    }

    #[test]
    fn wrap_adds_salt_and_xors() {
        let payload = vec![0xABu8; 1200];
        let salt = [9u8; SALT_LEN];
        let wrapped = wrap_with_salt(&payload, "obfs-pass", &salt);
        assert_eq!(wrapped.len(), 1200 + SALT_LEN);
        assert_eq!(&wrapped[..SALT_LEN], &salt);
        assert_ne!(&wrapped[SALT_LEN..], payload.as_slice());
    }
}
