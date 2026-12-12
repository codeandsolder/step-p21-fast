//! Explicit attribute values which may be replaced by a derived expression.
use serde::{Deserialize, Deserializer, de::Visitor};
use std::fmt;

/// A wire-level value or a derived attribute whose value is not serialized.
/// For optional attributes use `AttributeValue<Option<T>>`: `Value(None)`
/// is the unset parameter ($), distinct from `Derived` (*).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AttributeValue<T> {
    Value(T),
    Derived,
}

impl<T> AttributeValue<T> {
    /// Transform a supplied value without evaluating derived expressions.
    ///
    /// # Errors
    /// Propagates errors from the supplied conversion.
    pub fn try_map<U, E>(
        self,
        f: impl FnOnce(T) -> Result<U, E>,
    ) -> Result<AttributeValue<U>, E> {
        match self {
            Self::Value(value) => f(value).map(AttributeValue::Value),
            Self::Derived => Ok(AttributeValue::Derived),
        }
    }
}

pub(crate) const ATTRIBUTE_VALUE_MARKER: &str = "step_p21::AttributeValue";

impl<'de, T: Deserialize<'de>> Deserialize<'de> for AttributeValue<T> {
    fn deserialize<D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Self, D::Error> {
        struct AttributeVisitor<T>(std::marker::PhantomData<T>);
        impl<'de, T: Deserialize<'de>> Visitor<'de> for AttributeVisitor<T> {
            type Value = AttributeValue<T>;

            fn expecting(
                &self,
                formatter: &mut fmt::Formatter<'_>,
            ) -> fmt::Result {
                formatter.write_str("an explicit or derived STEP attribute")
            }

            fn visit_unit<E: serde::de::Error>(self) -> Result<Self::Value, E> {
                Ok(AttributeValue::Derived)
            }

            fn visit_newtype_struct<D: Deserializer<'de>>(
                self,
                deserializer: D,
            ) -> Result<Self::Value, D::Error> {
                T::deserialize(deserializer).map(AttributeValue::Value)
            }
        }
        deserializer.deserialize_newtype_struct(
            ATTRIBUTE_VALUE_MARKER,
            AttributeVisitor(std::marker::PhantomData),
        )
    }
}
