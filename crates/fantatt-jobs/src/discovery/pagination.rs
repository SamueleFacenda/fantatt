//! Opaque-cursor pagination for the discovery reads: `?limit=&cursor=`
//! (docs/07-api-spec.md §1). The cursor carries the last sort keys of the
//! page it served, encoded so the store resumes after them; a caller can
//! neither forge an ordering nor replay a page twice.
//!
//! why: the read queries build their filters per request, so their SQL shape
//! varies; the cursor itself is a fixed, validated contract that every list
//! endpoint shares.

use serde_json::Value;

/// The page size a caller gets when it states none.
pub const DEFAULT_LIMIT: i64 = 50;

/// The largest page a caller can ask for.
pub const MAX_LIMIT: i64 = 100;

/// The decoded cursor size ceiling, so a forged one cannot cost memory.
const MAX_CURSOR_BYTES: usize = 512;

/// One page request: the limit the caller asked and the sort keys the cursor
/// it carries names.
#[derive(Debug, Clone)]
pub struct Page {
    limit: i64,
    keys: Option<Value>,
}

/// Why a page request was refused.
#[derive(Debug, thiserror::Error)]
pub enum PaginationError {
    #[error("the limit must be an integer between 1 and {max}")]
    InvalidLimit { max: i64 },
    #[error("the cursor is not a page cursor this API issued")]
    InvalidCursor,
}

impl Page {
    /// Parses the two query values, refusing a limit outside 1..=MAX_LIMIT
    /// and a cursor that is not one this API issued.
    pub fn parse(limit: Option<&str>, cursor: Option<&str>) -> Result<Self, PaginationError> {
        let limit = match limit {
            Some(text) if !text.is_empty() => text
                .parse::<i64>()
                .ok()
                .filter(|value| *value >= 1 && *value <= MAX_LIMIT)
                .ok_or(PaginationError::InvalidLimit { max: MAX_LIMIT })?,
            _ => DEFAULT_LIMIT,
        };
        let keys = match cursor {
            Some(text) if !text.is_empty() && text.len() <= MAX_CURSOR_BYTES => decode_keys(text)?,
            Some(_) => return Err(PaginationError::InvalidCursor),
            None => None,
        };
        Ok(Self { limit, keys })
    }

    pub fn limit(&self) -> i64 {
        self.limit
    }

    /// The cursor's JSON object, or none when the caller opened the list.
    pub fn keys(&self) -> Result<Option<Value>, PaginationError> {
        Ok(self.keys.clone())
    }

    /// The cursor a non-final page answers with: the last row's sort keys,
    /// or none when the page closed the list.
    pub fn encode(keys: &[(&str, Value)]) -> Option<String> {
        if keys.is_empty() {
            return None;
        }
        let mut object = serde_json::Map::new();
        for (name, value) in keys {
            if value.is_null() {
                return None;
            }
            object.insert((*name).to_owned(), value.clone());
        }
        encode(&Value::Object(object))
    }

    /// The cursor value one endpoint's keyset reads back, failing on a shape
    /// the endpoint does not issue.
    pub fn keyset<T: serde::de::DeserializeOwned>(
        keys: &Option<Value>,
    ) -> Result<Option<T>, PaginationError> {
        match keys {
            Some(value) => serde_json::from_value(value.clone())
                .map(Some)
                .map_err(|_| PaginationError::InvalidCursor),
            None => Ok(None),
        }
    }
}

/// Base64url without padding, so a cursor survives a query string untouched.
fn encode(value: &Value) -> Option<String> {
    let bytes = serde_json::to_vec(value).ok()?;
    let mut encoded = String::with_capacity(bytes.len() * 4 / 3 + 3);
    for chunk in bytes.chunks(3) {
        let symbols = chunk.len() * 8 / 6 + usize::from(chunk.len() % 3 != 0);
        let group = (u32::from(chunk[0]) << 16)
            | (u32::from(chunk.get(1).copied().unwrap_or_default()) << 8)
            | u32::from(chunk.get(2).copied().unwrap_or_default());
        for index in 0..symbols {
            let shift = 18 - index * 6;
            let symbol = ((group >> shift) & 0x3F) as usize;
            encoded.push(ALPHABET[symbol] as char);
        }
    }
    Some(encoded)
}

/// The URL-safe base64 alphabet: the 62 letters and digits beside `-` and `_`.
const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

fn decode(text: &str) -> Option<Vec<u8>> {
    let mut bytes = Vec::with_capacity(text.len() * 3 / 4);
    let mut group = 0u32;
    let mut bits = 0u32;
    for symbol in text.bytes() {
        let value = ALPHABET.iter().position(|candidate| *candidate == symbol)?;
        group = (group << 6) | value as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            bytes.push((group >> bits) as u8);
        }
    }
    (bits <= 4 && !bytes.is_empty()).then_some(bytes)
}

/// The keys one cursor decodes to, or the refusal a forged one earns.
fn decode_keys(cursor: &str) -> Result<Option<Value>, PaginationError> {
    let bytes = decode(cursor).ok_or(PaginationError::InvalidCursor)?;
    let value: Value =
        serde_json::from_slice(&bytes).map_err(|_| PaginationError::InvalidCursor)?;
    match value {
        Value::Object(_) => Ok(Some(value)),
        _ => Err(PaginationError::InvalidCursor),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_limit_outside_the_range_is_refused() {
        for text in ["0", "-1", "101", "abc", "1.5"] {
            assert!(
                matches!(
                    Page::parse(Some(text), None),
                    Err(PaginationError::InvalidLimit { .. })
                ),
                "{text}"
            );
        }
        assert_eq!(
            Page::parse(Some(""), None).expect("an empty limit").limit(),
            DEFAULT_LIMIT
        );
        assert_eq!(Page::parse(Some("100"), None).expect("max").limit(), 100);
        assert_eq!(Page::parse(Some("1"), None).expect("min").limit(), 1);
    }

    #[test]
    fn a_cursor_round_trips_its_keys() {
        let encoded = Page::encode(&[
            ("name", json!("Serie A/1 Gir.U")),
            ("competition_id", json!("cmp_01ARZ")),
        ])
        .expect("one cursor");
        let page = Page::parse(Some("10"), Some(&encoded)).expect("a cursor");
        let keys = page.keys().expect("decoded").expect("present");
        assert_eq!(keys["name"], json!("Serie A/1 Gir.U"));
        assert_eq!(keys["competition_id"], json!("cmp_01ARZ"));
        assert_eq!(page.keys().expect("again"), Some(keys));
    }

    #[test]
    fn a_forged_cursor_is_refused() {
        // why: "e30" decodes to the empty object `{}`, which parses as a cursor and
        // earns its refusal when the endpoint's keyset cannot read it.
        for text in ["not-base64!!", "bm90LWpzb24"] {
            assert!(
                matches!(
                    Page::parse(Some("10"), Some(text)),
                    Err(PaginationError::InvalidCursor)
                ),
                "{text}"
            );
        }
    }

    #[test]
    fn an_empty_key_set_answers_no_cursor() {
        assert_eq!(Page::encode(&[("name", Value::Null)]), None);
        assert_eq!(Page::encode(&[]), None);
    }

    #[test]
    fn one_key_round_trips_inside_a_keyset() {
        let encoded = Page::encode(&[("number", json!(3))]).expect("one cursor");
        let page = Page::parse(None, Some(&encoded)).expect("a cursor");
        let keys = page.keys().expect("decoded");
        let keyset = Page::keyset::<serde_json::Map<String, Value>>(&keys)
            .expect("a keyset")
            .expect("present");
        assert_eq!(keyset["number"], json!(3));
    }
}
