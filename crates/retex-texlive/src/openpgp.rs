//! The OpenPGP signatures TeX Live signs its package database with,
//! verified from the specifications (RFC 4880 and RFC 9580): a detached
//! version 4 signature (`texlive.tlpdb.sha512.asc`) by an RSA key, with
//! SHA-512.
//!
//! What TeX Live uses was read from its files: the key in
//! `tlpkg/gpg/pubring.gpg` of an installation is a version 4 RSA key
//! (`0D5E5D9106BAB6BC`, "TeX Live Distribution") with RSA subkeys, one of
//! which (`4CE1877E19438C70`, 2048 bits, flags "sign") makes the
//! signatures: version 4, type 0x01 (a canonical text document), hash
//! SHA-512. The binding signatures that extend the subkeys' expiry are
//! not read: the key is pinned in retex ([`texlive_keys`]), and a new
//! key comes with a new retex.
//!
//! Only what this needs is implemented: ASCII armor, packet headers,
//! version 4 public keys and signatures with RSA (algorithms 1 and 3),
//! SHA-256, SHA-384 and SHA-512, and the PKCS #1 v1.5 check of the
//! signature (RFC 8017, section 8.2.2) with a small big-number modular
//! exponentiation (public data only: its timing reveals nothing).

use sha2::Digest;

/// An RSA public key: modulus and exponent, big-endian.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublicKey {
    n: Vec<u8>,
    e: Vec<u8>,
}

/// Why a signature is not accepted.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    /// The signature file is not an OpenPGP signature.
    #[error("not an OpenPGP signature")]
    Malformed,
    /// A signature of a kind not implemented.
    #[error("unsupported signature: {0}")]
    Unsupported(String),
    /// No key matches: the data or the signature was changed, or another
    /// key made it.
    #[error("the signature does not match the data and the TeX Live key")]
    Bad,
}

/// The TeX Live distribution key, as published in `tlpkg/gpg/` of every
/// installation (its public key and subkey packets only).
pub fn texlive_keys() -> Vec<PublicKey> {
    parse_keyring(include_bytes!("../data/texlive-key.gpg"))
}

/// The RSA keys and subkeys (version 4) of a keyring, binary or armored.
pub fn parse_keyring(data: &[u8]) -> Vec<PublicKey> {
    let bin = binary(data);
    let mut keys = Vec::new();
    for (tag, body) in packets(&bin) {
        if (tag == 6 || tag == 14) && body.len() > 6 && body[0] == 4 && matches!(body[5], 1..=3) {
            let mut r = &body[6..];
            if let (Some(n), Some(e)) = (mpi(&mut r), mpi(&mut r)) {
                keys.push(PublicKey {
                    n: n.to_vec(),
                    e: e.to_vec(),
                });
            }
        }
    }
    keys
}

