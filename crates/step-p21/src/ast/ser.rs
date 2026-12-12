use crate::{
    ast::{Parameter, Record},
    error::{Error, Result},
};
use inflector::Inflector;
use serde::ser;

/// Serialize a struct into a STEP [Record].
///
/// Each field or aggregate element produces exactly one parameter.
/// Sequences and tuples become STEP lists, including empty lists. Nested
/// structs become typed parameters whose payload is a list of their fields.
///
/// # Errors
/// Returns an error when the top-level value is not a struct or a field
/// cannot be represented as a STEP parameter.
pub fn to_record(obj: &impl ser::Serialize) -> Result<Record> {
    match obj.serialize(ParameterSerializer)? {
        Parameter::Typed { keyword, parameter } => Ok(Record {
            name: keyword.into_string(),
            parameter: *parameter,
        }),
        _ => Err(Error::UnsupportedSerialization(
            "top-level STEP records must be structs",
        )),
    }
}

fn validate_keyword(keyword: &str) -> Result<()> {
    if matches!(
        crate::parser::token::standard_keyword_span(keyword),
        Ok(("", _))
    ) {
        Ok(())
    } else {
        Err(Error::UnsupportedSerialization("invalid STEP keyword"))
    }
}

struct ParameterSerializer;

impl ser::Serializer for ParameterSerializer {
    type Error = Error;
    type Ok = Parameter;
    type SerializeMap = ser::Impossible<Parameter, Error>;
    type SerializeSeq = Aggregate;
    type SerializeStruct = TypedAggregate;
    type SerializeStructVariant = ser::Impossible<Parameter, Error>;
    type SerializeTuple = Aggregate;
    type SerializeTupleStruct = Aggregate;
    type SerializeTupleVariant = ser::Impossible<Parameter, Error>;

    fn serialize_bool(self, value: bool) -> Result<Parameter> {
        Ok(Parameter::Enumeration(
            if value { "TRUE" } else { "FALSE" }.to_owned(),
        ))
    }

    fn serialize_i8(self, value: i8) -> Result<Parameter> {
        self.serialize_i64(i64::from(value))
    }

    fn serialize_i16(self, value: i16) -> Result<Parameter> {
        self.serialize_i64(i64::from(value))
    }

    fn serialize_i32(self, value: i32) -> Result<Parameter> {
        self.serialize_i64(i64::from(value))
    }

    fn serialize_i64(self, value: i64) -> Result<Parameter> {
        Ok(Parameter::Integer(value))
    }

    fn serialize_u8(self, value: u8) -> Result<Parameter> {
        self.serialize_i64(i64::from(value))
    }

    fn serialize_u16(self, value: u16) -> Result<Parameter> {
        self.serialize_i64(i64::from(value))
    }

    fn serialize_u32(self, value: u32) -> Result<Parameter> {
        self.serialize_i64(i64::from(value))
    }

    fn serialize_u64(self, value: u64) -> Result<Parameter> {
        self.serialize_i64(
            i64::try_from(value)
                .map_err(|_| Error::IntegerOutOfRange(value))?,
        )
    }

    fn serialize_f32(self, value: f32) -> Result<Parameter> {
        self.serialize_f64(f64::from(value))
    }

    fn serialize_f64(self, value: f64) -> Result<Parameter> {
        if !value.is_finite() {
            return Err(Error::UnsupportedSerialization(
                "non-finite real number",
            ));
        }
        Ok(Parameter::Real(value))
    }

    fn serialize_char(self, value: char) -> Result<Parameter> {
        Ok(Parameter::String(value.to_string()))
    }

    fn serialize_str(self, value: &str) -> Result<Parameter> {
        Ok(Parameter::String(value.to_owned()))
    }

    fn serialize_bytes(self, _value: &[u8]) -> Result<Parameter> {
        Err(Error::UnsupportedSerialization("byte strings"))
    }

    fn serialize_none(self) -> Result<Parameter> {
        self.serialize_unit()
    }

    fn serialize_some<T: ?Sized + ser::Serialize>(
        self,
        value: &T,
    ) -> Result<Parameter> {
        value.serialize(self)
    }

    fn serialize_unit(self) -> Result<Parameter> {
        Ok(Parameter::NotProvided)
    }

