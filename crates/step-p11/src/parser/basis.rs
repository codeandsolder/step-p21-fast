use super::{combinator::RawParseResult, reserved::is_reserved};
use nom::{
    Parser,
    character::complete::{char, satisfy},
};

/// 128 letter = `a` | `b` | `c` | `d` | `e` | `f` | `g` | `h` | `i` | `j` | `k`
/// | `l` |`m` | `n` | `o` | `p` | `q` | `r` | `s` | `t` | `u` | `v` | `w` | `x`
/// |`y` | `z` .
///
/// # Errors
/// Returns a parse error if the input does not satisfy the corresponding
/// EXPRESS grammar production.
pub fn letter(input: &str) -> RawParseResult<'_, char> {
    satisfy(|c| c.is_ascii_alphabetic()).parse(input)
}

/// 124 digit = `0` | `1` | `2` | `3` | `4` | `5` | `6` | `7` | `8` | `9` .
///
/// # Errors
/// Returns a parse error if the input does not satisfy the corresponding
/// EXPRESS grammar production.
pub fn digit(input: &str) -> RawParseResult<'_, char> {
    satisfy(|c| c.is_ascii_digit()).parse(input)
}

/// 127 `hex_digit` = [digit] | `a` | `b` | `c` | `d` | `e` | `f` .
///
/// # Errors
/// Returns a parse error if the input does not satisfy the corresponding
/// EXPRESS grammar production.
pub fn hex_digit(input: &str) -> RawParseResult<'_, u8> {
    satisfy(|c: char| c.is_ascii_hexdigit())
        .map(|c| {
            if c.is_ascii_digit() {
                c as u8 - b'0'
            } else {
                c.to_ascii_uppercase() as u8 - b'A' + 10
            }
        })
        .parse(input)
}

/// 136 octet = [`hex_digit`] [`hex_digit`] .
///
/// # Errors
/// Returns a parse error if the input does not satisfy the corresponding
/// EXPRESS grammar production.
pub fn octet(input: &str) -> RawParseResult<'_, u8> {
    (hex_digit, hex_digit).map(|(u, l)| u * 16 + l).parse(input)
}

/// 126 `encoded_character` = [octet] [octet] [octet] [octet] .
///
/// # Errors
/// Returns a parse error if the input does not satisfy the corresponding
/// EXPRESS grammar production.
pub fn encoded_character(input: &str) -> RawParseResult<'_, [u8; 4]> {
    (octet, octet, octet, octet).map(Into::into).parse(input)
}

/// 140 `encoded_string_literal` = `"` [`encoded_character`] {
/// [`encoded_character`] } `"` .
///
/// # Errors
/// Returns a parse error if the input does not satisfy the corresponding
/// EXPRESS grammar production.
pub fn encoded_string_literal(input: &str) -> RawParseResult<'_, String> {
    let (rest, _) = char('"').parse(input)?;
    let (digits, rest) =
        rest.split_once('"').ok_or_else(|| invalid_string(input))?;
    if digits.is_empty()
        || !digits.len().is_multiple_of(8)
        || !digits.as_bytes().iter().all(u8::is_ascii_hexdigit)
    {
        return Err(invalid_string(input));
    }
    let mut decoded = String::new();
    for chunk in digits.as_bytes().as_chunks::<8>().0 {
        let chunk =
            std::str::from_utf8(chunk).map_err(|_| invalid_string(input))?;
        let code = u32::from_str_radix(chunk, 16)
            .map_err(|_| invalid_string(input))?;
        decoded
            .push(char::from_u32(code).ok_or_else(|| invalid_string(input))?);
    }
    Ok((rest, decoded))
}

/// 144 `simple_string_literal` = \q { ( \q \q ) | `not_quote` | \s | \x9 | \xA
/// | \xD } \q .
///
/// # Errors
/// Returns a parse error if the input does not satisfy the corresponding
/// EXPRESS grammar production.
pub fn simple_string_literal(input: &str) -> RawParseResult<'_, String> {
    let (mut rest, _) = char('\'').parse(input)?;
    let mut decoded = String::new();
    loop {
        let (text, after) =
            rest.split_once('\'').ok_or_else(|| invalid_string(input))?;
        decoded.push_str(text);
        if let Some(remaining) = after.strip_prefix('\'') {
            decoded.push('\'');
            rest = remaining;
        } else {
            return Ok((after, decoded));
        }
    }
}

fn invalid_string(
    input: &str,
) -> nom::Err<nom_language::error::VerboseError<&str>> {
    nom::Err::Failure(nom_language::error::VerboseError {
        errors: vec![(
            input,
            nom_language::error::VerboseErrorKind::Context(
                "invalid EXPRESS string literal",
            ),
        )],
    })
}

