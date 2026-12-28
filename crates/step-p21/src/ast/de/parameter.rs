use super::{RecordDeserializer, record::deserialize_named_struct};
use crate::ast::Parameter;
use serde::{
    de::{self, IntoDeserializer},
    forward_to_deserialize_any,
};

impl<'de> de::Deserializer<'de> for &'de Parameter {
    type Error = crate::error::Error;

    forward_to_deserialize_any! {
        i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string
        bytes byte_buf seq tuple
        tuple_struct map enum identifier ignored_any
    }

    fn deserialize_any<V>(self, visitor: V) -> Result<V::Value, Self::Error>
    where
        V: de::Visitor<'de>,
    {
        match self {
            Parameter::Typed { keyword, parameter } => {
                visitor.visit_map(RecordDeserializer::new(keyword, parameter))
            }
            Parameter::Integer(val) => visitor.visit_i64(*val),
            Parameter::Real(val) => visitor.visit_f64(*val),
            Parameter::String(val) => visitor.visit_borrowed_str(val),
            Parameter::Binary(_) => {
                Err(crate::error::Error::DomainShape("BINARY newtype"))
            }
            Parameter::List(params) => de::Deserializer::deserialize_any(
                SeqDeserializer::new(params),
                visitor,
            ),
            Parameter::Ref(name) => visitor.visit_enum(name),
            Parameter::NotProvided => visitor.visit_none(),
            Parameter::Omitted => {
                Err(crate::error::Error::UnexpectedDerivedParameter)
            }
            Parameter::Enumeration(variant) => {
                visitor.visit_enum(de::value::BorrowedStrDeserializer::<
                    Self::Error,
                >::new(variant))
            }
        }
    }

    fn deserialize_struct<V>(
        self,
        name: &'static str,
        fields: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Self::Error>
    where
        V: de::Visitor<'de>,
    {
        if let Parameter::Typed { keyword, parameter } = self {
            deserialize_named_struct(keyword, parameter, name, fields, visitor)
        } else {
            self.deserialize_any(visitor)
        }
    }

    fn deserialize_newtype_struct<V>(
        self,
        name: &'static str,
        visitor: V,
    ) -> Result<V::Value, Self::Error>
    where
        V: de::Visitor<'de>,
    {
        if name == crate::primitive::BINARY_MARKER {
            if let Parameter::Binary(binary) = self {
                return visitor.visit_seq(BinaryAccess { binary, state: 0 });
            }
            return Err(crate::error::Error::DomainShape("binary"));
        }
        if name == crate::primitive::ATTRIBUTE_VALUE_MARKER
            && matches!(self, Parameter::Omitted)
        {
            visitor.visit_unit()
        } else if name == crate::tables::DEFINED_PLACEHOLDER_MARKER {
            if let Parameter::Ref(reference) = self {
                visitor.visit_enum(reference)
            } else {
                visitor.visit_newtype_struct(self)
            }
        } else if let Parameter::Typed { keyword, parameter } = self
            && keyword.as_ref() == name
        {
            visitor.visit_newtype_struct(parameter.as_ref())
        } else {
            visitor.visit_newtype_struct(self)
        }
    }

    fn deserialize_unit<V>(self, visitor: V) -> Result<V::Value, Self::Error>
    where
        V: de::Visitor<'de>,
    {
        if matches!(self, Parameter::NotProvided) {
            visitor.visit_unit()
        } else {
            self.deserialize_any(visitor)
        }
    }

    fn deserialize_unit_struct<V>(
        self,
        _name: &'static str,
        visitor: V,
    ) -> Result<V::Value, Self::Error>
    where
        V: de::Visitor<'de>,
    {
        self.deserialize_unit(visitor)
    }

    fn deserialize_bool<V>(self, visitor: V) -> Result<V::Value, Self::Error>
    where
        V: de::Visitor<'de>,
    {
        if let Parameter::Enumeration(variant) = self {
            match variant.as_str() {
                "T" => visitor.visit_bool(true),
                "F" => visitor.visit_bool(false),
                _ => Err(crate::error::Error::DomainShape(
                    "BOOLEAN (.T. or .F.)",
                )),
            }
        } else {
            self.deserialize_any(visitor)
        }
    }

    fn deserialize_option<V>(self, visitor: V) -> Result<V::Value, Self::Error>
    where
        V: de::Visitor<'de>,
    {
        if matches!(self, Parameter::NotProvided) {
            visitor.visit_none()
        } else {
            visitor.visit_some(self)
        }
    }
}