    fn serialize_unit_struct(self, _name: &'static str) -> Result<Parameter> {
        self.serialize_unit()
    }

    fn serialize_unit_variant(
        self,
        _name: &'static str,
        _variant_index: u32,
        variant: &'static str,
    ) -> Result<Parameter> {
        let keyword = variant.to_screaming_snake_case();
        validate_keyword(&keyword)?;
        Ok(Parameter::Enumeration(keyword))
    }

    fn serialize_newtype_struct<T: ?Sized + ser::Serialize>(
        self,
        name: &'static str,
        value: &T,
    ) -> Result<Parameter> {
        let parameter = value.serialize(self)?;
        if name == crate::primitive::BINARY_MARKER {
            let Parameter::String(text) = parameter else {
                return Err(Error::UnsupportedSerialization(
                    "invalid binary representation",
                ));
            };
            return text.parse().map(Parameter::Binary).map_err(Error::from);
        }
        Ok(parameter)
    }

    fn serialize_newtype_variant<T: ?Sized + ser::Serialize>(
        self,
        _name: &'static str,
        _variant_index: u32,
        _variant: &'static str,
        _value: &T,
    ) -> Result<Parameter> {
        Err(Error::UnsupportedSerialization("newtype enum variants"))
    }

    fn serialize_seq(self, len: Option<usize>) -> Result<Self::SerializeSeq> {
        Aggregate::new(len.unwrap_or_default())
    }

    fn serialize_tuple(self, len: usize) -> Result<Self::SerializeTuple> {
        self.serialize_seq(Some(len))
    }

    fn serialize_tuple_struct(
        self,
        _name: &'static str,
        len: usize,
    ) -> Result<Self::SerializeTupleStruct> {
        self.serialize_tuple(len)
    }

    fn serialize_tuple_variant(
        self,
        _name: &'static str,
        _variant_index: u32,
        _variant: &'static str,
        _len: usize,
    ) -> Result<Self::SerializeTupleVariant> {
        Err(Error::UnsupportedSerialization("tuple enum variants"))
    }

    fn serialize_map(self, _len: Option<usize>) -> Result<Self::SerializeMap> {
        Err(Error::UnsupportedSerialization("maps"))
    }

    fn serialize_struct(
        self,
        name: &'static str,
        len: usize,
    ) -> Result<Self::SerializeStruct> {
        let keyword = super::step_keyword(name);
        validate_keyword(keyword.strip_prefix('!').unwrap_or(&keyword))?;
        Ok(TypedAggregate {
            keyword: keyword.into_boxed_str(),
            fields: Aggregate::new(len)?,
        })
    }

    fn serialize_struct_variant(
        self,
        _name: &'static str,
        _variant_index: u32,
        _variant: &'static str,
        _len: usize,
    ) -> Result<Self::SerializeStructVariant> {
        Err(Error::UnsupportedSerialization("struct enum variants"))
    }
}

struct Aggregate(Vec<Parameter>);

impl Aggregate {
    fn new(len: usize) -> Result<Self> {
        let mut parameters = Vec::new();
        parameters.try_reserve(len)?;
        Ok(Self(parameters))
    }

    fn push<T: ?Sized + ser::Serialize>(&mut self, value: &T) -> Result<()> {
        self.0.push(value.serialize(ParameterSerializer)?);
        Ok(())
    }

    fn finish(self) -> Parameter {
        Parameter::List(self.0)
    }
}

impl ser::SerializeSeq for Aggregate {
    type Error = Error;
    type Ok = Parameter;

    fn serialize_element<T: ?Sized + ser::Serialize>(
        &mut self,
        value: &T,
    ) -> Result<()> {
        self.push(value)
    }

    fn end(self) -> Result<Parameter> {
        Ok(self.finish())
    }
}

impl ser::SerializeTuple for Aggregate {
    type Error = Error;
    type Ok = Parameter;

    fn serialize_element<T: ?Sized + ser::Serialize>(
        &mut self,
        value: &T,
    ) -> Result<()> {
        self.push(value)
    }

    fn end(self) -> Result<Parameter> {
        Ok(self.finish())
    }
}

impl ser::SerializeTupleStruct for Aggregate {
    type Error = Error;
    type Ok = Parameter;

