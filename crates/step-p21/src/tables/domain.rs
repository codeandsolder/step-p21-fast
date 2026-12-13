//! EXPRESS structural domains checked before typed wire hydration.
use super::{
    numeric::{self, NumericContext, NumericInstruction, NumericValue},
    references::ReferenceTypes,
    uniqueness::UniqueKeys,
};
use crate::{
    ast::{Name, Parameter},
    error::{Error, Result},
};
use std::{borrow::Cow, collections::HashSet};

/// Aggregate bounds may be constant, unbounded, or depend on EXPRESS
/// expressions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum AggregateKind {
    List,
    Set,
    Bag,
    Array,
}

/// Structural constraints on a wire value. Named references use function
/// pointers so recursive SELECT and aggregate declarations need not expand
/// their entire schema at code generation time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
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
    Named(NamedDomain),
    Select(&'static [Self]),
}

/// A named schema declaration. Its keyword identifies it within a generated
/// schema; the resolver is an implementation detail, not part of equality.
#[derive(Debug, Clone, Copy)]
pub struct NamedDomain {
    pub keyword: &'static str,
    pub resolve: fn() -> Domain,
}

impl NamedDomain {
    fn domain(self) -> Domain {
        (self.resolve)()
    }
}

impl PartialEq for NamedDomain {
    fn eq(&self, other: &Self) -> bool {
        self.keyword == other.keyword
    }
}
impl Eq for NamedDomain {}
impl PartialOrd for NamedDomain {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for NamedDomain {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.keyword.cmp(other.keyword)
    }
}

