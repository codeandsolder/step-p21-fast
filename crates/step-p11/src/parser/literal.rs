use super::{
    basis::{encoded_string_literal, simple_string_literal},
    combinator::{EsprParser, ParseResult, alt, remarked, tag, value},
};
use crate::ast::{Literal, Logical};

/// 251 literal = `binary_literal` | [`logical_literal`] | [`real_literal`] |
/// [`string_literal`] .
///
/// Integer literals retain their exact integer representation. Unary signs
/// belong to expressions; fractional or exponential reals require a decimal
/// point.
///
/// # Errors
/// Returns a parse error if the input does not satisfy the corresponding
/// EXPRESS grammar production.
pub fn literal(input: &str) -> ParseResult<'_, Literal> {
    alt((
        logical_literal.map(Literal::Logical),
        binary_literal.map(Literal::Binary),
        numeric_literal,
        string_literal.map(Literal::String),
    ))
    .parse(input)
}

/// Parse an EXPRESS binary literal: percent followed by one or more bits.
///
/// # Errors
/// Returns an error for an empty or malformed binary literal.
pub fn binary_literal(input: &str) -> ParseResult<'_, Box<[bool]>> {
    fn raw(input: &str) -> super::combinator::RawParseResult<'_, Box<[bool]>> {
        let (rest, _) = nom::character::complete::char('%')(input)?;
        let (rest, bits) = nom::bytes::complete::take_while1(|ch: char| {
            matches!(ch, '0' | '1')
        })(rest)?;
        if rest
            .as_bytes()
            .first()
            .is_some_and(|byte| byte.is_ascii_alphanumeric() || *byte == b'_')
        {
            return Err(nom::Err::Failure(nom_language::error::VerboseError {
                errors: vec![(
                    input,
                    nom_language::error::VerboseErrorKind::Context(
                        "invalid binary literal",
                    ),
                )],
            }));
        }
        Ok((rest, bits.bytes().map(|byte| byte == b'1').collect()))
    }
    remarked(raw).parse(input)
}

fn numeric_literal(input: &str) -> ParseResult<'_, Literal> {
    let (rest, _) = nom::character::complete::digit1(input)?;
    if rest.starts_with('.') {
        real_literal.map(Literal::Real).parse(input)
    } else {
        integer_literal.map(Literal::Integer).parse(input)
    }
}

/// 255 `logical_literal` = `FALSE` | `TRUE` | `UNKNOWN` .
///
/// # Errors
/// Returns a parse error if the input does not satisfy the corresponding
/// EXPRESS grammar production.
pub fn logical_literal(input: &str) -> ParseResult<'_, Logical> {
    alt((
        value(Logical::True, tag("TRUE")),
        value(Logical::False, tag("FALSE")),
        value(Logical::Unknown, tag("UNKNOWN")),
    ))
    .parse(input)
}

/// 141 `integer_literal` = digits .
///
/// Negative integer, e.g. `-23`,
/// will be represented by the combination of `-` unary operator and integer
/// literal `23`
///
/// # Errors
/// Returns a parse error if the input does not satisfy the corresponding
/// EXPRESS grammar production.
pub fn integer_literal(input: &str) -> ParseResult<'_, u64> {
    let (rest, (digits, remarks)) =
        remarked(nom::character::complete::digit1).parse(input)?;
    let number = digits.parse::<u64>().map_err(|_| {
        nom::Err::Failure(nom_language::error::VerboseError {
            errors: vec![(
                rest,
                nom_language::error::VerboseErrorKind::Context(
                    "integer-literal-overflow",
                ),
            )],
        })
    })?;
    Ok((rest, (number, remarks)))
}

