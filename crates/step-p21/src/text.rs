//! Canonical Part 21 text encoding of the decoded exchange AST.
//!
//! This is semantic serialization, not preservation of the original bytes.
//! In particular, signatures cannot survive canonicalization.

use crate::{
    ast::{AnchorItem, EntityInstance, Exchange, Name, Parameter, Record},
    parser::token::standard_keyword_span,
};
use std::fmt::Write as _;

/// A value in the AST cannot be represented as valid Part 21 text.
#[derive(Debug, thiserror::Error)]
pub enum TextError {
    #[error("non-finite STEP real")]
    NonFiniteReal,
    #[error("invalid Part 21 {0}")]
    Invalid(&'static str),
    #[error("canonical serialization would invalidate the exchange signature")]
    SignedExchange,
    #[error(transparent)]
    Format(#[from] std::fmt::Error),
}

type Result<T> = std::result::Result<T, TextError>;

fn keyword(value: &str, extension: bool) -> Result<()> {
    let candidate = if extension {
        value.strip_prefix('!').unwrap_or(value)
    } else {
        value
    };
    if matches!(standard_keyword_span(candidate), Ok(("", _))) {
        Ok(())
    } else {
        Err(TextError::Invalid("keyword"))
    }
}

/// Append the canonical wire spelling of a finite REAL, preserving REAL
/// rather than INTEGER syntax and the sign of zero.
///
/// # Errors
/// Returns an error for a non-finite value or formatting failure.
pub fn write_real(value: f64, out: &mut String) -> Result<()> {
    if !value.is_finite() {
        return Err(TextError::NonFiniteReal);
    }
    let start = out.len();
    let magnitude = value.abs();
    if magnitude == 0.0 || (1e-6..1e16).contains(&magnitude) {
        write!(out, "{value}")?;
        if !out[start..].contains('.') {
            out.push('.');
        }
    } else {
        write!(out, "{value:E}")?;
        if let Some(exponent) = out[start..].find('E') {
            if !out[start..start + exponent].contains('.') {
                out.insert(start + exponent, '.');
            }
        }
    }
    Ok(())
}

/// Append a decoded string using Part 21 control directives, escaping
/// apostrophes and reverse solidi rather than interpreting them as syntax.
///
/// # Errors
/// Returns an error if formatting fails.
pub fn write_string(value: &str, out: &mut String) -> Result<()> {
    out.push('\'');
    let mut width = 0;
    for ch in value.chars() {
        let next_width = if ch.is_ascii_graphic() || ch == ' ' {
            0
        } else if u32::from(ch) <= 0xFFFF {
            4
        } else {
            8
        };
        if width != next_width {
            if width != 0 {
                out.push_str(r"\X0\");
            }
            match next_width {
                4 => out.push_str(r"\X2\"),
                8 => out.push_str(r"\X4\"),
                _ => {}
            }
            width = next_width;
        }
        if width == 0 {
            out.push(ch);
            if matches!(ch, '\'' | '\\') {
                out.push(ch);
            }
        } else {
            write!(out, "{:0width$X}", u32::from(ch))?;
        }
    }
    if width != 0 {
        out.push_str(r"\X0\");
    }
    out.push('\'');
    Ok(())
}

fn write_name(name: &Name, out: &mut String) -> Result<()> {
    match name {
        Name::Entity(id) => write!(out, "#{id}")?,
        Name::Value(id) => write!(out, "@{id}")?,
        Name::ConstantEntity(value) | Name::ConstantValue(value) => {
            keyword(value, false)?;
            out.push(if matches!(name, Name::ConstantEntity(_)) {
                '#'
            } else {
                '@'
            });
            out.push_str(value);
        }
    }
    Ok(())
}

fn write_enum(value: &str, out: &mut String) -> Result<()> {
    keyword(value, false)?;
    out.push('.');
    out.push_str(value);
    out.push('.');
    Ok(())
}

fn write_list<T>(
    values: &[T],
    out: &mut String,
    write_value: impl Fn(&T, &mut String) -> Result<()>,
) -> Result<()> {
    out.push('(');
    for (index, value) in values.iter().enumerate() {
        if index != 0 {
            out.push(',');
        }
        write_value(value, out)?;
    }
    out.push(')');
    Ok(())
}

/// Append any decoded parameter, including typed and nested aggregates.
///
/// # Errors
/// Returns an error for an unrepresentable value or formatting failure.
pub fn write_parameter(value: &Parameter, out: &mut String) -> Result<()> {
    match value {
        Parameter::Typed {
            keyword: name,
            parameter,
        } => {
            keyword(name, true)?;
            out.push_str(name);
            out.push('(');
            write_parameter(parameter, out)?;
            out.push(')');
        }
        Parameter::Binary(value) => write!(out, "{value}")?,
        Parameter::Integer(value) => write!(out, "{value}")?,
        Parameter::Real(value) => write_real(*value, out)?,
        Parameter::String(value) => write_string(value, out)?,
        Parameter::Enumeration(value) => write_enum(value, out)?,
        Parameter::List(values) => write_list(values, out, write_parameter)?,
        Parameter::Ref(name) => write_name(name, out)?,
        Parameter::NotProvided => out.push('$'),
        Parameter::Omitted => out.push('*'),
    }
    Ok(())
}

/// Append a simple record, without a terminating semicolon.
///
/// # Errors
/// Returns an error if its keyword or parameter list cannot be represented.
pub fn write_record(record: &Record, out: &mut String) -> Result<()> {
    keyword(&record.name, true)?;
    let Parameter::List(values) = &record.parameter else {
        return Err(TextError::Invalid("record attribute list"));
    };
    out.push_str(&record.name);
    write_list(values, out, write_parameter)
}

/// Append a complete entity instance, including its terminating semicolon.
///
/// # Errors
/// Returns an error if any record is not representable.
pub fn write_entity(entity: &EntityInstance, out: &mut String) -> Result<()> {
    match entity {
        EntityInstance::Simple { id, record } => {
            write!(out, "#{id}=")?;
            write_record(record, out)?;
        }
        EntityInstance::Complex { id, subsuper } => {
            if subsuper.0.is_empty() {
                return Err(TextError::Invalid("empty complex instance"));
            }
            write!(out, "#{id}=(")?;
            for record in &subsuper.0 {
                write_record(record, out)?;
            }
            out.push(')');
        }
    }
    out.push(';');
    Ok(())
}

fn write_resource(value: &str, out: &mut String) -> Result<()> {
    if value.contains('>') {
        return Err(TextError::Invalid("resource"));
    }
    write!(out, "<{value}>")?;
    Ok(())
}

fn write_anchor_item(item: &AnchorItem, out: &mut String) -> Result<()> {
    match item {
        AnchorItem::Integer(value) => write!(out, "{value}")?,
        AnchorItem::Real(value) => write_real(*value, out)?,
        AnchorItem::String(value) => write_string(value, out)?,
        AnchorItem::Binary(value) => write!(out, "{value}")?,
        AnchorItem::Enumeration(value) => write_enum(value, out)?,
        AnchorItem::NotProvided => out.push('$'),
        AnchorItem::Name(name) => write_name(name, out)?,
        AnchorItem::Resource(uri) => write_resource(&uri.0, out)?,
        AnchorItem::List(items) => write_list(items, out, write_anchor_item)?,
    }
    Ok(())
}

/// Encode an unsigned exchange, including header, anchors, references and all
/// DATA sections. The AST's decoded strings and numeric kinds are preserved.
///
/// # Errors
/// Rejects signed exchanges (canonicalization invalidates signatures), empty
/// headers, and malformed or unrepresentable AST values.
pub fn write_exchange(exchange: &Exchange) -> Result<String> {
    if !exchange.signature.is_empty() {
        return Err(TextError::SignedExchange);
    }
    if exchange.header.is_empty() {
        return Err(TextError::Invalid("empty header"));
    }
    let mut out = String::from("ISO-10303-21;\nHEADER;\n");
    for record in &exchange.header {
        write_record(record, &mut out)?;
        out.push_str(";\n");
    }
    out.push_str("ENDSEC;\n");
    if !exchange.anchor.is_empty() {
        out.push_str("ANCHOR;\n");
        for anchor in &exchange.anchor {
            write_resource(&anchor.name, &mut out)?;
            out.push('=');
            write_anchor_item(&anchor.item, &mut out)?;
            for (name, value) in &anchor.tags {
                if !matches!(crate::parser::token::tag_name(name), Ok(("", _)))
                {
                    return Err(TextError::Invalid("anchor tag name"));
                }
                write!(out, "{{{name}:")?;
                write_anchor_item(value, &mut out)?;
                out.push('}');
            }
            out.push_str(";\n");
        }
        out.push_str("ENDSEC;\n");
    }
    if !exchange.reference.is_empty() {
        out.push_str("REFERENCE;\n");
        for reference in &exchange.reference {
            if !matches!(reference.name, Name::Entity(_) | Name::Value(_)) {
                return Err(TextError::Invalid("reference definition name"));
            }
            write_name(&reference.name, &mut out)?;
            out.push('=');
            write_resource(&reference.resource.0, &mut out)?;
            out.push_str(";\n");
        }
        out.push_str("ENDSEC;\n");
    }
    for section in &exchange.data {
        out.push_str("DATA");
        if !section.meta.is_empty() {
            write_list(&section.meta, &mut out, write_parameter)?;
        }
        out.push_str(";\n");
        for entity in &section.entities {
            write_entity(entity, &mut out)?;
            out.push('\n');
        }
        out.push_str("ENDSEC;\n");
    }
    out.push_str("END-ISO-10303-21;\n");
    Ok(out)
}
