//! Parser for exchange structure

mod anchor;
mod data;
mod header;
mod parameter;
mod reference;

pub use anchor::*;
pub use data::*;
pub use header::*;
pub use parameter::*;
pub use reference::*;

use crate::{
    ast::Exchange,
    parser::{
        combinator::{ParseResult, char_, many0_, opt_, tag_, tuple_},
        token::signature_content,
    },
};
use nom::Parser;

/// `exchange_file` = `ISO-10303-21;`
///                 [`header_section`]
///              \[ [`anchor_section`] \]
///              \[ [`reference_section`] \]
///               { [`data_section`] }
///                 `END-ISO-10303-21;`
///               { `signature_section` } .
///
/// # Errors
/// Returns a parse error when the input does not satisfy the corresponding STEP
/// grammar production.
pub fn exchange_file(input: &str) -> ParseResult<'_, Exchange> {
    tuple_((
        tag_("ISO-10303-21;"),
        header_section,
        opt_(anchor_section),
        opt_(reference_section),
        many0_(data_section),
        tag_("END-ISO-10303-21;"),
        many0_(signature_section),
    ))
    .map(
        |(_start, header, anchor, reference, data, _end, signature)| Exchange {
            header,
            anchor: anchor.unwrap_or_default(),
            reference: reference.unwrap_or_default(),
            data,
            signature,
        },
    )
    .parse(input)
}

/// `signature_section` = `SIGNATURE` `signature_content` `ENDSEC;`.
/// Clause 14 also shows a semicolon after SIGNATURE; accept both spellings.
///
/// # Errors
/// Returns a parse error when the input does not satisfy the corresponding STEP
/// grammar production.
pub fn signature_section(input: &str) -> ParseResult<'_, String> {
    tuple_((
        tag_("SIGNATURE"),
        opt_(char_(';')),
        signature_content,
        tag_("ENDSEC;"),
    ))
    .map(|(_start, _semicolon, sig, _end)| sig)
    .parse(input)
}

/// Maximum nesting of aggregate and typed values accepted by the parser.
///
/// The owned AST and its consumers recursively drop and inspect nested values;
/// keep both parsing and downstream processing within a bounded stack depth.
pub const MAX_VALUE_NESTING: usize = 128;

fn nested_depth(
    input: &str,
    depth: usize,
) -> Result<usize, nom::Err<nom_language::error::VerboseError<&str>>> {
    if depth < MAX_VALUE_NESTING {
        Ok(depth + 1)
    } else {
        Err(nom::Err::Failure(nom_language::error::VerboseError {
            errors: vec![(
                input,
                nom_language::error::VerboseErrorKind::Context(
                    "STEP value nesting limit exceeded",
                ),
            )],
        }))
    }
}
