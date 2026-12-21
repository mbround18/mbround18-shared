//! The invalidation payload: `v1:<namespace>:<hex>[,<hex>…]`, ASCII, at most 8,000 bytes.

use crate::Digest;

/// Postgres's limit for a notification payload.
pub const MAX_PAYLOAD: usize = 8_000;
/// Digests per payload; 190 × 33 bytes plus the prefix stays well under [`MAX_PAYLOAD`].
pub const MAX_DIGESTS: usize = 190;

const HEX: &[u8; 16] = b"0123456789abcdef";

/// Payloads announcing `digests` in `namespace`, split under the limits.
pub(crate) fn encode(namespace: &str, digests: &[Digest]) -> Vec<String> {
    digests
        .chunks(MAX_DIGESTS)
        .map(|chunk| {
            let mut out = String::with_capacity(4 + namespace.len() + chunk.len() * 33);
            out.push_str("v1:");
            out.push_str(namespace);
            out.push(':');
            for (i, d) in chunk.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                for b in d.0 {
                    out.push(char::from(HEX[usize::from(b >> 4)]));
                    out.push(char::from(HEX[usize::from(b & 0xf)]));
                }
            }
            out
        })
        .collect()
}

const fn nibble(c: u8) -> Option<u8> {
    match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        _ => None,
    }
}

/// Parse a payload strictly. `None` for anything malformed.
pub(crate) fn decode(payload: &str) -> Option<(&str, Vec<Digest>)> {
    if payload.len() > MAX_PAYLOAD {
        return None;
    }
    let rest = payload.strip_prefix("v1:")?;
    let (namespace, list) = rest.split_once(':')?;
    if namespace.is_empty() || list.is_empty() {
        return None;
    }
    let mut digests = Vec::new();
    for hex in list.split(',') {
        let hex = hex.as_bytes();
        if hex.len() != 32 || digests.len() == MAX_DIGESTS {
            return None;
        }
        let mut d = [0u8; 16];
        for (i, pair) in hex.chunks(2).enumerate() {
            d[i] = (nibble(pair[0])? << 4) | nibble(pair[1])?;
        }
        digests.push(Digest(d));
    }
    Some((namespace, digests))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_splitting() {
        let digests: Vec<Digest> = (0..500u32)
            .map(|i| Digest::of(None, &i.to_be_bytes()))
            .collect();
        let payloads = encode("grants", &digests);
        assert_eq!(payloads.len(), 3);
        let mut back = Vec::new();
        for p in &payloads {
            assert!(p.len() <= MAX_PAYLOAD);
            let (ns, ds) = decode(p).unwrap();
            assert_eq!(ns, "grants");
            back.extend(ds);
        }
        assert_eq!(back, digests);
    }

    #[test]
    fn malformed_payloads_are_refused() {
        let good = encode("g", &[Digest::of(None, b"k")]).remove(0);
        assert!(decode(&good).is_some());
        let too_many = format!("v1:g:{}", vec!["0".repeat(32); 191].join(","));
        for bad in [
            "",
            "v2:g:00",
            "v1:g:",
            "v1::00000000000000000000000000000000",
            "v1:g:0000000000000000000000000000000",
            "v1:g:000000000000000000000000000000000",
            "v1:g:0000000000000000000000000000000G",
            "v1:g:00000000000000000000000000000000,",
            &good.to_uppercase(),
            &too_many,
            &"x".repeat(MAX_PAYLOAD + 1),
        ] {
            assert!(decode(bad).is_none(), "{bad:.60}");
        }
    }
}
