//! Rewrites the version of a built Android package in place: the protocol-buffer manifest of an
//! `.aab`, or the binary XML manifest of an `.apk`.

/// Resource ID of `android:versionCode`.
const VERSION_CODE: u32 = 0x0101_021b;
/// Resource ID of `android:versionName`.
const VERSION_NAME: u32 = 0x0101_021c;

/// Sets the version in an `.aab`'s `base/manifest/AndroidManifest.xml` (an `aapt.pb.XmlNode`).
pub fn set_bundle_version(manifest: &[u8], code: u32, name: &str) -> Result<Vec<u8>, String> {
    let mut patched = 0;
    let out = rewrite(manifest, &mut |field| {
        // XmlNode.element
        if field.number != 1 {
            return Ok(None);
        }
        rewrite(field.value, &mut |field| {
            // XmlElement.attribute
            if field.number != 4 {
                return Ok(None);
            }
            let resource_id = fields(field.value)?
                .iter()
                .find(|f| f.number == 5 && f.wire == 0)
                .map(|f| varint(f.value).map(|(value, _)| value))
                .transpose()?;
            let (text, item) = match resource_id.map(u32::try_from) {
                // Item.prim, holding Primitive.int_decimal_value
                Some(Ok(VERSION_CODE)) => {
                    let mut primitive = Vec::new();
                    put_varint(&mut primitive, 6 << 3);
                    put_varint(&mut primitive, u64::from(code));
                    (code.to_string(), message(7, &primitive))
                }
                // Item.str, holding String.value
                Some(Ok(VERSION_NAME)) => (name.to_string(), message(2, &message(1, name.as_bytes()))),
                _ => return Ok(None),
            };
            patched += 1;
            rewrite(field.value, &mut |field| {
                Ok(match field.number {
                    3 => Some(text.clone().into_bytes()),
                    6 => Some(item.clone()),
                    _ => None,
                })
            })
            .map(Some)
        })
        .map(Some)
    })?;
    if patched == 2 {
        Ok(out)
    } else {
        Err("the bundle's manifest does not declare versionCode and versionName".to_string())
    }
}

/// Sets `versionCode` in an `.apk`'s binary `AndroidManifest.xml`.
pub fn set_apk_version_code(manifest: &[u8], code: u32) -> Result<Vec<u8>, String> {
    const RESOURCE_MAP: u16 = 0x0180;
    const START_ELEMENT: u16 = 0x0102;
    const ATTRIBUTE_LEN: usize = 20;

    let truncated = || "the APK's manifest is truncated".to_string();
    let u16_at = |at: usize| -> Result<u16, String> {
        let bytes = manifest.get(at..).and_then(|rest| rest.first_chunk::<2>());
        bytes.map(|b| u16::from_le_bytes(*b)).ok_or_else(truncated)
    };
    let u32_at = |at: usize| -> Result<u32, String> {
        let bytes = manifest.get(at..).and_then(|rest| rest.first_chunk::<4>());
        bytes.map(|b| u32::from_le_bytes(*b)).ok_or_else(truncated)
    };

    let mut chunk = usize::from(u16_at(2)?);
    let mut resource_ids = Vec::new();
    while chunk < manifest.len() {
        let (kind, header) = (u16_at(chunk)?, usize::from(u16_at(chunk + 2)?));
        let size = u32_at(chunk + 4)? as usize;
        if size < 8 {
            return Err(truncated());
        }
        if kind == RESOURCE_MAP {
            let ids = (chunk + header..chunk.saturating_add(size)).step_by(4);
            resource_ids = ids.map(u32_at).collect::<Result<_, _>>()?;
        } else if kind == START_ELEMENT {
            // The first element is <manifest>.
            let extension = chunk + header;
            let first = extension + usize::from(u16_at(extension + 8)?);
            for index in 0..usize::from(u16_at(extension + 12)?) {
                let attribute = first + index * ATTRIBUTE_LEN;
                let name = u32_at(attribute + 4)? as usize;
                if resource_ids.get(name) == Some(&VERSION_CODE) {
                    u32_at(attribute + 16)?;
                    let mut out = manifest.to_vec();
                    out[attribute + 16..attribute + 20].copy_from_slice(&code.to_le_bytes());
                    return Ok(out);
                }
            }
            break;
        }
        chunk = chunk.saturating_add(size);
    }
    Err("the APK's manifest does not declare versionCode".to_string())
}

/// One protocol-buffer field. `value` excludes the key and length.
struct Field<'a> {
    number: u64,
    wire: u64,
    value: &'a [u8],
}

fn fields(mut bytes: &[u8]) -> Result<Vec<Field<'_>>, String> {
    let mut out = Vec::new();
    while !bytes.is_empty() {
        let (key, read) = varint(bytes)?;
        bytes = &bytes[read..];
        let (skip, len) = match key & 7 {
            0 => (0, varint(bytes)?.1),
            1 => (0, 8),
            2 => {
                let (len, read) = varint(bytes)?;
                (read, usize::try_from(len).map_err(|_| malformed())?)
            }
            5 => (0, 4),
            _ => return Err(malformed()),
        };
        let value = bytes[skip..].get(..len).ok_or_else(malformed)?;
        out.push(Field {
            number: key >> 3,
            wire: key & 7,
            value,
        });
        bytes = &bytes[skip + len..];
    }
    Ok(out)
}

