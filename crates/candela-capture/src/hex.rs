//! Bytes as hex text: lowercase without separators in files (`"e0200032"`), and
//! uppercase with spaces for people (`"E0 20 00 32"`).

const DIGITS: &[u8; 16] = b"0123456789abcdef";

/// `[0xE0, 0x20]` → `"e020"`.
pub fn encode(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push(DIGITS[usize::from(b >> 4)] as char);
        s.push(DIGITS[usize::from(b & 0x0F)] as char);
    }
    s
}

/// `"e020"` or `"E020"` → `[0xE0, 0x20]`. Anything else (an odd length, a
/// separator, a non-hex character) is refused.
pub fn decode(s: &str) -> Result<Vec<u8>, String> {
    if !s.len().is_multiple_of(2) {
        return Err(format!("hex text of odd length {}", s.len()));
    }
    let digit = |c: u8| match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        b'A'..=b'F' => Some(c - b'A' + 10),
        _ => None,
    };
    s.as_bytes()
        .chunks_exact(2)
        .map(|pair| match (digit(pair[0]), digit(pair[1])) {
            (Some(h), Some(l)) => Ok((h << 4) | l),
            _ => Err(format!("not hex: {:?}", String::from_utf8_lossy(pair))),
        })
        .collect()
}

/// `[0xE0, 0x20]` → `"E0 20"`, for summaries.
pub fn spaced(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 3);
    for (i, b) in bytes.iter().enumerate() {
        if i > 0 {
            s.push(' ');
        }
        s.push_str(&format!("{b:02X}"));
    }
    s
}

/// Serde: `Vec<u8>` as hex text.
pub mod serde_bytes {
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(bytes: &[u8], s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&super::encode(bytes))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<u8>, D::Error> {
        let text = <std::borrow::Cow<'de, str>>::deserialize(d)?;
        super::decode(&text).map_err(serde::de::Error::custom)
    }
}

/// Serde: `Option<Vec<u8>>` as hex text or nothing.
pub mod serde_opt_bytes {
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(bytes: &Option<Vec<u8>>, s: S) -> Result<S::Ok, S::Error> {
        match bytes {
            Some(b) => s.serialize_str(&super::encode(b)),
            None => s.serialize_none(),
        }
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Vec<u8>>, D::Error> {
        let text = Option::<std::borrow::Cow<'de, str>>::deserialize(d)?;
        text.map(|t| super::decode(&t).map_err(serde::de::Error::custom))
            .transpose()
    }
}

/// Serde: an 8-byte USB setup packet as 16 hex digits, or nothing.
pub mod serde_setup {
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(setup: &Option<[u8; 8]>, s: S) -> Result<S::Ok, S::Error> {
        match setup {
            Some(b) => s.serialize_str(&super::encode(b)),
            None => s.serialize_none(),
        }
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<[u8; 8]>, D::Error> {
        let Some(text) = Option::<std::borrow::Cow<'de, str>>::deserialize(d)? else {
            return Ok(None);
        };
        let bytes = super::decode(&text).map_err(serde::de::Error::custom)?;
        <[u8; 8]>::try_from(bytes.as_slice())
            .map(Some)
            .map_err(|_| {
                serde::de::Error::custom(format!("a setup packet is 8 bytes, not {}", bytes.len()))
            })
    }
}

/// Serde: a USB id (`u16`) as four hex digits, `"1b1c"`.
pub mod serde_id {
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(id: &u16, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&format!("{id:04x}"))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<u16, D::Error> {
        let text = <std::borrow::Cow<'de, str>>::deserialize(d)?;
        if text.is_empty() || text.len() > 4 {
            return Err(serde::de::Error::custom(format!("not a USB id: {text:?}")));
        }
        u16::from_str_radix(&text, 16)
            .map_err(|_| serde::de::Error::custom(format!("not a USB id: {text:?}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_and_refusals() {
        let bytes = [0x00, 0x0F, 0xE0, 0xFF, 0x7A];
        assert_eq!(encode(&bytes), "000fe0ff7a");
        assert_eq!(decode("000fe0ff7a").unwrap(), bytes);
        assert_eq!(decode("000FE0FF7A").unwrap(), bytes);
        assert_eq!(decode("").unwrap(), Vec::<u8>::new());
        assert!(decode("abc").is_err(), "odd length");
        assert!(decode("zz").is_err());
        assert!(decode("e0 20").is_err(), "no separators");
        assert_eq!(spaced(&[0xE0, 0x20, 0x00]), "E0 20 00");
        assert_eq!(spaced(&[]), "");
    }

    #[test]
    fn serde_helpers() {
        #[derive(serde::Serialize, serde::Deserialize, PartialEq, Debug)]
        struct T {
            #[serde(with = "serde_bytes")]
            data: Vec<u8>,
            #[serde(with = "serde_setup", default)]
            setup: Option<[u8; 8]>,
            #[serde(with = "serde_id")]
            vid: u16,
        }
        let t = T {
            data: vec![1, 2],
            setup: Some([0x21, 9, 0, 3, 0, 0, 0x40, 0]),
            vid: 0x1b1c,
        };
        let text = serde_json::to_string(&t).unwrap();
        assert_eq!(
            text,
            r#"{"data":"0102","setup":"2109000300004000","vid":"1b1c"}"#
        );
        assert_eq!(serde_json::from_str::<T>(&text).unwrap(), t);
        assert!(serde_json::from_str::<T>(r#"{"data":"01","setup":"2109","vid":"1b1c"}"#).is_err());
        assert!(serde_json::from_str::<T>(r#"{"data":"01","vid":"12345"}"#).is_err());
    }
}