    fn serialize_field<T: ?Sized + ser::Serialize>(
        &mut self,
        value: &T,
    ) -> Result<()> {
        self.push(value)
    }

    fn end(self) -> Result<Parameter> {
        Ok(self.finish())
    }
}

struct TypedAggregate {
    keyword: Box<str>,
    fields: Aggregate,
}

impl ser::SerializeStruct for TypedAggregate {
    type Error = Error;
    type Ok = Parameter;

    fn serialize_field<T: ?Sized + ser::Serialize>(
        &mut self,
        _key: &'static str,
        value: &T,
    ) -> Result<()> {
        self.fields.push(value)
    }

    fn end(self) -> Result<Parameter> {
        Ok(Parameter::Typed {
            keyword: self.keyword,
            parameter: Box::new(self.fields.finish()),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{Error, to_record};
    use serde::Serialize;

    #[derive(Serialize)]
    struct LargeInteger {
        value: u64,
    }

    #[test]
    fn out_of_range_integer_returns_an_error() {
        let error = to_record(&LargeInteger { value: u64::MAX }).expect_err(
            "u64::MAX is not representable in STEP's i64 serializer",
        );
        assert!(matches!(error, Error::IntegerOutOfRange(u64::MAX)));
    }

    struct Bytes;

    impl Serialize for Bytes {
        fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
        where
            S: serde::Serializer,
        {
            serializer.serialize_bytes(&[1, 2, 3])
        }
    }

    #[derive(Serialize)]
    enum Shape {
        SolidBody,
    }

    #[derive(Serialize)]
    struct WithEnum {
        shape: Shape,
        visible: bool,
    }

    #[test]
    fn enum_fields_serialize_as_step_enumerations_not_strings() {
        let record = to_record(&WithEnum {
            shape: Shape::SolidBody,
            visible: true,
        })
        .unwrap();
        assert_eq!(record.name, "WITH_ENUM");
        assert_eq!(
            record.parameter,
            crate::ast::Parameter::List(vec![
                crate::ast::Parameter::Enumeration("SOLID_BODY".to_owned()),
                crate::ast::Parameter::Enumeration("TRUE".to_owned()),
            ])
        );
    }

    #[derive(Serialize)]
    struct Enclosing {
        inner: WithEnum,
    }

    #[test]
    fn nested_records_use_part_21_keywords() {
        use std::str::FromStr;

        let record = to_record(&Enclosing {
            inner: WithEnum {
                shape: Shape::SolidBody,
                visible: true,
            },
        })
        .unwrap();
        assert_eq!(
            record,
            crate::ast::Record::from_str(
                "ENCLOSING(WITH_ENUM((.SOLID_BODY.,.TRUE.)))"
            )
            .unwrap()
        );
    }

    #[derive(Serialize)]
    #[serde(rename = "XYZ2_3D")]
    struct ExplicitlyRenamed {
        flag: bool,
    }

    #[test]
    fn explicit_step_keyword_names_survive_serialization_unchanged() {
        use std::str::FromStr;
        let original = crate::ast::Record::from_str("XYZ2_3D(.T.)").unwrap();
        let rendered = to_record(&ExplicitlyRenamed { flag: true }).unwrap();
        assert_eq!(rendered.name, original.name);
    }

    #[test]
    fn top_level_primitives_cannot_be_step_records() {
        for error in [
            to_record(&42_i64).unwrap_err(),
            to_record(&vec![1_i64, 2]).unwrap_err(),
            to_record(&Shape::SolidBody).unwrap_err(),
        ] {
            assert!(matches!(
                error,
                Error::UnsupportedSerialization(
                    "top-level STEP records must be structs"
                )
            ));
        }
    }

    #[derive(Serialize)]
    struct WithReal {
        value: f64,
    }

    #[test]
    fn nonfinite_reals_are_unrepresentable_in_step() {
        for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert!(matches!(
                to_record(&WithReal { value }),
                Err(Error::UnsupportedSerialization("non-finite real number"))
            ));
        }
    }

    #[derive(Serialize)]
    #[serde(rename = "!CUSTOM_1")]
    struct UserDefined {
        value: i64,
    }

    #[test]
    fn explicitly_renamed_user_defined_keywords_round_trip() {
        use std::str::FromStr;

        let record = to_record(&UserDefined { value: 2 }).unwrap();
        assert_eq!(record.name, "!CUSTOM_1");
        assert_eq!(
            record,
            crate::ast::Record::from_str("!CUSTOM_1(2)").unwrap()
        );
    }

    #[test]
    fn aggregate_fields_preserve_cardinality_and_nesting() {
        use serde::Deserialize;

        #[derive(Debug, PartialEq, Serialize, Deserialize)]
        #[serde(rename = "AGGREGATES")]
        struct Aggregates {
            first: i64,
            empty: Vec<i64>,
            nested: Vec<Vec<i64>>,
            pair: (i64, bool),
            last: Option<i64>,
        }

        let original = Aggregates {
            first: 7,
            empty: vec![],
            nested: vec![vec![1, 2], vec![], vec![3]],
            pair: (4, false),
            last: None,
        };
        let expected: crate::ast::Record =
            "AGGREGATES(7,(),((1,2),(),(3)),(4,.FALSE.),$)"
                .parse()
                .unwrap();
        let actual = to_record(&original).unwrap();
        assert_eq!(actual, expected);
        assert_eq!(Aggregates::deserialize(&actual).unwrap(), original);
    }

    #[test]
    fn ordinary_serde_structs_round_trip_nested_records_without_renaming() {
        use serde::Deserialize;
        #[derive(Debug, PartialEq, Serialize, Deserialize)]
        struct Inner {
            value: i64,
        }
        #[derive(Debug, PartialEq, Serialize, Deserialize)]
        struct OuterRecord {
            inner: Inner,
            items: Vec<Inner>,
        }
        let original = OuterRecord {
            inner: Inner { value: 1 },
            items: vec![Inner { value: 2 }],
        };
        let record = to_record(&original).unwrap();
        let expected: crate::ast::Record =
            "OUTER_RECORD(INNER((1)),(INNER((2))))".parse().unwrap();
        assert_eq!(record, expected);
        assert_eq!(OuterRecord::deserialize(&record).unwrap(), original);
    }

    #[test]
    fn an_aggregate_of_structs_is_not_a_top_level_record() {
        let values = [LargeInteger { value: 1 }, LargeInteger { value: 2 }];
        assert!(matches!(
            to_record(&values),
            Err(Error::UnsupportedSerialization(
                "top-level STEP records must be structs"
            ))
        ));
    }

    #[test]
    fn aggregate_elements_can_be_typed_records() {
        #[derive(Serialize)]
        struct Container {
            values: Vec<LargeInteger>,
        }
        let actual = to_record(&Container {
            values: vec![LargeInteger { value: 1 }, LargeInteger { value: 2 }],
        })
        .unwrap();
        let expected: crate::ast::Record =
            "CONTAINER((LARGE_INTEGER((1)),LARGE_INTEGER((2))))"
                .parse()
                .unwrap();
        assert_eq!(actual, expected);
    }

    #[test]
    fn serde_custom_errors_report_serialization() {
        struct Broken;
        impl Serialize for Broken {
            fn serialize<S: serde::Serializer>(
                &self,
                _serializer: S,
            ) -> Result<S::Ok, S::Error> {
                Err(serde::ser::Error::custom("broken value"))
            }
        }
        assert!(
            matches!(to_record(&Broken), Err(Error::SerializeFailed(message)) if message == "broken value")
        );
    }

    #[test]
    fn impossible_aggregate_size_is_a_recoverable_error() {
        struct Huge;
        impl Serialize for Huge {
            fn serialize<S: serde::Serializer>(
                &self,
                serializer: S,
            ) -> Result<S::Ok, S::Error> {
                serde::ser::SerializeSeq::end(
                    serializer.serialize_seq(Some(usize::MAX))?,
                )
            }
        }
        assert!(matches!(
            to_record(&Huge),
            Err(Error::SerializationCapacity(_))
        ));
    }

    #[test]
    fn unsupported_serialization_is_an_error() {
        let error =
            to_record(&Bytes).expect_err("byte strings are unsupported");
        assert!(matches!(
            error,
            Error::UnsupportedSerialization("byte strings")
        ));
    }
}
