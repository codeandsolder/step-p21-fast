//! EXPRESS structural domains checked before typed wire hydration.
use super::{
    numeric::{self, NumericContext, NumericInstruction, NumericValue},
    references::ReferenceTypes,
};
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
    Dynamic(&'static [NumericInstruction]),
    Unsupported(&'static str),
}

impl BoundValue {
    fn resolve(self, context: Option<&dyn NumericContext>) -> Result<Self> {
        match self {
            Self::Dynamic(program) => {
                match numeric::evaluate(program, context)? {
                    NumericValue::Integer(value) => {
                        i64::try_from(value).map(Self::Integer).map_err(|_| {
                            Error::NumericEvaluation(
                                "integer specification out of range",
                            )
                        })
                    }
                    NumericValue::Indeterminate => Ok(Self::Unbounded),
                    NumericValue::Real(_) => Err(Error::NumericEvaluation(
                        "type specification requires an integer",
                    )),
                }
            }
            other => Ok(other),
        }
    }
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
    Scalar(ScalarDomain),
    Entity(&'static str),
    RealPrecision(BoundValue),
    String {
        width: Option<BoundValue>,
        fixed: bool,
    },
    Binary {
        width: Option<BoundValue>,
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

/// Primitive scalar domains, distinct from an unconstrained manual holder.
#[derive(Debug, Clone, Copy)]
pub enum ScalarDomain {
    Integer,
    Number,
    Boolean,
    Logical,
}

impl ScalarDomain {
    fn validate(self, value: &Parameter, narrowed: bool) -> Result<()> {
        let valid = match (self, value) {
            (Self::Integer | Self::Number, Parameter::Integer(_)) => true,
            (Self::Number, Parameter::Real(value)) => value.is_finite(),
            (Self::Integer, Parameter::Real(value)) => {
                narrowed && value.is_finite() && value.fract() == 0.0
            }
            (Self::Boolean | Self::Logical, Parameter::Enumeration(label)) => {
                matches!(label.as_str(), "T" | "F")
                    || (matches!(self, Self::Logical) && label == "U")
            }
            _ => false,
        };
        if valid {
            Ok(())
        } else {
            Err(Error::DomainShape(match self {
                Self::Integer => "INTEGER",
                Self::Number => "NUMBER",
                Self::Boolean => "BOOLEAN",
                Self::Logical => "LOGICAL",
            }))
        }
    }
}

impl Domain {
    /// Check the constraints of an explicitly encoded value.
    ///
    /// # Errors
    /// Reports invalid cardinalities, widths, duplicates, or an unevaluable
    /// dynamic bound. References are resolved by typed graph lookup.
    pub fn validate(self, value: &Parameter) -> Result<()> {
        self.validate_in(value, None)
    }

    pub(super) fn validate_in(
        self,
        value: &Parameter,
        context: Option<&dyn NumericContext>,
    ) -> Result<()> {
        self.check(value, false, context).map(drop)
    }

    /// Check a narrower semantic domain against the original wire mapping.
    ///
    /// In particular, NUMBER encoded as REAL can denote an INTEGER, and
    /// a selected defined type keeps the original SELECT's keyword.
    pub(super) fn validate_restriction(
        self,
        original: Self,
        value: &Parameter,
        context: &dyn NumericContext,
    ) -> Result<()> {
        if let Parameter::Ref(name) = value {
            context.restricted_reference(original, self, name);
            return Ok(());
        }
        let original = original.fundamental();
        let narrowed = self.fundamental();
        if matches!(value, Parameter::NotProvided) {
            return if matches!(narrowed, Self::Optional(_)) {
                Ok(())
            } else {
                Err(Error::DomainShape(
                    "required narrowed attribute or element",
                ))
            };
        }
        match (original, narrowed, value) {
            (
                Self::Select(original),
                _,
                Parameter::Typed { keyword, parameter },
            ) => {
                let wire = select_wire_domain(original, keyword)?;
                let restricted =
                    self.selected_domain(keyword).ok_or_else(|| {
                        Error::UnknownSelectAlternative(keyword.to_string())
                    })?;
                restricted.validate_restriction(wire, parameter, context)
            }
            (
                Self::Aggregate {
                    element: original, ..
                },
                Self::Aggregate {
                    kind,
                    lower,
                    upper,
                    unique,
                    element,
                },
                Parameter::List(values),
            ) => {
                check_count(kind, lower, upper, values.len(), Some(context))?;
                check_restricted_elements(
                    original, element, unique, values, context,
                )
            }
            (Self::Optional(original), _, _) => {
                self.validate_restriction(*original, value, context)
            }
            (_, Self::Optional(inner), _) => {
                inner.validate_restriction(original, value, context)
            }
            (_, Self::Scalar(scalar), _) => scalar.validate(value, true),
            _ => narrowed.validate_in(value, Some(context)),
        }
    }

    fn fundamental(mut self) -> Self {
        while let Self::Named { domain, .. } = self {
            self = domain();
        }
        self
    }

    pub(super) fn requires_integer(self) -> bool {
        matches!(self.fundamental(), Self::Scalar(ScalarDomain::Integer))
    }

    pub(super) fn reference_types(self) -> Option<ReferenceTypes> {
        use super::ReferenceType;
        match self {
            Self::Entity(name) => {
                Some(ReferenceTypes::One(ReferenceType::Entity(name)))
            }
            Self::Optional(inner) => inner.reference_types(),
            Self::Named { keyword, domain } => match domain() {
                Self::Select(alternatives) => {
                    Self::Select(alternatives).reference_types()
                }
                _ => Some(ReferenceTypes::One(ReferenceType::Defined(keyword))),
            },
            Self::Select(alternatives) => Some(ReferenceTypes::alternatives(
                alternatives
                    .iter()
                    .filter_map(|alternative| match alternative {
                        Self::Entity(name) => Some(ReferenceType::Entity(name)),
                        Self::Named { keyword, .. } => {
                            Some(ReferenceType::Defined(keyword))
                        }
                        _ => None,
                    })
                    .collect(),
            )),
            Self::Unconstrained => None,
            _ => Some(ReferenceTypes::Alternatives(Vec::new())),
        }
    }

    pub(super) fn restricted_reference_types(
        self,
        original: Self,
    ) -> Option<ReferenceTypes> {
        use super::ReferenceType;
        let narrowed_types = self.reference_types()?;
        let original_types = original.reference_types()?;
        // Pure entity restrictions are the common case and require no
        // new allocation or rewriting of defined-type identities.
        if original_types
            .as_slice()
            .iter()
            .all(|kind| matches!(kind, ReferenceType::Entity(_)))
        {
            return Some(narrowed_types);
        }
        let mut narrowed: Vec<_> = narrowed_types
            .as_slice()
            .iter()
            .copied()
            .filter(|kind| matches!(kind, ReferenceType::Entity(_)))
            .collect();
        // Defined values retain their original wire identity under a
        // redeclaration. Value-level restrictions need a separate resolver.
        for &kind in original_types.as_slice() {
            if let ReferenceType::Defined(name) = kind {
                if !matches!(original.fundamental(), Self::Select(_))
                    || self.selected_domain(name).is_some()
                {
                    narrowed.push(kind);
                }
            }
        }
        Some(ReferenceTypes::alternatives(narrowed))
    }

    fn selected_domain(self, wire: &str) -> Option<Self> {
        // Only direct SELECT declarations flatten. Aliases which are
        // themselves alternatives keep their keyword, including aliases of
        // a recursive SELECT.
        if let Some(selected) = self.named_alternative(wire) {
            return Some(selected);
        }
        let terminal = self.fundamental();
        if let Self::Select(alternatives) = terminal {
            alternatives
                .iter()
                .find_map(|alternative| alternative.named_alternative(wire))
        } else {
            None
        }
    }

    fn named_alternative(mut self, wire: &str) -> Option<Self> {
        while let Self::Named { keyword, domain } = self {
            let inner = domain();
            if keyword == wire {
                return Some(inner);
            }
            self = inner;
        }
        None
    }

    fn check<'a>(
        self,
        value: &'a Parameter,
        key: bool,
        context: Option<&dyn NumericContext>,
    ) -> Result<Option<ValueKey<'a>>> {
        if let Parameter::Ref(name) = value {
            if let Some(context) = context {
                context.reference(self, name);
            }
            return Ok(key.then_some(ValueKey::Reference(name)));
        }
        match self {
            Self::Scalar(scalar) => {
                scalar.validate(value, false)?;
                Ok(if key { ValueKey::untyped(value) } else { None })
            }
            Self::Binary { width, fixed } => {
                let Parameter::Binary(binary) = value else {
                    return Err(Error::DomainShape("binary"));
                };
                check_width(
                    width,
                    fixed,
                    binary.bit_len(),
                    WidthKind::Binary,
                    context,
                )?;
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
                    inner.check(value, key, context)
                }
            }
            Self::String { width, fixed } => {
                let Parameter::String(string) = value else {
                    return Err(Error::DomainShape("string"));
                };
                check_width(
                    width,
                    fixed,
                    string.chars().count(),
                    WidthKind::String,
                    context,
                )?;
                Ok(key.then_some(ValueKey::String(string)))
            }
            Self::RealPrecision(precision) => {
                check_real_precision(precision, value, context)?;
                Ok(if key { ValueKey::untyped(value) } else { None })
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
                check_count(kind, lower, upper, values.len(), context)?;
                check_elements(kind, element, unique, values, key, context)
            }
            Self::Named { keyword, domain } => {
                let inner = match value {
                    Parameter::Typed {
                        keyword: actual,
                        parameter,
                    } if actual.as_ref() == keyword => parameter,
                    _ => value,
                };
                domain().check(inner, key, context)
            }
            Self::Select(alternatives) => {
                let Parameter::Typed { keyword, parameter } = value else {
                    return Err(Error::DomainShape(
                        "typed SELECT value or reference",
                    ));
                };
                select_wire_domain(alternatives, keyword)?
                    .check(parameter, key, context)
            }
            Self::Entity(_) => Ok(None),
            Self::Unconstrained => {
                Ok(if key { ValueKey::untyped(value) } else { None })
            }
        }
    }
}

fn select_wire_domain(
    alternatives: &[Domain],
    keyword: &str,
) -> Result<Domain> {
    alternatives
        .iter()
        .find_map(|candidate| match candidate {
            Domain::Named {
                keyword: name,
                domain,
            } if *name == keyword => Some(domain()),
            _ => None,
        })
        .ok_or_else(|| Error::UnknownSelectAlternative(keyword.to_owned()))
}

#[derive(Clone, Copy)]
enum WidthKind {
    String,
    Binary,
}

fn check_width(
    width: Option<BoundValue>,
    fixed: bool,
    actual: usize,
    kind: WidthKind,
    context: Option<&dyn NumericContext>,
) -> Result<()> {
    let label = match kind {
        WidthKind::String => "STRING width",
        WidthKind::Binary => "BINARY width",
    };
    if let Some(width) = width
        .map(|width| positive_count(width, label, context))
        .transpose()?
        && (actual > width || (fixed && actual != width))
    {
        return Err(match kind {
            WidthKind::String => Error::StringWidth {
                width,
                fixed,
                actual,
            },
            WidthKind::Binary => Error::BinaryWidth {
                width,
                fixed,
                actual,
            },
        });
    }
    Ok(())
}

fn check_real_precision(
    precision: BoundValue,
    value: &Parameter,
    context: Option<&dyn NumericContext>,
) -> Result<()> {
    let precision = positive_count(precision, "REAL precision", context)?;
    // Part 21 does not encode the precision specification. It describes
    // minimum representation capacity, not the number of token characters.
    let supported = f64::DIGITS as usize;
    if precision > supported {
        return Err(Error::UnsupportedRealPrecision {
            required: precision,
            supported,
        });
    }
    if !matches!(value, Parameter::Integer(_) | Parameter::Real(_)) {
        return Err(Error::DomainShape("REAL"));
    }
    Ok(())
}

fn positive_count(
    value: BoundValue,
    kind: &'static str,
    context: Option<&dyn NumericContext>,
) -> Result<usize> {
    match value.resolve(context)? {
        BoundValue::Integer(value) if value > 0 => {
            usize::try_from(value).map_err(|_| Error::DomainShape(kind))
        }
        BoundValue::Unsupported(expression) => {
            Err(Error::DynamicTypeSpec { kind, expression })
        }
        _ => Err(Error::DomainShape(kind)),
    }
}

fn check_count(
    kind: AggregateKind,
    lower: BoundValue,
    upper: BoundValue,
    actual: usize,
    context: Option<&dyn NumericContext>,
) -> Result<()> {
    let lower = match lower.resolve(context)? {
        BoundValue::Integer(value) => i128::from(value),
        BoundValue::Unsupported(expr) => {
            return Err(Error::DynamicAggregateBound(expr));
        }
        BoundValue::Unbounded | BoundValue::Dynamic(_) => {
            return Err(Error::DomainShape("finite lower bound"));
        }
    };
    let upper = match upper.resolve(context)? {
        BoundValue::Integer(value) => Some(i128::from(value)),
        BoundValue::Unbounded => None,
        BoundValue::Dynamic(_) => {
            return Err(Error::NumericEvaluation("unresolved bound"));
        }
        BoundValue::Unsupported(expr) => {
            return Err(Error::DynamicAggregateBound(expr));
        }
    };
    if upper.is_some_and(|upper| upper < lower)
        || (!matches!(kind, AggregateKind::Array)
            && (lower < 0 || upper.is_some_and(|upper| upper < 0)))
    {
        return Err(Error::NumericEvaluation("invalid aggregate bounds"));
    }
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

fn check_restricted_elements(
    original: &Domain,
    narrowed: &Domain,
    unique: bool,
    values: &[Parameter],
    context: &dyn NumericContext,
) -> Result<()> {
    let mut seen = if unique {
        HashSet::with_capacity(values.len())
    } else {
        HashSet::new()
    };
    for (index, value) in values.iter().enumerate() {
        narrowed.validate_restriction(*original, value, context)?;
        if unique
            && let Some(key) = original.check(value, true, Some(context))?
            && !seen.insert(key)
        {
            return Err(Error::DuplicateAggregateElement(index));
        }
    }
    Ok(())
}

fn check_elements<'a>(
    kind: AggregateKind,
    element: &Domain,
    unique: bool,
    values: &'a [Parameter],
    key: bool,
    context: Option<&dyn NumericContext>,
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
        let candidate = element.check(value, key || unique, context)?;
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
                if let Some(integer) = numeric::exact_integer(*value)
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
