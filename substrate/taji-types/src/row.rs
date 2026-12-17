//! A JSON object read member by member, for an enum told apart by its keys:
//! each refusal is that member's own where an untagged derive falls through
//! to another variant or says only that nothing matched.

use serde::de::{DeserializeOwned, Error as _};
use serde_json::{Map, Value};

pub struct Row(Map<String, Value>);

impl Row {
    /// `read` over the object `deserializer` holds, its error the
    /// deserializer's.
    ///
    /// # Errors
    /// Not an object, or what `read` refuses.
    pub fn read<'de, D: serde::Deserializer<'de>, T>(
        deserializer: D,
        read: impl FnOnce(Self) -> serde_json::Result<T>,
    ) -> Result<T, D::Error> {
        let row = Self(serde::Deserialize::deserialize(deserializer)?);
        read(row).map_err(D::Error::custom)
    }

    #[must_use]
    pub fn has(&self, key: &str) -> bool {
        self.0.contains_key(key)
    }

    /// # Errors
    /// `key` absent, or its value not a `T`.
    pub fn take<T: DeserializeOwned>(&mut self, key: &'static str) -> serde_json::Result<T> {
        let value = (self.0.remove(key)).ok_or_else(|| serde_json::Error::missing_field(key))?;
        serde_json::from_value(value)
    }

    /// `None` when absent or null.
    ///
    /// # Errors
    /// Its value not a `T`.
    pub fn opt<T: DeserializeOwned>(&mut self, key: &str) -> serde_json::Result<Option<T>> {
        self.0.remove(key).map_or(Ok(None), serde_json::from_value)
    }

    /// The members not yet taken, read as one `T`.
    ///
    /// # Errors
    /// They are not a `T`.
    pub fn rest<T: DeserializeOwned>(self) -> serde_json::Result<T> {
        serde_json::from_value(Value::Object(self.0))
    }

    /// Nothing left, as a `deny_unknown_fields` derive reads.
    ///
    /// # Errors
    /// A member not taken, named.
    pub fn end(self, expected: &'static [&'static str]) -> serde_json::Result<()> {
        match self.0.keys().next() {
            Some(key) => Err(serde_json::Error::unknown_field(key, expected)),
            None => Ok(()),
        }
    }
}