/// Gives the new contents of a field, or `None` to keep it.
type Replace<'a> = dyn FnMut(&Field<'_>) -> Result<Option<Vec<u8>>, String> + 'a;

/// Copies a message, replacing each nested field for which `replace` returns new contents.
fn rewrite(
    bytes: &[u8],
    replace: &mut Replace<'_>,
) -> Result<Vec<u8>, String> {
    const NESTED: u64 = 2;
    let mut out = Vec::with_capacity(bytes.len() + 16);
    for field in fields(bytes)? {
        let replacement = if field.wire == NESTED { replace(&field)? } else { None };
        let value = replacement.as_deref().unwrap_or(field.value);
        put_varint(&mut out, (field.number << 3) | field.wire);
        if field.wire == NESTED {
            put_varint(&mut out, value.len() as u64);
        }
        out.extend_from_slice(value);
    }
    Ok(out)
}

fn message(number: u64, value: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    put_varint(&mut out, (number << 3) | 2);
    put_varint(&mut out, value.len() as u64);
    out.extend_from_slice(value);
    out
}

fn malformed() -> String {
    "the bundle's manifest is malformed".to_string()
}

/// Reads a varint, returning it and its length.
fn varint(bytes: &[u8]) -> Result<(u64, usize), String> {
    let mut value = 0u64;
    for (index, byte) in bytes.iter().take(10).enumerate() {
        value |= u64::from(byte & 0x7f) << (7 * index);
        if byte & 0x80 == 0 {
            return Ok((value, index + 1));
        }
    }
    Err(malformed())
}

fn put_varint(out: &mut Vec<u8>, mut value: u64) {
    while value >= 0x80 {
        out.push((value as u8 & 0x7f) | 0x80);
        value >>= 7;
    }
    out.push(value as u8);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn attribute(resource_id: u32, value: &str, item: Option<Vec<u8>>) -> Vec<u8> {
        let mut out = message(3, value.as_bytes());
        put_varint(&mut out, 5 << 3);
        put_varint(&mut out, u64::from(resource_id));
        out.extend(item.map(|item| message(6, &item)).unwrap_or_default());
        message(4, &out)
    }

    fn bundle(code: u32, name: &str) -> Vec<u8> {
        let mut primitive = Vec::new();
        put_varint(&mut primitive, 6 << 3);
        put_varint(&mut primitive, u64::from(code));
        let mut element = message(3, b"manifest");
        element.extend(attribute(VERSION_CODE, &code.to_string(), Some(message(7, &primitive))));
        element.extend(attribute(VERSION_NAME, name, None));
        element.extend(attribute(0x0101_0003, "untouched", None));
        message(1, &element)
    }

    #[test]
    fn bundle_version_is_replaced_and_nothing_else_is() {
        let patched = set_bundle_version(&bundle(1, "0.1.0"), 70_000, "12.34.56").unwrap();
        assert_eq!(patched, bundle(70_000, "12.34.56"));
    }

    #[test]
    fn malformed_bundle_manifests_are_errors() {
        let good = bundle(1, "0.1.0");
        for len in 0..good.len() {
            assert!(set_bundle_version(&good[..len], 2, "1").is_err(), "{len}");
        }
        assert!(set_bundle_version(&message(1, b""), 2, "1").is_err());
    }

    fn apk(code: u32) -> Vec<u8> {
        let mut body = Vec::new();
        for word in [0x0008_0180u32, 16, 0x0101_0003, VERSION_CODE] {
            body.extend(word.to_le_bytes());
        }
        // START_ELEMENT: 16-byte header, 20-byte extension, two attributes.
        for word in [0x0010_0102u32, 16 + 20 + 40, 1, u32::MAX, u32::MAX, 0] {
            body.extend(word.to_le_bytes());
        }
        for half in [20u16, 20, 2, 0, 0, 0] {
            body.extend(half.to_le_bytes());
        }
        for (name, data) in [(0u32, 99u32), (1, code)] {
            for word in [0, name, u32::MAX, 0x1000_0008, data] {
                body.extend(word.to_le_bytes());
            }
        }
        let mut out = Vec::from(0x0008_0003u32.to_le_bytes());
        out.extend((body.len() as u32 + 8).to_le_bytes());
        out.extend(body);
        out
    }

    #[test]
    fn apk_version_code_is_replaced_and_nothing_else_is() {
        assert_eq!(set_apk_version_code(&apk(1), 70_000).unwrap(), apk(70_000));
    }

    #[test]
    fn malformed_apk_manifests_are_errors() {
        let good = apk(1);
        for len in 0..good.len() {
            assert!(set_apk_version_code(&good[..len], 2).is_err(), "{len}");
        }
    }
}