/// 142 `real_literal` = `integer_literal` | ( digits `.` \[ digits \] \[ `e` \[
/// sign \] digits \] ) .
///
/// # Errors
/// Returns a parse error if the input does not satisfy the corresponding
/// EXPRESS grammar production.
pub fn real_literal(input: &str) -> ParseResult<'_, f64> {
    let (rest, _) = nom::character::complete::digit1(input)?;
    let (remaining, value) = if rest.starts_with('.') {
        nom::number::complete::double(input)?
    } else {
        // The REAL grammar also admits a plain integer token. Do not
        // consume an exponent without the mandatory decimal point.
        let token = &input[..input.len() - rest.len()];
        (
            rest,
            token.parse::<f64>().map_err(|_| invalid_numeric(input))?,
        )
    };
    if !value.is_finite() {
        return Err(invalid_numeric(input));
    }
    Ok((remaining, (value, Vec::new())))
}

fn invalid_numeric(
    input: &str,
) -> nom::Err<nom_language::error::VerboseError<&str>> {
    nom::Err::Failure(nom_language::error::VerboseError {
        errors: vec![(
            input,
            nom_language::error::VerboseErrorKind::Context(
                "invalid or nonfinite numeric literal",
            ),
        )],
    })
}

/// 310 `string_literal` = `simple_string_literal` | `encoded_string_literal` .
///
/// # Errors
/// Returns a parse error if the input does not satisfy the corresponding
/// EXPRESS grammar production.
pub fn string_literal(input: &str) -> ParseResult<'_, String> {
    alt((
        remarked(simple_string_literal),
        remarked(encoded_string_literal),
    ))
    .parse(input)
}

#[cfg(test)]
mod tests {

    #[test]
    fn rejects_out_of_range_integer_without_panicking() {
        assert!(super::integer_literal("18446744073709551616").is_err());
        assert!(super::integer_literal("99999999999999999999999999").is_err());
        assert_eq!(
            super::integer_literal("18446744073709551615").unwrap().1.0,
            u64::MAX
        );
    }

    use nom::Finish;

    #[test]
    fn integers_are_not_rounded_to_real_values() {
        use crate::ast::Literal;
        for value in [0_u64, 9_007_199_254_740_993, u64::MAX] {
            assert_eq!(
                super::literal(&value.to_string()).unwrap().1.0,
                Literal::Integer(value)
            );
        }
        assert_eq!(super::literal("1.0").unwrap().1.0, Literal::Real(1.0));
        assert!(super::literal("18446744073709551616").is_err());
        assert!(super::literal("1.0e999").is_err());
        assert!(super::literal("NaN").is_err());
    }

    #[test]
    fn binary_literals_preserve_each_leading_zero() {
        use crate::ast::Literal;
        let (rest, (value, _)) = super::literal("%00101;").unwrap();
        assert_eq!(rest, ";");
        assert_eq!(
            value,
            Literal::Binary(Box::new([false, false, true, false, true]))
        );
        for invalid in ["%", "%2", "%012", "%1x", "%1_0"] {
            assert!(super::literal(invalid).is_err(), "{invalid}");
        }
        let source = "SCHEMA s; CONSTANT mask : BINARY(5) := %00101; END_CONSTANT; END_SCHEMA;";
        assert!(crate::ast::SyntaxTree::parse(source).is_ok());
    }

    #[test]
    fn integer_literal() {
        let (residual, (value, _remarks)) =
            super::integer_literal("123").finish().unwrap();
        assert_eq!(value, 123);
        assert_eq!(residual, "");
    }

    #[test]
    fn real_literal() {
        let (residual, (value, _remarks)) =
            super::real_literal("123").finish().unwrap();
        assert_eq!(value, 123.0);
        assert_eq!(residual, "");

        let (residual, (value, _remarks)) =
            super::real_literal("123.456").finish().unwrap();
        assert_eq!(value, 123.456);
        assert_eq!(residual, "");

        let (residual, (value, _remarks)) =
            super::real_literal("1.23e-5").finish().unwrap();
        assert_eq!(value, 1.23e-5);
        assert_eq!(residual, "");
    }
}