struct BinaryAccess<'a> {
    binary: &'a crate::primitive::Binary,
    state: u8,
}

impl<'de> de::SeqAccess<'de> for BinaryAccess<'_> {
    type Error = crate::error::Error;

    fn next_element_seed<T: de::DeserializeSeed<'de>>(
        &mut self,
        seed: T,
    ) -> Result<Option<T::Value>, Self::Error> {
        let state = self.state;
        if state >= 2 {
            return Ok(None);
        }
        self.state += 1;
        if state == 0 {
            seed.deserialize(self.binary.bit_len().into_deserializer())
                .map(Some)
        } else {
            seed.deserialize(de::value::SeqDeserializer::new(
                self.binary.bytes().iter().copied(),
            ))
            .map(Some)
        }
    }

    fn size_hint(&self) -> Option<usize> {
        Some(usize::from(2 - self.state))
    }
}

// A borrowed AST parameter is already a Serde deserializer. Expose that
// through the standard adapter so noncontiguous parameter slices can be
// streamed directly into typed holders, without cloning nested aggregates.
impl<'de> IntoDeserializer<'de, crate::error::Error> for &'de Parameter {
    type Deserializer = Self;

    fn into_deserializer(self) -> Self::Deserializer {
        self
    }
}

/// A Serde deserializer for a borrowed contiguous slice of STEP parameters.
/// Use the standard Serde iterator adapter on `&Parameter` to decode
/// noncontiguous slices without copying.
///
/// ```
/// use serde::{Deserialize, de::SeqAccess};
/// use step_p21::ast::{Parameter, de::SeqDeserializer};
///
/// const EMPTY: SeqDeserializer<'static> = SeqDeserializer::new(&[]);
/// assert_eq!(EMPTY.size_hint(), Some(0));
/// let values = [Parameter::Integer(3), Parameter::Integer(4)];
/// let pair = <(i64, i64)>::deserialize(SeqDeserializer::new(&values))?;
/// assert_eq!(pair, (3, 4));
/// assert!(<(i64,)>::deserialize(SeqDeserializer::new(&values)).is_err());
/// # Ok::<(), step_p21::error::Error>(())
/// ```
#[derive(Debug)]
pub struct SeqDeserializer<'p> {
    remaining: &'p [Parameter],
}

impl<'de> SeqDeserializer<'de> {
    #[must_use = "the constructed sequence deserializer must be used"]
    pub const fn new(parameters: &'de [Parameter]) -> Self {
        Self {
            remaining: parameters,
        }
    }
}

impl<'de> de::Deserializer<'de> for SeqDeserializer<'de> {
    type Error = crate::error::Error;

    forward_to_deserialize_any! {
        bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string
        bytes byte_buf option unit unit_struct newtype_struct seq tuple
        struct tuple_struct map enum identifier ignored_any
    }

    fn deserialize_any<V>(self, visitor: V) -> Result<V::Value, Self::Error>
    where
        V: de::Visitor<'de>,
    {
        de::Deserializer::deserialize_any(
            de::value::SeqDeserializer::<_, Self::Error>::new(
                self.remaining.iter(),
            ),
            visitor,
        )
    }
}