/// Checks that `signature` (a detached signature, binary or armored) of
/// `data` was made by one of `keys`.
pub fn verify(data: &[u8], signature: &[u8], keys: &[PublicKey]) -> Result<(), Error> {
    let bin = binary(signature);
    let (_, body) = packets(&bin)
        .into_iter()
        .find(|(t, _)| *t == 2)
        .ok_or(Error::Malformed)?;
    let get = |i: usize| body.get(i).copied().ok_or(Error::Malformed);
    if get(0)? != 4 {
        return Err(Error::Unsupported(format!("version {}", get(0)?)));
    }
    let sig_type = get(1)?;
    let algo = get(2)?;
    let hash_algo = get(3)?;
    if !matches!(algo, 1 | 3) {
        return Err(Error::Unsupported(format!("public key algorithm {algo}")));
    }
    let hashed_len = usize::from(get(4)?) << 8 | usize::from(get(5)?);
    let hashed_end = 6 + hashed_len;
    let unhashed_len = usize::from(get(hashed_end)?) << 8 | usize::from(get(hashed_end + 1)?);
    let after = hashed_end + 2 + unhashed_len;
    let left16 = [get(after)?, get(after + 1)?];
    let mut rest = body.get(after + 2..).ok_or(Error::Malformed)?;
    let s = mpi(&mut rest).ok_or(Error::Malformed)?;
    // The signed data: the document (with CR LF line ends for a text
    // signature), then the signature's own fields up to the hashed
    // subpackets, then a trailer.
    let document: std::borrow::Cow<[u8]> = match sig_type {
        0x00 => data.into(),
        0x01 => canonical_text(data).into(),
        t => return Err(Error::Unsupported(format!("signature type {t:#04x}"))),
    };
    let mut trailer = body[..hashed_end].to_vec();
    trailer.extend_from_slice(&[4, 0xff]);
    trailer.extend_from_slice(&(hashed_end as u32).to_be_bytes());
    let (digest, prefix): (Vec<u8>, &[u8]) = match hash_algo {
        8 => (
            sha2::Sha256::new()
                .chain_update(&document)
                .chain_update(&trailer)
                .finalize()
                .to_vec(),
            &[
                0x30, 0x31, 0x30, 0x0d, 0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02,
                0x01, 0x05, 0x00, 0x04, 0x20,
            ],
        ),
        9 => (
            sha2::Sha384::new()
                .chain_update(&document)
                .chain_update(&trailer)
                .finalize()
                .to_vec(),
            &[
                0x30, 0x41, 0x30, 0x0d, 0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02,
                0x02, 0x05, 0x00, 0x04, 0x30,
            ],
        ),
        10 => (
            sha2::Sha512::new()
                .chain_update(&document)
                .chain_update(&trailer)
                .finalize()
                .to_vec(),
            &[
                0x30, 0x51, 0x30, 0x0d, 0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02,
                0x03, 0x05, 0x00, 0x04, 0x40,
            ],
        ),
        h => return Err(Error::Unsupported(format!("hash algorithm {h}"))),
    };
    if digest[..2] != left16 {
        return Err(Error::Bad);
    }
    for key in keys {
        let k = key.n.len();
        let Some(em) = rsa_public(s, key) else {
            continue;
        };
        // EMSA-PKCS1-v1_5: 00 01 FF..FF 00 DigestInfo.
        let t_len = prefix.len() + digest.len();
        if k < t_len + 11 {
            continue;
        }
        let mut expected = vec![0xff; k];
        expected[0] = 0;
        expected[1] = 1;
        expected[k - t_len - 1] = 0;
        expected[k - t_len..k - digest.len()].copy_from_slice(prefix);
        expected[k - digest.len()..].copy_from_slice(&digest);
        if em == expected {
            return Ok(());
        }
    }
    Err(Error::Bad)
}

/// A text document as a text signature hashes it: every line end CR LF.
fn canonical_text(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() + data.len() / 32);
    let mut prev = 0u8;
    for &b in data {
        if b == b'\n' && prev != b'\r' {
            out.push(b'\r');
        }
        out.push(b);
        prev = b;
    }
    out
}

/// The packets of `data`: (tag, body). Stops at the first malformed one.
fn packets(data: &[u8]) -> Vec<(u8, &[u8])> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < data.len() {
        let c = data[i];
        if c & 0x80 == 0 {
            break;
        }
        let (tag, header, len) = if c & 0x40 != 0 {
            // New format (RFC 9580, section 4.2.1); partial lengths are
            // not used for keys and signatures.
            let Some(&l) = data.get(i + 1) else { break };
            match l {
                0..=191 => (c & 0x3f, 2, usize::from(l)),
                192..=223 => {
                    let Some(&l2) = data.get(i + 2) else { break };
                    (
                        c & 0x3f,
                        3,
                        ((usize::from(l) - 192) << 8) + usize::from(l2) + 192,
                    )
                }
                255 => {
                    let Some(b) = data.get(i + 2..i + 6) else {
                        break;
                    };
                    (
                        c & 0x3f,
                        6,
                        u32::from_be_bytes([b[0], b[1], b[2], b[3]]) as usize,
                    )
                }
                _ => break,
            }
        } else {
            let header = match c & 3 {
                0 => 2,
                1 => 3,
                2 => 5,
                _ => break,
            };
            let Some(b) = data.get(i + 1..i + header) else {
                break;
            };
            let len = b.iter().fold(0usize, |a, &x| a << 8 | usize::from(x));
            ((c >> 2) & 0x0f, header, len)
        };
        let Some(body) = data.get(i + header..i + header + len) else {
            break;
        };
        out.push((tag, body));
        i += header + len;
    }
    out
}

/// Reads a multiprecision integer: a 16-bit bit count and the bytes.
fn mpi<'a>(r: &mut &'a [u8]) -> Option<&'a [u8]> {
    let bits = usize::from(*r.first()?) << 8 | usize::from(*r.get(1)?);
    let len = bits.div_ceil(8);
    let v = r.get(2..2 + len)?;
    *r = &r[2 + len..];
    Some(v)
}

