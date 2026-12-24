//! A Task's estimate: its relative size in story points.

use std::borrow::Cow;
use std::fmt;

use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error as _};
use utoipa::openapi::schema::{ObjectBuilder, Schema, Type};
use utoipa::openapi::{RefOr, Schema as OpenApiSchema};
use utoipa::{PartialSchema, ToSchema};

/// The error for a value that isn't an estimate. The API answers it with
/// `400`, not the usual `422` for a body that doesn't fit its type.
pub const INVALID_ESTIMATE: &str = "estimate must be a number, 0 or more";

/// Story points: any number, 0 or more. A Task without an estimate has no
/// `Estimate` (`None`), rather than a zero one.
///
/// Estimates are only stored and compared, never calculated, so the same
/// number is always the same `f64` and `==` is safe, even for 0.1.
#[derive(Debug, Clone, Copy, PartialEq, sqlx::Type)]
#[sqlx(transparent)]
pub struct Estimate(f64);

impl Estimate {
    /// The estimate of that many story points, if it is an allowed number.
    pub fn new(points: f64) -> Option<Self> {
        // Mirrored by the `tasks_estimate_not_negative` check in the database.
        // Adding 0 turns -0 into 0.
        (points.is_finite() && points >= 0.0).then_some(Self(points + 0.0))
    }

    pub fn points(self) -> f64 {
        self.0
    }
}

/// `3` and `0.5`, never `3.0`. Task History stores this text.
impl fmt::Display for Estimate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// Every whole number up to here is exact in an `f64`.
const MAX_EXACT_INTEGER: f64 = 9_007_199_254_740_992.0;

impl Serialize for Estimate {
    /// Whole numbers are written as `3`, not `3.0`.
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if self.0.fract() == 0.0 && self.0 <= MAX_EXACT_INTEGER {
            serializer.serialize_i64(self.0 as i64)
        } else {
            serializer.serialize_f64(self.0)
        }
    }
}

impl<'de> Deserialize<'de> for Estimate {
    /// Every other value, of any type, fails with [`INVALID_ESTIMATE`].
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        f64::deserialize(deserializer)
            .ok()
            .and_then(Self::new)
            .ok_or_else(|| D::Error::custom(INVALID_ESTIMATE))
    }
}

impl PartialSchema for Estimate {
    fn schema() -> RefOr<OpenApiSchema> {
        Schema::Object(
            ObjectBuilder::new()
                .schema_type(Type::Number)
                .minimum(Some(0.0))
                .description(Some("A Task's relative size in story points."))
                .build(),
        )
        .into()
    }
}

impl ToSchema for Estimate {
    fn name() -> Cow<'static, str> {
        Cow::Borrowed("Estimate")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_any_number_from_0_and_writes_it_back_the_same() {
        for json in [
            "0", "0.1", "0.25", "0.5", "1", "1.3", "13", "100.5", "70000",
        ] {
            let estimate: Estimate = serde_json::from_str(json).unwrap();
            assert_eq!(serde_json::to_string(&estimate).unwrap(), json);
            assert_eq!(estimate.to_string(), json);
        }
    }

    #[test]
    fn writes_minus_0_as_0_and_keeps_huge_numbers() {
        for (json, written) in [("-0.0", "0"), ("1e300", "1e300")] {
            let estimate: Estimate = serde_json::from_str(json).unwrap();
            let value: serde_json::Value = serde_json::to_value(estimate).unwrap();
            assert_eq!(value.as_f64(), written.parse().ok());
            assert!(estimate.points().is_sign_positive());
        }
    }

    #[test]
    fn refuses_anything_else_and_says_what_is_allowed() {
        for json in ["-1", "-0.1", "\"3\"", "true", "[3]", "{}"] {
            let err = serde_json::from_str::<Estimate>(json).unwrap_err();
            assert!(err.to_string().contains(INVALID_ESTIMATE), "{json}: {err}");
        }
    }
}
