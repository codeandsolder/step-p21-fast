//! EXPRESS structural domains checked before typed wire hydration.
use crate::{
    ast::{Name, Parameter},
    error::{Error, Result},
};
use std::collections::HashSet;

/// Aggregate bounds may be constant, unbounded, or depend on EXPRESS
/// expressions.
#[derive(Debug, Clone, Copy)]
pub enum BoundValue {
    Integer(i64),
    Unbounded,
    Dynamic(&'static str),
}

#[derive(Debug, Clone, Copy)]
pub enum AggregateKind {
    List,
    Set,
    Bag,
    Array,
}

/// Structural constraints on a wire value. Named references use function
/// pointers so recursive SELECT and aggregate declarations need not expand
/// their entire schema at code generation time.
#[derive(Debug, Clone, Copy)]
pub enum Domain {
    Unconstrained,
    Entity,
    String {
        width: usize,
        fixed: bool,
    },
    Binary {
        width: Option<usize>,
        fixed: bool,
    },
    Enumeration {
        name: &'static str,
        members: &'static [&'static str],
    },
    Optional(&'static Self),
    Aggregate {
        kind: AggregateKind,
        lower: BoundValue,
        upper: BoundValue,
        unique: bool,
        element: &'static Self,
    },
    Named {
        keyword: &'static str,
        domain: fn() -> Self,
    },
    Select(&'static [Self]),
}

impl Domain {
    /// Check the constraints of an explicitly encoded value.
    ///
    /// # Errors
    /// Reports invalid cardinalities, widths, duplicates, or an unevaluable
    /// dynamic bound. References are resolved by typed graph lookup.
    pub fn validate(self, value: &Parameter) -> Result<()> {
        self.check(value, false).map(drop)
    }

    fn check(
        self,
        value: &Parameter,
        key: bool,
    ) -> Result<Option<ValueKey<'_>>> {
        if let Parameter::Ref(name) = value {
            return Ok(key.then_some(ValueKey::Reference(name)));
        }
        match self {
            Self::Binary { width, fixed } => {
                let Parameter::Binary(binary) = value else {
                    return Err(Error::DomainShape("binary"));
                };
                let actual = binary.bit_len();
                if let Some(width) = width
                    && (actual > width || (fixed && actual != width))
                {
                    return Err(Error::BinaryWidth {
                        width,
                        fixed,
                        actual,
                    });
                }
                Ok(key.then_some(ValueKey::Binary(binary)))
            }
            Self::Enumeration { name, members } => {
                let Parameter::Enumeration(value) = value else {
                    return Err(Error::DomainShape("enumeration"));
                };
                if !members.contains(&value.as_str()) {
                    return Err(Error::UnknownEnumerationMember {
                        enumeration: name,
                        member: value.clone(),
                    });
                }
                Ok(key.then_some(ValueKey::EnumMember(name, value)))
            }
            Self::Optional(inner) => {
                if matches!(value, Parameter::NotProvided) {
                    Ok(None)
                } else {
                    inner.check(value, key)
                }
            }
            Self::String { width, fixed } => {
                let Parameter::String(string) = value else {
                    return Err(Error::DomainShape("string"));
                };
                let actual = string.chars().count();
                if actual > width || (fixed && actual != width) {
                    return Err(Error::StringWidth {
                        width,
                        fixed,
                        actual,
                    });
                }
                Ok(key.then_some(ValueKey::String(string)))
            }
            Self::Aggregate {
                kind,
                lower,
                upper,
                unique,
                element,
            } => {
                let Parameter::List(values) = value else {
                    return Err(Error::DomainShape("aggregate"));
                };
                check_count(kind, lower, upper, values.len())?;
                check_elements(kind, element, unique, values, key)
            }
            Self::Named { keyword, domain } => {
                let inner = match value {
                    Parameter::Typed {
                        keyword: actual,
                        parameter,
                    } if actual.as_ref() == keyword => parameter,
                    _ => value,
                };
                domain().check(inner, key)
            }
            Self::Select(alternatives) => {
                if let Parameter::Typed { keyword, parameter } = value
                    && let Some(domain) = Self::find_alternative(
                        alternatives,
                        keyword,
                        &mut HashSet::new(),
                    )
                {
                    return domain.check(parameter, key);
                }
                Ok(if key { ValueKey::untyped(value) } else { None })
            }
            Self::Entity => Ok(None),
            Self::Unconstrained => {
                Ok(if key { ValueKey::untyped(value) } else { None })
            }
        }
    }

    fn find_alternative(
        alternatives: &[Self],
        target: &str,
        visited: &mut HashSet<&'static str>,
    ) -> Option<Self> {
        for alternative in alternatives {
            if let Self::Named { keyword, domain } = alternative {
                if *keyword == target {
                    return Some(domain());
                }
                if visited.insert(keyword)
                    && let Self::Select(nested) = domain()
                    && let Some(found) =
                        Self::find_alternative(nested, target, visited)
                {
                    return Some(found);
                }
            }
        }
        None
    }
}

fn check_count(
    kind: AggregateKind,
    lower: BoundValue,
    upper: BoundValue,
    actual: usize,
) -> Result<()> {
    let lower = match lower {
        BoundValue::Integer(value) => i128::from(value),
        BoundValue::Dynamic(expr) => {
            return Err(Error::DynamicAggregateBound(expr));
        }
        BoundValue::Unbounded => {
            return Err(Error::DomainShape("finite lower bound"));
        }
    };
    let upper = match upper {
        BoundValue::Integer(value) => Some(i128::from(value)),
        BoundValue::Unbounded => None,
        BoundValue::Dynamic(expr) => {
            return Err(Error::DynamicAggregateBound(expr));
        }
    };
    let (min, max) = if matches!(kind, AggregateKind::Array) {
        let count =
            upper.ok_or(Error::DomainShape("finite array bound"))? - lower + 1;
        (count, Some(count))
    } else {
        (lower, upper)
    };
    let count = i128::try_from(actual)
        .map_err(|_| Error::DomainShape("aggregate count"))?;
    if count < min || max.is_some_and(|max| count > max) {
        return Err(Error::AggregateCardinality { min, max, actual });
    }
    Ok(())
}

fn check_elements<'a>(
    kind: AggregateKind,
    element: &Domain,
    unique: bool,
    values: &'a [Parameter],
    key: bool,
) -> Result<Option<ValueKey<'a>>> {
    let mut keys = if key {
        Vec::with_capacity(values.len())
    } else {
        Vec::new()
    };
    let mut seen = if unique {
        HashSet::with_capacity(values.len())
    } else {
        HashSet::new()
    };
    let mut all_known = true;
    for (index, value) in values.iter().enumerate() {
        let candidate = element.check(value, key || unique)?;
        if let Some(candidate) = candidate {
            if key {
                if unique && !seen.insert(candidate.clone()) {
                    return Err(Error::DuplicateAggregateElement(index));
                }
                keys.push(candidate);
            } else if unique && !seen.insert(candidate) {
                return Err(Error::DuplicateAggregateElement(index));
            }
        } else if key {
            // An indeterminate element does not establish value equality.
            all_known = false;
        }
    }
    if !key || !all_known {
        return Ok(None);
    }
    if matches!(kind, AggregateKind::Set | AggregateKind::Bag) {
        keys.sort_unstable();
    }
    Ok(Some(ValueKey::Aggregate(keys)))
}