impl<'de> de::SeqAccess<'de> for SeqDeserializer<'de> {
    type Error = crate::error::Error;

    fn size_hint(&self) -> Option<usize> {
        Some(self.remaining.len())
    }

    fn next_element_seed<T>(
        &mut self,
        seed: T,
    ) -> Result<Option<T::Value>, Self::Error>
    where
        T: de::DeserializeSeed<'de>,
    {
        let Some((parameter, remaining)) = self.remaining.split_first() else {
            return Ok(None);
        };
        let value = seed.deserialize(parameter)?;
        self.remaining = remaining;
        Ok(Some(value))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::de::SeqAccess;

    #[test]
    fn tuple_array_and_positional_struct_reject_extra_values() {
        use serde::Deserialize;

        #[derive(Debug, Deserialize)]
        struct Pair {
            x: i64,
            y: i64,
        }
        let extra: Parameter = "(1,2,3)".parse().unwrap();
        assert!(<(i64, i64)>::deserialize(&extra).is_err());
        assert!(<[i64; 2]>::deserialize(&extra).is_err());
        assert!(Pair::deserialize(&extra).is_err());
        let valid: Parameter = "(1,2)".parse().unwrap();
        assert_eq!(<(i64, i64)>::deserialize(&valid).unwrap(), (1, 2));
        let pair = Pair::deserialize(&valid).unwrap();
        assert_eq!((pair.x, pair.y), (1, 2));
    }

    #[test]
    fn borrowed_strings_and_named_record_keys_reference_the_ast() {
        use serde::Deserialize;

        let parameter: Parameter = "'hello'".parse().unwrap();
        let Parameter::String(stored) = &parameter else {
            panic!("expected string")
        };
        let decoded = <&str>::deserialize(&parameter).unwrap();
        assert!(std::ptr::eq(decoded, stored.as_str()));

        let record: crate::ast::Record = "A('world')".parse().unwrap();
        let map =
            std::collections::HashMap::<&str, Vec<&str>>::deserialize(&record)
                .unwrap();
        let (key, values) = map.into_iter().next().unwrap();
        assert!(std::ptr::eq(key, record.name.as_str()));
        assert_eq!(values, ["world"]);
    }

    #[test]
    fn transparent_newtypes_and_units_round_trip() {
        use serde::{Deserialize, Serialize};
        #[derive(Debug, PartialEq, Serialize, Deserialize)]
        struct Length(i64);
        #[derive(Debug, PartialEq, Serialize, Deserialize)]
        struct Marker;
        #[derive(Debug, PartialEq, Serialize, Deserialize)]
        struct Values {
            length: Length,
            marker: Marker,
            unit: (),
        }
        let value = Values {
            length: Length(42),
            marker: Marker,
            unit: (),
        };
        let record = crate::ast::ser::to_record(&value).unwrap();
        assert_eq!(record, "VALUES(42,$,$)".parse().unwrap());
        assert_eq!(Values::deserialize(&record).unwrap(), value);
        assert!(<()>::deserialize(&Parameter::Integer(42)).is_err());
    }

    #[test]
    fn disjoint_parameter_sequences_deserialize_without_copying()
    -> anyhow::Result<()> {
        use serde::Deserialize;
        let first = [Parameter::String("original".into())];
        let second = [Parameter::List(vec![
            Parameter::Integer(1),
            Parameter::Integer(2),
        ])];
        let third = [Parameter::Integer(3)];
        let decode = || {
            de::value::SeqDeserializer::<_, crate::error::Error>::new(
                first.iter().chain(&second).chain(&third),
            )
        };
        let (label, values, n): (&str, Vec<i64>, i64) =
            Deserialize::deserialize(decode())?;
        let Parameter::String(original) = &first[0] else {
            return Err(anyhow::anyhow!("expected string"));
        };
        assert!(std::ptr::eq(label, original.as_str()));
        assert_eq!((values, n), (vec![1, 2], 3));
        assert!(<(&str, Vec<i64>)>::deserialize(decode()).is_err());
        Ok(())
    }

    #[test]
    fn size_hint_tracks_remaining_parameters() {
        let parameters = [Parameter::Integer(1), Parameter::Integer(2)];
        let mut access =
            de::value::SeqDeserializer::<_, crate::error::Error>::new(
                parameters.iter(),
            );
        assert_eq!(access.size_hint(), Some(2));
        assert_eq!(access.next_element::<i64>().unwrap(), Some(1));
        assert_eq!(access.size_hint(), Some(1));
        assert_eq!(access.next_element::<i64>().unwrap(), Some(2));
        assert_eq!(access.size_hint(), Some(0));
        assert_eq!(access.next_element::<i64>().unwrap(), None);
    }
}
