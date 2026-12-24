//! Tenax password lock: hash + verification, pure std.
//! Responsibility: SHA-256, iterated password+salt hash, storage
//! format `salt:hash`, verification. Plaintext is never stored.
//! Not: UI prompt (window/main), config storage (config), salt RNG
//! (caller, e.g. runner::random_token) so there is no module cycle.
//! Dependencies: std only (leaf module).
//! Extension point: replacing the KDF = raise ITERATIONS + migrate the format;
//! do not lower iterations, do not store the password as-is.
//! Honest limit: this prevents stray clicks, it is not encryption. Admin access
//! or the config file can still kill the process / delete the config.

/// Hash iterations: slows offline guessing from a stolen config file.
const ITERATIONS: u32 = 100_000;
/// Salt hex length (16 bytes) and hash hex (32-byte SHA-256).
const SALT_HEX_LEN: usize = 32;
/// Fixed hash hex length so the storage format can be validated strictly.
const HASH_HEX_LEN: usize = 64;

/// Hash a password with a caller-supplied salt; result is `salt:hash` hex.
/// Salt must be 32 random hex chars (OS RNG). Password is never returned/printed.
pub fn hash_password(password: &str, salt_hex: &str) -> String {
    // Salt is hashed too: the same password on different installs differs.
    let digest = stretch(password, salt_hex);
    // Single-string format so config needs only one `lock` field.
    format!("{salt_hex}:{}", to_hex(&digest))
}

/// True only if the password matches the `salt:hash` storage format.
/// Corrupt format = false (fail-closed), not an error/panic.
pub fn verify(stored: &str, password: &str) -> bool {
    // Split salt/hash; any other shape is rejected outright.
    let Some((salt, expected)) = stored.split_once(':') else {
        return false;
    };
    // Length/hex are checked first so the comparison below is always like-for-like.
    if !valid_format(stored) {
        return false;
    }
    // Recompute with the stored salt, compare constant-time-ish:
    // every byte is always checked, never stopping at the first difference.
    let actual = to_hex(&stretch(password, salt));
    let mut diff = 0u8;
    // Cumulative XOR: zero only if the whole hash is identical.
    for (a, b) in actual.bytes().zip(expected.bytes()) {
        diff |= a ^ b;
    }
    diff == 0
}

/// Valid storage format: `salt:hash`, 32 hex + ':' + 64 lowercase hex.
/// Empty is not valid here; empty means no lock is set yet.
pub fn valid_format(stored: &str) -> bool {
    // Exactly one separator with exact lengths on both sides.
    let Some((salt, hash)) = stored.split_once(':') else {
        return false;
    };
    // Lowercase hex only: the shape hash_password produces.
    salt.len() == SALT_HEX_LEN
        && hash.len() == HASH_HEX_LEN
        && salt.bytes().all(is_lower_hex)
        && hash.bytes().all(is_lower_hex)
}

// Lowercase hex digit; uppercase is rejected so the format stays canonical.
fn is_lower_hex(b: u8) -> bool {
    b.is_ascii_digit() || (b'a'..=b'f').contains(&b)
}

// Stretch: SHA-256(salt || password), then iterate over its digest.
fn stretch(password: &str, salt_hex: &str) -> [u8; 32] {
    // Initial material is salt+password combined; fixed order, do not change.
    let mut input = Vec::with_capacity(salt_hex.len() + password.len());
    input.extend_from_slice(salt_hex.as_bytes());
    input.extend_from_slice(password.as_bytes());
    let mut digest = sha256(&input);
    // Remaining iterations over the raw digest, not hex (cheaper).
    for _ in 1..ITERATIONS {
        digest = sha256(&digest);
    }
    digest
}

// Bytes to lowercase hex, two digits per byte.
fn to_hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    // High nibble then low; unwrap is safe: a nibble is always 0..=15.
    for b in bytes {
        out.push(char::from_digit(u32::from(b >> 4), 16).unwrap());
        out.push(char::from_digit(u32::from(b & 0x0f), 16).unwrap());
    }
    out
}