/// `data` without ASCII armor: the binary packets.
fn binary(data: &[u8]) -> Vec<u8> {
    if data.first().is_some_and(|b| b & 0x80 != 0) {
        return data.to_vec();
    }
    dearmor(&String::from_utf8_lossy(data)).unwrap_or_default()
}

/// Decodes ASCII armor (RFC 9580, section 6), checking its CRC-24 when
/// there is one.
pub fn dearmor(text: &str) -> Option<Vec<u8>> {
    let mut lines = text.lines().map(str::trim_end);
    lines.find(|l| l.starts_with("-----BEGIN PGP "))?;
    // Header lines, up to an empty line.
    let mut body = String::new();
    let mut in_headers = true;
    let mut crc = None;
    for l in lines {
        if l.starts_with("-----END PGP ") {
            break;
        }
        if in_headers {
            if l.is_empty() {
                in_headers = false;
            } else if !l.contains(": ") {
                // No headers at all.
                in_headers = false;
                body.push_str(l);
            }
            continue;
        }
        if let Some(c) = l.strip_prefix('=') {
            crc = base64(c);
            continue;
        }
        body.push_str(l);
    }
    let data = base64(&body)?;
    if let Some(c) = crc {
        let want = c.iter().fold(0u32, |a, &b| a << 8 | u32::from(b));
        if c.len() != 3 || crc24(&data) != want {
            return None;
        }
    }
    Some(data)
}

fn base64(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0);
    for c in s.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => break,
            b' ' | b'\t' | b'\r' | b'\n' => continue,
            _ => return None,
        };
        acc = acc << 6 | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Some(out)
}

fn crc24(data: &[u8]) -> u32 {
    let mut crc: u32 = 0xb704ce;
    for &b in data {
        crc ^= u32::from(b) << 16;
        for _ in 0..8 {
            crc <<= 1;
            if crc & 0x0100_0000 != 0 {
                crc ^= 0x0186_4cfb;
            }
        }
    }
    crc & 0x00ff_ffff
}

/// `s^e mod n` as bytes of the modulus's length, or `None` if `s` is
/// not less than `n`.
fn rsa_public(s: &[u8], key: &PublicKey) -> Option<Vec<u8>> {
    let limbs = key.n.len().div_ceil(8);
    let n = Big::from_be(&key.n, limbs);
    let s = Big::from_be(s, limbs);
    if s.cmp(&n) != std::cmp::Ordering::Less || n.is_zero() {
        return None;
    }
    let mut result = Big::one(limbs);
    for bit in bits_msb_first(&key.e) {
        result = result.mul_mod(&result, &n);
        if bit {
            result = result.mul_mod(&s, &n);
        }
    }
    Some(result.to_be(key.n.len()))
}

fn bits_msb_first(bytes: &[u8]) -> impl Iterator<Item = bool> + '_ {
    bytes
        .iter()
        .flat_map(|&b| (0..8).rev().map(move |i| b >> i & 1 == 1))
        .skip_while(|b| !b)
}

/// A non-negative number in little-endian 64-bit limbs, of a fixed
/// number of limbs.
#[derive(Clone)]
struct Big(Vec<u64>);

impl Big {
    fn from_be(bytes: &[u8], limbs: usize) -> Big {
        let mut v = vec![0u64; limbs.max(bytes.len().div_ceil(8))];
        for (i, &b) in bytes.iter().rev().enumerate() {
            v[i / 8] |= u64::from(b) << (8 * (i % 8));
        }
        Big(v)
    }

    fn one(limbs: usize) -> Big {
        let mut v = vec![0u64; limbs];
        v[0] = 1;
        Big(v)
    }

    fn is_zero(&self) -> bool {
        self.0.iter().all(|&l| l == 0)
    }

    fn to_be(&self, len: usize) -> Vec<u8> {
        let mut out = vec![0u8; len];
        for (i, o) in out.iter_mut().rev().enumerate() {
            *o = (self.0[i / 8] >> (8 * (i % 8))) as u8;
        }
        out
    }

