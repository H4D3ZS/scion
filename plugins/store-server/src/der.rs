//! The two things in DER that no library here tells: which extensions a certificate has, and the bare key in Google's
//! public key.

/// The first element of `input`: its tag, what is in it, and what follows.
fn element(input: &[u8]) -> Option<(u8, &[u8], &[u8])> {
    let (&tag, rest) = input.split_first()?;
    let (&first, rest) = rest.split_first()?;
    let (length, rest) = match first {
        0..=0x7f => (usize::from(first), rest),
        // One to three bytes of length. A certificate is not larger.
        0x81..=0x83 => {
            let (bytes, rest) = rest.split_at_checked(usize::from(first & 0x7f))?;
            (bytes.iter().fold(0, |length, byte| length << 8 | usize::from(*byte)), rest)
        }
        _ => return None,
    };
    let (body, rest) = rest.split_at_checked(length)?;
    Some((tag, body, rest))
}

const SEQUENCE: u8 = 0x30;
const OBJECT_ID: u8 = 0x06;
const BIT_STRING: u8 = 0x03;
/// `extensions [3]` of a TBSCertificate.
const EXTENSIONS: u8 = 0xa3;

/// Whether the certificate has the extension `oid`, given as the bytes of its number. Its library has read the
/// certificate before, so what cannot be read here has none.
pub(crate) fn has_extension(certificate: &[u8], oid: &[u8]) -> bool {
    let find = || -> Option<bool> {
        let (_, certificate, _) = element(certificate).filter(|(tag, ..)| *tag == SEQUENCE)?;
        let (_, mut fields, _) = element(certificate).filter(|(tag, ..)| *tag == SEQUENCE)?;
        let extensions = loop {
            let (tag, body, rest) = element(fields)?;
            if tag == EXTENSIONS {
                break body;
            }
            fields = rest;
        };
        let (_, mut extensions, _) = element(extensions).filter(|(tag, ..)| *tag == SEQUENCE)?;
        while !extensions.is_empty() {
            let (_, extension, rest) = element(extensions)?;
            if element(extension).is_some_and(|(tag, id, _)| tag == OBJECT_ID && id == oid) {
                return Some(true);
            }
            extensions = rest;
        }
        Some(false)
    };
    find().unwrap_or(false)
}

/// The key inside a SubjectPublicKeyInfo: `SEQUENCE { algorithm, BIT STRING { key } }`.
pub(crate) fn bare_key(info: &[u8]) -> Option<&[u8]> {
    let (_, info, _) = element(info).filter(|(tag, _, rest)| *tag == SEQUENCE && rest.is_empty())?;
    let (_, _algorithm, rest) = element(info)?;
    let (_, bits, _) = element(rest).filter(|(tag, ..)| *tag == BIT_STRING)?;
    // The first byte says how many bits at the end do not count. For a key it is none.
    bits.strip_prefix(&[0])
}