/// Equality of known inline values. Numeric representations are normalized,
/// unordered aggregate children are sorted by their schema, and entity
/// references retain their identity. Indeterminate values do not compare equal.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum ValueKey<'a> {
    Integer(i64),
    Real(u64),
    String(&'a str),
    Binary(&'a crate::primitive::Binary),
    Enumeration(&'a str),
    EnumMember(&'static str, &'a str),
    Reference(&'a Name),
    Typed(&'a str, Box<Self>),
    Aggregate(Vec<Self>),
}

impl<'a> ValueKey<'a> {
    fn untyped(value: &'a Parameter) -> Option<Self> {
        match value {
            Parameter::Integer(value) => Some(Self::Integer(*value)),
            Parameter::Real(value) => {
                if *value == 0.0 {
                    return Some(Self::Integer(0));
                }
                if let Some(integer) = exact_integer(*value)
                    .and_then(|value| i64::try_from(value).ok())
                {
                    return Some(Self::Integer(integer));
                }
                Some(Self::Real(value.to_bits()))
            }
            Parameter::String(value) => Some(Self::String(value)),
            Parameter::Binary(value) => Some(Self::Binary(value)),
            Parameter::Enumeration(value) => Some(Self::Enumeration(value)),
            Parameter::Ref(value) => Some(Self::Reference(value)),
            Parameter::Typed { keyword, parameter } => {
                Some(Self::Typed(keyword, Box::new(Self::untyped(parameter)?)))
            }
            Parameter::List(values) => Some(Self::Aggregate(
                values.iter().map(Self::untyped).collect::<Option<_>>()?,
            )),
            Parameter::NotProvided | Parameter::Omitted => None,
        }
    }
}

/// Convert the binary floating-point representation to an integer only if it
/// is exactly integral. This avoids aliasing distinct integers above 2^53.
fn exact_integer(value: f64) -> Option<i128> {
    let bits = value.to_bits();
    let exponent = i32::try_from((bits >> 52) & 0x7ff).ok()? - 1023 - 52;
    let mantissa = (bits & ((1_u64 << 52) - 1)) | (1_u64 << 52);
    if value == 0.0 {
        return Some(0);
    }
    if !value.is_finite() || !(-52..=63).contains(&exponent) {
        return None;
    }
    let magnitude = if exponent < 0 {
        let shift = exponent.unsigned_abs();
        let mask = (1_u64 << shift) - 1;
        if mantissa & mask != 0 {
            return None;
        }
        i128::from(mantissa >> shift)
    } else {
        i128::from(mantissa) << exponent.unsigned_abs()
    };
    Some(if value.is_sign_negative() {
        -magnitude
    } else {
        magnitude
    })
}