    fn cmp(&self, other: &Big) -> std::cmp::Ordering {
        let len = self.0.len().max(other.0.len());
        for i in (0..len).rev() {
            let a = self.0.get(i).copied().unwrap_or(0);
            let b = other.0.get(i).copied().unwrap_or(0);
            if a != b {
                return a.cmp(&b);
            }
        }
        std::cmp::Ordering::Equal
    }

    /// `self -= other`, assuming `self >= other` (or a carry beyond).
    fn sub(&mut self, other: &Big) {
        let mut borrow = 0u64;
        for (a, &b) in self.0.iter_mut().zip(&other.0) {
            let (d1, o1) = a.overflowing_sub(b);
            let (d2, o2) = d1.overflowing_sub(borrow);
            *a = d2;
            borrow = u64::from(o1 || o2);
        }
    }

    /// `self = 2 * self`; returns the bit shifted out.
    fn double(&mut self) -> bool {
        let mut carry = 0u64;
        for a in &mut self.0 {
            let next = *a >> 63;
            *a = *a << 1 | carry;
            carry = next;
        }
        carry == 1
    }

    /// `self += other`; returns the carry out.
    fn add(&mut self, other: &Big) -> bool {
        let mut carry = 0u64;
        for (a, &b) in self.0.iter_mut().zip(&other.0) {
            let (s1, o1) = a.overflowing_add(b);
            let (s2, o2) = s1.overflowing_add(carry);
            *a = s2;
            carry = u64::from(o1 || o2);
        }
        carry == 1
    }

    /// `self * other mod n`, for `self, other < n`: shifts and adds, one
    /// bit of `other` at a time.
    fn mul_mod(&self, other: &Big, n: &Big) -> Big {
        let mut r = Big(vec![0; n.0.len()]);
        for i in (0..other.0.len() * 64).rev() {
            let carry = r.double();
            if carry || r.cmp(n) != std::cmp::Ordering::Less {
                r.sub(n);
            }
            if other.0[i / 64] >> (i % 64) & 1 == 1 {
                let carry = r.add(self);
                if carry || r.cmp(n) != std::cmp::Ordering::Less {
                    r.sub(n);
                }
            }
        }
        r
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHA512: &[u8] = include_bytes!("../testdata/tlnet-2026-11-02.tlpdb.sha512");
    const ASC: &[u8] = include_bytes!("../testdata/tlnet-2026-11-02.tlpdb.sha512.asc");

    #[test]
    fn the_texlive_key() {
        // The primary key and two subkeys.
        let keys = texlive_keys();
        assert_eq!(keys.len(), 3);
        assert!(keys.iter().all(|k| k.e == [1, 0, 1]));
    }

    #[test]
    fn tlnet_s_signature() {
        // tlnet's texlive.tlpdb.sha512 and its signature, as fetched on
        // 2026-11-02 (gpgv accepts them with TeX Live's keyring).
        assert_eq!(verify(SHA512, ASC, &texlive_keys()), Ok(()));
    }

    #[test]
    fn changed_data_or_signature() {
        let keys = texlive_keys();
        let mut data = SHA512.to_vec();
        data[0] ^= 1;
        assert_eq!(verify(&data, ASC, &keys), Err(Error::Bad));
        // The armor's checksum catches a changed signature.
        let text = String::from_utf8_lossy(ASC).replace("Qu", "Qv");
        assert_eq!(
            verify(SHA512, text.as_bytes(), &keys),
            Err(Error::Malformed)
        );
        // A changed signature value, with its armor recomputed.
        let mut bin = dearmor(&String::from_utf8_lossy(ASC)).unwrap();
        let last = bin.len() - 1;
        bin[last] ^= 1;
        assert_eq!(verify(SHA512, &bin, &keys), Err(Error::Bad));
        // Another key.
        assert_eq!(verify(SHA512, ASC, &[]), Err(Error::Bad));
    }

    #[test]
    fn text_documents_end_lines_with_cr_lf() {
        assert_eq!(canonical_text(b"a\nb\r\nc"), b"a\r\nb\r\nc");
    }

    #[test]
    fn small_numbers() {
        // 4^13 mod 497 = 445.
        let key = PublicKey {
            n: 497u16.to_be_bytes().to_vec(),
            e: vec![13],
        };
        assert_eq!(rsa_public(&[4], &key), Some(445u16.to_be_bytes().to_vec()));
        assert_eq!(rsa_public(&497u16.to_be_bytes(), &key), None);
    }
}