/// Primitive scalar domains, distinct from an unconstrained manual holder.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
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
        let (original, value) = original.unwrap_wire(value);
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

    fn unwrap_wire(mut self, mut value: &Parameter) -> (Self, &Parameter) {
        while let Self::Named(named) = self {
            if let Parameter::Typed { keyword, parameter } = value
                && keyword.as_ref() == named.keyword
            {
                value = parameter;
            }
            self = named.domain();
        }
        (self, value)
    }

    fn fundamental(mut self) -> Self {
        while let Self::Named(named) = self {
            self = named.domain();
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
            Self::Named(named) => match named.domain() {
                Self::Select(alternatives) => {
                    Self::Select(alternatives).reference_types()
                }
                _ => Some(ReferenceTypes::One(ReferenceType::Defined(
                    named.keyword,
                ))),
            },
            Self::Select(alternatives) => Some(ReferenceTypes::alternatives(
                alternatives
                    .iter()
                    .filter_map(|alternative| match alternative {
                        Self::Entity(name) => Some(ReferenceType::Entity(name)),
                        Self::Named(named) => {
                            Some(ReferenceType::Defined(named.keyword))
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
        // redeclaration; the resolver checks their payload separately.
        for &kind in original_types.as_slice() {
            if let ReferenceType::Defined(name) = kind
                && (!original.select_reference()
                    || self.selected_domain(name).is_some())
            {
                narrowed.push(kind);
            }
        }
        Some(ReferenceTypes::alternatives(narrowed))
    }

    pub(super) fn select_reference(self) -> bool {
        match self {
            Self::Select(_) => true,
            Self::Named(named) => matches!(named.domain(), Self::Select(_)),
            Self::Optional(inner) => inner.select_reference(),
            _ => false,
        }
    }

    pub(super) fn selected_domain(self, wire: &str) -> Option<Self> {
        if let Self::Optional(inner) = self {
            return inner.selected_domain(wire);
        }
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
        while let Self::Named(named) = self {
            let inner = named.domain();
            if named.keyword == wire {
                return Some(inner);
            }
            self = inner;
        }
        None
    }

    pub(super) fn numeric_reads(
        self,
    ) -> impl Iterator<Item = (numeric::NumericAttribute, numeric::NumericRead)>
    {
        let mut pending = vec![self];
        let mut seen = HashSet::new();
        let mut reads = std::collections::BTreeSet::new();
        while let Some(domain) = pending.pop() {
            let bounds = match domain {
                Self::RealPrecision(precision) => [Some(precision), None],
                Self::String { width, .. } | Self::Binary { width, .. } => {
                    [width, None]
                }
                Self::Aggregate {
                    lower,
                    upper,
                    element,
                    ..
                } => {
                    pending.push(*element);
                    [Some(lower), Some(upper)]
                }
                Self::Named(named) => {
                    if seen.insert(named.keyword) {
                        pending.push(named.domain());
                    }
                    [None, None]
                }
                Self::Optional(inner) => {
                    pending.push(*inner);
                    [None, None]
                }
                Self::Select(alternatives) => {
                    pending.extend(alternatives.iter().copied());
                    [None, None]
                }
                _ => [None, None],
            };
            for bound in bounds.into_iter().flatten() {
                if let BoundValue::Dynamic(program) = bound {
                    reads.extend(program.iter().filter_map(|instruction| {
                        match instruction {
                            NumericInstruction::Read(attribute, read) => {
                                Some((*attribute, *read))
                            }
                            _ => None,
                        }
                    }));
                }
            }
        }
        reads.into_iter()
    }

    pub(super) fn equality_key(
        self,
        value: &Parameter,
    ) -> Result<Option<ValueKey<'_>>> {
        self.check(value, true, None)
    }

    fn indirect_reference(self) -> bool {
        self.reference_types().is_some_and(|types| {
            types
                .as_slice()
                .iter()
                .any(|kind| matches!(kind, super::ReferenceType::Defined(_)))
        })
    }

    fn reference_key<'a>(
        self,
        name: &'a Name,
        key: bool,
        context: Option<&dyn NumericContext>,
    ) -> Option<ValueKey<'a>> {
        if let Some(context) = context {
            context.reference(self, name);
        }
        key.then(|| {
            if self.indirect_reference() {
                ValueKey::Indirect(Cow::Borrowed(name))
            } else {
                ValueKey::Reference(Cow::Borrowed(name))
            }
        })
    }

    fn check<'a>(
        self,
        value: &'a Parameter,
        key: bool,
        context: Option<&dyn NumericContext>,
    ) -> Result<Option<ValueKey<'a>>> {
        if let Parameter::Ref(name) = value {
            return Ok(self.reference_key(name, key, context));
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
                Ok(key.then_some(ValueKey::Binary(Cow::Borrowed(binary))))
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
                Ok(key.then_some(ValueKey::EnumMember(
                    name,
                    Cow::Borrowed(value),
                )))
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
                Ok(key.then_some(ValueKey::String(Cow::Borrowed(string))))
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
            Self::Named(named) => {
                let inner = match value {
                    Parameter::Typed {
                        keyword: actual,
                        parameter,
                    } if actual.as_ref() == named.keyword => parameter,
                    _ => value,
                };
                named.domain().check(inner, key, context)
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
            Domain::Named(named) if named.keyword == keyword => {
                Some(named.domain())
            }
            _ => None,
        })
        .ok_or_else(|| Error::UnknownSelectAlternative(keyword.to_owned()))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum WidthKind {
    String,
    Binary,
}

/// A numeric domain predicate stores only its observation, not the source AST.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum NumericCheck {
    Width {
        width: Option<BoundValue>,
        fixed: bool,
        actual: usize,
        kind: WidthKind,
    },
    Precision(BoundValue),
    Count {
        kind: AggregateKind,
        lower: BoundValue,
        upper: BoundValue,
        actual: usize,
    },
}

impl NumericCheck {
    pub(super) fn reads(
        self,
    ) -> impl Iterator<Item = (numeric::NumericAttribute, numeric::NumericRead)>
    {
        let bounds = match self {
            Self::Width { width, .. } => [width, None],
            Self::Precision(precision) => [Some(precision), None],
            Self::Count { lower, upper, .. } => [Some(lower), Some(upper)],
        };
        bounds.into_iter().flatten().flat_map(|bound| {
            let program = match bound {
                BoundValue::Dynamic(program) => program,
                _ => &[],
            };
            super::numeric_inputs::program_reads(program)
        })
    }

    pub(super) fn evaluate(
        self,
        context: Option<&dyn NumericContext>,
    ) -> Result<()> {
        match self {
            Self::Width {
                width,
                fixed,
                actual,
                kind,
            } => validate_width(width, fixed, actual, kind, context),
            Self::Precision(precision) => {
                validate_precision(precision, context)
            }
            Self::Count {
                kind,
                lower,
                upper,
                actual,
            } => validate_count(kind, lower, upper, actual, context),
        }
    }

    fn check(self, context: Option<&dyn NumericContext>) -> Result<()> {
        match self.evaluate(context) {
            Err(Error::PendingNumericReference(_))
                if context
                    .is_some_and(|context| context.defer_numeric(self)) =>
            {
                Ok(())
            }
            result => result,
        }
    }
}

fn check_width(
    width: Option<BoundValue>,
    fixed: bool,
    actual: usize,
    kind: WidthKind,
    context: Option<&dyn NumericContext>,
) -> Result<()> {
    NumericCheck::Width {
        width,
        fixed,
        actual,
        kind,
    }
    .check(context)
}

fn check_count(
    kind: AggregateKind,
    lower: BoundValue,
    upper: BoundValue,
    actual: usize,
    context: Option<&dyn NumericContext>,
) -> Result<()> {
    NumericCheck::Count {
        kind,
        lower,
        upper,
        actual,
    }
    .check(context)
}

fn validate_width(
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
    if !matches!(value, Parameter::Integer(_) | Parameter::Real(_)) {
        return Err(Error::DomainShape("REAL"));
    }
    NumericCheck::Precision(precision).check(context)
}

fn validate_precision(
    precision: BoundValue,
    context: Option<&dyn NumericContext>,
) -> Result<()> {
    let precision = positive_count(precision, "REAL precision", context)?;
    let supported = f64::DIGITS as usize;
    if precision > supported {
        return Err(Error::UnsupportedRealPrecision {
            required: precision,
            supported,
        });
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

fn validate_count(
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
    let mut seen = UniqueKeys::new(unique, values.len());
    for (index, value) in values.iter().enumerate() {
        narrowed.validate_restriction(*original, value, context)?;
        if unique
            && let Some(key) = original.check(value, true, Some(context))?
        {
            seen.insert(index, key)?;
        }
    }
    seen.finish(Some(context));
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
    let mut seen = UniqueKeys::new(unique, values.len());
    let mut all_known = true;
    for (index, value) in values.iter().enumerate() {
        let candidate = element.check(value, key || unique, context)?;
        if let Some(candidate) = candidate {
            if key {
                if unique {
                    seen.insert(index, candidate.clone())?;
                }
                keys.push(candidate);
            } else if unique {
                seen.insert(index, candidate)?;
            }
        } else if key {
            // An indeterminate element does not establish value equality.
            all_known = false;
        }
    }
    seen.finish(context);
    if !key || !all_known {
        return Ok(None);
    }
    let unordered = matches!(kind, AggregateKind::Set | AggregateKind::Bag);
    if unordered {
        keys.sort_unstable();
    }
    Ok(Some(ValueKey::Aggregate { unordered, keys }))
}

/// Equality of known inline values. Numeric representations are normalized,
/// unordered aggregate children are sorted by their schema, and entity
/// references retain their identity. Indeterminate values do not compare equal.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(super) enum ValueKey<'a> {
    Integer(i64),
    Real(u64),
    String(Cow<'a, str>),
    Binary(Cow<'a, crate::primitive::Binary>),
    Enumeration(Cow<'a, str>),
    EnumMember(&'static str, Cow<'a, str>),
    Reference(Cow<'a, Name>),
    Indirect(Cow<'a, Name>),
    Typed(Cow<'a, str>, Box<Self>),
    Aggregate { unordered: bool, keys: Vec<Self> },
}

impl<'a> ValueKey<'a> {
    pub(super) fn indirect(&self) -> bool {
        match self {
            Self::Indirect(_) => true,
            Self::Aggregate { keys, .. } => keys.iter().any(Self::indirect),
            Self::Typed(_, key) => key.indirect(),
            _ => false,
        }
    }

    pub(super) fn into_owned(self) -> ValueKey<'static> {
        match self {
            Self::Integer(value) => ValueKey::Integer(value),
            Self::Real(value) => ValueKey::Real(value),
            Self::String(value) => {
                ValueKey::String(Cow::Owned(value.into_owned()))
            }
            Self::Binary(value) => {
                ValueKey::Binary(Cow::Owned(value.into_owned()))
            }
            Self::Enumeration(value) => {
                ValueKey::Enumeration(Cow::Owned(value.into_owned()))
            }
            Self::EnumMember(name, value) => {
                ValueKey::EnumMember(name, Cow::Owned(value.into_owned()))
            }
            Self::Reference(name) => {
                ValueKey::Reference(Cow::Owned(name.into_owned()))
            }
            Self::Indirect(name) => {
                ValueKey::Indirect(Cow::Owned(name.into_owned()))
            }
            Self::Typed(name, key) => ValueKey::Typed(
                Cow::Owned(name.into_owned()),
                Box::new(key.into_owned()),
            ),
            Self::Aggregate { unordered, keys } => ValueKey::Aggregate {
                unordered,
                keys: keys.into_iter().map(Self::into_owned).collect(),
            },
        }
    }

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
            Parameter::String(value) => {
                Some(Self::String(Cow::Borrowed(value)))
            }
            Parameter::Binary(value) => {
                Some(Self::Binary(Cow::Borrowed(value)))
            }
            Parameter::Enumeration(value) => {
                Some(Self::Enumeration(Cow::Borrowed(value)))
            }
            Parameter::Ref(value) => {
                Some(Self::Reference(Cow::Borrowed(value)))
            }
            Parameter::Typed { keyword, parameter } => Some(Self::Typed(
                Cow::Borrowed(keyword),
                Box::new(Self::untyped(parameter)?),
            )),
            Parameter::List(values) => Some(Self::Aggregate {
                unordered: false,
                keys: values
                    .iter()
                    .map(Self::untyped)
                    .collect::<Option<_>>()?,
            }),
            Parameter::NotProvided | Parameter::Omitted => None,
        }
    }
}