/// 143 `simple_id` = [letter] { [letter] | [digit] | `_` } .
/// According to the standard, identifiers cannot be reserved keywords.
///
/// # Errors
/// Returns a parse error if the input does not satisfy the corresponding
/// EXPRESS grammar production.
pub fn simple_id(input: &str) -> RawParseResult<'_, String> {
    use nom::error::{ErrorKind, ParseError as _};
    use nom_language::error::VerboseError;

    if !input
        .as_bytes()
        .first()
        .is_some_and(u8::is_ascii_alphabetic)
    {
        return Err(nom::Err::Error(VerboseError::from_error_kind(
            input,
            ErrorKind::Alpha,
        )));
    }
    let end = input
        .as_bytes()
        .iter()
        .position(|byte| !byte.is_ascii_alphanumeric() && *byte != b'_')
        .unwrap_or(input.len());
    let (id, rest) = input.split_at(end);
    if is_reserved(id) {
        return Err(nom::Err::Error(VerboseError::from_error_kind(
            input,
            ErrorKind::Verify,
        )));
    }
    Ok((rest, id.to_owned()))
}

#[cfg(test)]
mod tests {

    #[test]
    fn encoded_literals_are_big_endian_character_codes() {
        for (input, expected) in [
            (r#""00000041000003B1"tail"#, ("tail", "Aα")),
            (r#""0001F600""#, ("", "😀")),
            (r#""00000000""#, ("", "\0")),
        ] {
            assert_eq!(
                super::encoded_string_literal(input).unwrap(),
                (expected.0, expected.1.to_owned())
            );
        }
        for invalid in [
            r#""FFFFFFFF""#,
            r#""0000D800""#,
            r#""00110000""#,
            r#""+0000001""#,
            r#""0000004""#,
            r#""""#,
        ] {
            assert!(
                super::encoded_string_literal(invalid).is_err(),
                "{invalid}"
            );
        }
    }

    #[test]
    fn doubled_quotes_are_one_character_in_express_strings() {
        for (input, expected) in [
            ("'it''s' tail", (" tail", "it's")),
            ("\x27\x27\x27\x27", ("", "'")),
            ("''", ("", "")),
            ("'a''b''c'", ("", "a'b'c")),
        ] {
            assert_eq!(
                super::simple_string_literal(input).unwrap(),
                (expected.0, expected.1.to_owned())
            );
        }
        assert!(super::simple_string_literal("'a''").is_err());
    }

    use nom::Finish;

    #[test]
    fn letter() {
        let (residual, l) = super::letter("h").finish().unwrap();
        assert_eq!(l, 'h');
        assert_eq!(residual, "");

        let (residual, l) = super::letter("abc").finish().unwrap();
        assert_eq!(l, 'a');
        assert_eq!(residual, "bc");

        let (residual, l) = super::letter("H").finish().unwrap();
        assert_eq!(l, 'H');
        assert_eq!(residual, "");

        let (residual, l) = super::letter("Hi").finish().unwrap();
        assert_eq!(l, 'H');
        assert_eq!(residual, "i");

        // Number is not allowed
        assert!(super::letter("2").finish().is_err());

        // Symbols are not allowed
        assert!(super::letter("\\").finish().is_err());
    }

    #[test]
    fn digit() {
        let (residual, l) = super::digit("123").finish().unwrap();
        assert_eq!(l, '1');
        assert_eq!(residual, "23");

        // Alphabets are not allowed
        assert!(super::digit("h").finish().is_err());
    }

    #[test]
    fn hex_digit() {
        let (residual, l) = super::hex_digit("a23").finish().unwrap();
        assert_eq!(l, 10);
        assert_eq!(residual, "23");

        let (residual, l) = super::hex_digit("F23").finish().unwrap();
        assert_eq!(l, 15);
        assert_eq!(residual, "23");

        for invalid in ["G", "Z", "g", "z", "x", "é", ""] {
            assert!(super::hex_digit(invalid).finish().is_err());
        }
        for (input, expected) in
            [("0", 0), ("9", 9), ("A", 10), ("F", 15), ("f", 15)]
        {
            assert_eq!(super::hex_digit(input).finish().unwrap().1, expected);
        }
    }

    #[test]
    fn encoded_character() {
        let (residual, l) =
            super::encoded_character("a0b1c2d3").finish().unwrap();
        assert_eq!(l, [0xa0, 0xb1, 0xc2, 0xd3]);
        assert_eq!(residual, "");
    }

    #[test]
    fn simple_id_valid() {
        let (residual, id) = super::simple_id("h").finish().unwrap();
        assert_eq!(id, "h");
        assert_eq!(residual, "");

        let (residual, id) = super::simple_id("homhom").finish().unwrap();
        assert_eq!(id, "homhom");
        assert_eq!(residual, "");

        let (residual, id) = super::simple_id("homHom").finish().unwrap();
        assert_eq!(id, "homHom");
        assert_eq!(residual, "");

        let (residual, id) = super::simple_id("ho_mhom").finish().unwrap();
        assert_eq!(id, "ho_mhom");
        assert_eq!(residual, "");

        let (residual, id) = super::simple_id("h10o_1mh2om").finish().unwrap();
        assert_eq!(id, "h10o_1mh2om");
        assert_eq!(residual, "");
    }

    #[test]
    fn simple_id_invalid() {
        // `_` cannot use as first
        assert!(super::simple_id("_homhom").finish().is_err());
        // digit cannot use as first
        assert!(super::simple_id("1homhom").finish().is_err());
        // Empty is invalid
        assert!(super::simple_id("").finish().is_err());
        // IDs cannot consist of reserved keywords
        assert!(super::simple_id("end").finish().is_err());
        assert!(super::simple_id("end_entity").finish().is_err());
    }
}
