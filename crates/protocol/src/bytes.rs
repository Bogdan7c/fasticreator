//! Байты арендованного ресурса.
use base64::{Engine as _, display::Base64Display, engine::general_purpose::STANDARD};
use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error as _};
use std::{borrow::Cow, fmt, ops::Deref, sync::Arc};

/// Кусок ресурса. Копия значения стоит указателя. В тексте сообщения — base64, и пишется он сразу в строку канала:
/// промежуточной копии нет.
#[derive(Clone)]
pub struct Bytes {
    whole: Arc<[u8]>,
    from: usize,
    to: usize,
}

impl Bytes {
    /// Кусок `whole` с байта `from`, не длиннее `most`. Начало за краем даёт пустой кусок.
    ///
    /// Кусок длиной хотя бы в половину целого смотрит в ту же память, меньший берёт свою. Непрочитанный ответ живёт, сколько
    /// медлит клиент, и дольше аренды: так он держит памяти не больше двух своих длин, а не весь ресурс.
    pub fn piece_of(whole: &Arc<[u8]>, from: usize, most: usize) -> Self {
        let from = from.min(whole.len());
        let to = from.saturating_add(most).min(whole.len());
        if (to - from) < whole.len().div_ceil(2) {
            return Self::from(whole[from..to].to_vec());
        }
        Self {
            whole: Arc::clone(whole),
            from,
            to,
        }
    }

    /// Смотрит ли этот кусок в ту же память.
    pub fn is_from(&self, whole: &Arc<[u8]>) -> bool {
        Arc::ptr_eq(&self.whole, whole)
    }
}

impl From<Vec<u8>> for Bytes {
    fn from(bytes: Vec<u8>) -> Self {
        let whole: Arc<[u8]> = bytes.into();
        let to = whole.len();
        Self { whole, from: 0, to }
    }
}

impl Deref for Bytes {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        &self.whole[self.from..self.to]
    }
}

impl PartialEq for Bytes {
    fn eq(&self, other: &Self) -> bool {
        **self == **other
    }
}

/// Самих байтов не печатает: их бывают мегабайты, а в журнале им не место.
impl fmt::Debug for Bytes {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "Bytes({})", self.len())
    }
}

impl Serialize for Bytes {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(&Base64Display::new(self, &STANDARD))
    }
}

impl<'de> Deserialize<'de> for Bytes {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = Cow::<str>::deserialize(deserializer)?;
        let bytes = STANDARD.decode(text.as_bytes()).map_err(D::Error::custom)?;
        Ok(bytes.into())
    }
}

impl JsonSchema for Bytes {
    fn schema_name() -> Cow<'static, str> {
        "Bytes".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({
            "type": "string",
            "contentEncoding": "base64",
            "description": "Байты в base64, с дополнением «=».",
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_piece_survives_the_text() {
        let whole: Arc<[u8]> = (0..=255).collect::<Vec<u8>>().into();
        let piece = Bytes::piece_of(&whole, 250, 100);
        assert_eq!(*piece, [250, 251, 252, 253, 254, 255]);
        assert!(Bytes::piece_of(&whole, 256, 1).is_empty());
        assert!(Bytes::piece_of(&whole, 9_999, 1).is_empty());
        let text = serde_json::to_string(&piece).unwrap();
        assert_eq!(text, "\"+vv8/f7/\"");
        let back: Bytes = serde_json::from_str(&text).unwrap();
        assert_eq!(back, piece);
        assert!(!back.is_from(&whole));
    }

    /// Большой кусок копии не стоит, а маленький не держит за собой весь ресурс.
    #[test]
    fn a_piece_holds_no_more_than_twice_its_length() {
        let whole: Arc<[u8]> = vec![7; 1000].into();
        assert!(Bytes::piece_of(&whole, 0, 1000).is_from(&whole));
        assert!(Bytes::piece_of(&whole, 500, 500).is_from(&whole));
        let small = Bytes::piece_of(&whole, 0, 499);
        assert_eq!(small.len(), 499);
        let held = Arc::downgrade(&whole);
        drop(whole);
        assert!(held.upgrade().is_none(), "кусок удержал весь ресурс");
    }

    #[test]
    fn what_is_not_base64_is_refused() {
        assert!(serde_json::from_str::<Bytes>("\"not base64!\"").is_err());
        assert!(serde_json::from_str::<Bytes>("[1, 2]").is_err());
    }
}