/// Pure SHA-256 (FIPS 180-4), no external dependencies.
pub fn sha256(input: &[u8]) -> [u8; 32] {
    // Round constants K: cube roots of the first 64 primes.
    const K: [u32; 64] = [
        0x428a_2f98,
        0x7137_4491,
        0xb5c0_fbcf,
        0xe9b5_dba5,
        0x3956_c25b,
        0x59f1_11f1,
        0x923f_82a4,
        0xab1c_5ed5,
        0xd807_aa98,
        0x1283_5b01,
        0x2431_85be,
        0x550c_7dc3,
        0x72be_5d74,
        0x80de_b1fe,
        0x9bdc_06a7,
        0xc19b_f174,
        0xe49b_69c1,
        0xefbe_4786,
        0x0fc1_9dc6,
        0x240c_a1cc,
        0x2de9_2c6f,
        0x4a74_84aa,
        0x5cb0_a9dc,
        0x76f9_88da,
        0x983e_5152,
        0xa831_c66d,
        0xb003_27c8,
        0xbf59_7fc7,
        0xc6e0_0bf3,
        0xd5a7_9147,
        0x06ca_6351,
        0x1429_2967,
        0x27b7_0a85,
        0x2e1b_2138,
        0x4d2c_6dfc,
        0x5338_0d13,
        0x650a_7354,
        0x766a_0abb,
        0x81c2_c92e,
        0x9272_2c85,
        0xa2bf_e8a1,
        0xa81a_664b,
        0xc24b_8b70,
        0xc76c_51a3,
        0xd192_e819,
        0xd699_0624,
        0xf40e_3585,
        0x106a_a070,
        0x19a4_c116,
        0x1e37_6c08,
        0x2748_774c,
        0x34b0_bcb5,
        0x391c_0cb3,
        0x4ed8_aa4a,
        0x5b9c_ca4f,
        0x682e_6ff3,
        0x748f_82ee,
        0x78a5_636f,
        0x84c8_7814,
        0x8cc7_0208,
        0x90be_fffa,
        0xa450_6ceb,
        0xbef9_a3f7,
        0xc671_78f2,
    ];
    // Initial values H: square roots of the first 8 primes.
    let mut h: [u32; 8] = [
        0x6a09_e667,
        0xbb67_ae85,
        0x3c6e_f372,
        0xa54f_f53a,
        0x510e_527f,
        0x9b05_688c,
        0x1f83_d9ab,
        0x5be0_cd19,
    ];
    // Padding: 0x80, zeros, then the 64-bit big-endian bit length at the end.
    let bit_len = (input.len() as u64).wrapping_mul(8);
    let mut msg = Vec::with_capacity(input.len() + 72);
    msg.extend_from_slice(input);
    msg.push(0x80);
    // Zeros until 56 mod 64, leaving 8 bytes for the length.
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());

    // Process per 64-byte block; state h carries across blocks.
    for block in msg.as_chunks::<64>().0 {
        // Message schedule w[0..16] directly from the big-endian block.
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                block[i * 4],
                block[i * 4 + 1],
                block[i * 4 + 2],
                block[i * 4 + 3],
            ]);
        }
        // w[16..64] is expanded with the small sigma functions.
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        // Working variables a..h start from the previous block state.
        let (mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh) =
            (h[0], h[1], h[2], h[3], h[4], h[5], h[6], h[7]);
        // 64 compression rounds; all additions wrap mod 2^32.
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ (!e & g);
            let temp1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);
            // Shift registers; new values enter at a and e.
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        // Add the block result into the state (feed-forward).
        for (slot, value) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
            *slot = slot.wrapping_add(value);
        }
    }
    // Final digest: state in big-endian order.
    let mut out = [0u8; 32];
    for (i, value) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&value.to_be_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_known_vectors() {
        // Official FIPS vectors: "abc" and the empty string.
        assert_eq!(
            to_hex(&sha256(b"abc")),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            to_hex(&sha256(b"")),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }

    #[test]
    fn hash_verify_round_trip() {
        // Fixed dummy salt so the test is deterministic.
        let stored = hash_password("secret-123", "0123456789abcdef0123456789abcdef");
        // Storage format is valid and contains no plaintext.
        assert!(valid_format(&stored));
        assert!(!stored.contains("secret"));
        // Correct password passes, wrong/empty is rejected.
        assert!(verify(&stored, "secret-123"));
        assert!(!verify(&stored, "secret-124"));
        assert!(!verify(&stored, ""));
    }

    #[test]
    fn verify_rejects_bad_format() {
        // Corrupt format fails closed, not a panic/pass.
        assert!(!verify("", "x"));
        assert!(!verify("not-a-format", "x"));
        assert!(!valid_format("zz:yy"));
    }
}
