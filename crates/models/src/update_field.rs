//! How update requests (`PUT`) read each field.
//!
//! In an update body a field can be in three states:
//!
//! | Request body                  | Meaning                 |
//! |-------------------------------|-------------------------|
//! | field left out                | keep the current value  |
//! | `"assigned_to": null`         | clear it                |
//! | `"assigned_to": "<user id>"`  | set it to that value    |
//!
//! A plain `Option<T>` can't tell "left out" from `null` (serde turns both
//! into `None`), so update structs use one of two tools from here:
//!
//! - **The field can be empty** (an Assignee, a Label's colour): use
//!   [`UpdateField<T>`] with `#[serde(default)]`, and
//!   `#[schema(value_type = Option<T>)]` so the OpenAPI spec shows it as
//!   nullable and not required.
//!
//!   ```ignore
//!   #[serde(default)]
//!   #[schema(value_type = Option<Uuid>)]
//!   pub assigned_to: UpdateField<Uuid>,
//!   ```
//!
//! - **The field can't be empty** (a title, a name): keep `Option<T>` (left
//!   out = keep) and refuse `null` with [`reject_null`]. The request then
//!   fails with `422` and a message naming the field, instead of `null`
//!   being quietly ignored. `#[schema(nullable = false)]` keeps `null` out of
//!   the OpenAPI spec.
//!
//!   ```ignore
//!   #[serde(default, deserialize_with = "reject_null")]
//!   #[schema(nullable = false)]
//!   pub title: Option<String>,
//!   ```

use serde::{Deserialize, Deserializer, de::Error as _};

/// An update field that can be cleared. See the [module docs](self).
///
/// Always put `#[serde(default)]` on the field: serde only calls
/// `deserialize` for a field that is present, so `default` is what turns a
/// left-out field into [`UpdateField::Keep`].
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum UpdateField<T> {
    /// Left out of the request: keep the current value.
    #[default]
    Keep,
    /// `null` in the request: remove the value.
    Clear,
    /// A value in the request: set it.
    Set(T),
}

impl<T> UpdateField<T> {
    /// Whether the request changes this field (`Clear` or `Set`).
    pub fn is_change(&self) -> bool {
        !matches!(self, Self::Keep)
    }

    /// The new value: `Some` for `Set`, `None` for `Clear` and `Keep`.
    /// Pair it with [`is_change`](Self::is_change) to tell those two apart.
    pub fn new_value(&self) -> Option<&T> {
        match self {
            Self::Set(value) => Some(value),
            Self::Keep | Self::Clear => None,
        }
    }
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for UpdateField<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(match Option::<T>::deserialize(deserializer)? {
            None => Self::Clear,
            Some(value) => Self::Set(value),
        })
    }
}

/// `deserialize_with` helper for an update field that can't be empty: a
/// value gives `Some`, `null` is an error. Use with `#[serde(default)]` so a
/// left-out field is `None`. See the [module docs](self).
pub fn reject_null<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    match Option::<T>::deserialize(deserializer)? {
        Some(value) => Ok(Some(value)),
        None => Err(D::Error::custom(
            "can't be null; leave the field out to keep its current value",
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, Deserialize)]
    struct Body {
        #[serde(default)]
        clearable: UpdateField<String>,
        #[serde(default, deserialize_with = "reject_null")]
        required: Option<String>,
    }

    fn parse(json: &str) -> Result<Body, serde_json::Error> {
        serde_json::from_str(json)
    }

    #[test]
    fn left_out_keeps() {
        let body = parse("{}").unwrap();
        assert_eq!(body.clearable, UpdateField::Keep);
        assert_eq!(body.required, None);
    }

    #[test]
    fn null_clears_a_clearable_field() {
        let body = parse(r#"{"clearable": null}"#).unwrap();
        assert_eq!(body.clearable, UpdateField::Clear);
    }

    #[test]
    fn value_sets() {
        let body = parse(r#"{"clearable": "a", "required": "b"}"#).unwrap();
        assert_eq!(body.clearable, UpdateField::Set("a".to_string()));
        assert_eq!(body.required.as_deref(), Some("b"));
    }

    #[test]
    fn null_is_refused_for_a_field_that_cant_be_empty() {
        let err = parse(r#"{"required": null}"#).unwrap_err();
        assert!(err.to_string().contains("can't be null"), "{err}");
    }
}
