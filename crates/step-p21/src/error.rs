use serde::{de, ser};
use std::fmt;

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    InvalidBinary(#[from] crate::primitive::InvalidBinary),
    #[error(transparent)]
    TokenizeFailed(#[from] TokenizeFailed),

    #[error("Extra input string remains behind: {0}")]
    ExtraInputRemaining(String),

    #[error("Error while deserialize STEP struct: {0}")]
    DeserializeFailed(String),

    #[error("STEP header requires three records, found {found}")]
    MissingHeaderRecords { found: usize },

    #[error("Unsupported STEP serialization: {0}")]
    UnsupportedSerialization(&'static str),

    #[error("STEP integer {0} exceeds the supported i64 range")]
    IntegerOutOfRange(u64),

    #[error("error while serializing STEP struct: {0}")]
    SerializeFailed(String),

    #[error("cannot reserve STEP aggregate capacity")]
    SerializationCapacity(#[from] std::collections::TryReserveError),

    #[error("Lookup failed for #{0}")]
    UnknownEntity(u64),

    #[error("Cyclic entity reference to #{0}")]
    CyclicEntityReference(u64),

    #[error("Reference {0:?} is not an entity reference")]
    UnsupportedReference(crate::ast::Name),

    #[error(
        "Reference from #{source_id} at {slot:?} to #{target} has incompatible type {actual:?}; expected {expected:?}"
    )]
    ReferenceTargetMismatch {
        source_id: u64,
        slot: Option<crate::tables::AttributeSlot>,
        target: u64,
        expected: Vec<crate::tables::ReferenceType>,
        actual: crate::tables::ReferenceTarget,
    },

    #[error("Reference from #{source_id} at {slot:?} to missing #{target}")]
    DanglingReference {
        source_id: u64,
        slot: Option<crate::tables::AttributeSlot>,
        target: u64,
    },

    #[error("Numeric expression awaits referenced value {0:?}")]
    PendingNumericReference(crate::ast::Name),

    #[error(
        "Numeric specification from #{source_id} at {slot:?} failed: {source}"
    )]
    ReferencedNumericDomain {
        source_id: u64,
        slot: Option<crate::tables::AttributeSlot>,
        #[source]
        source: Box<Self>,
    },

    #[error(
        "Captured numeric input {attribute:?} ({read:?}) is unavailable: {reason}"
    )]
    CapturedNumericInput {
        attribute: crate::tables::NumericAttribute,
        read: crate::tables::NumericRead,
        reason: String,
    },

    #[error(
        "Referenced aggregate from #{source_id} at {slot:?} has duplicate element {index}"
    )]
    ReferencedAggregateDuplicate {
        source_id: u64,
        slot: Option<crate::tables::AttributeSlot>,
        index: usize,
    },

    #[error("Referenced defined value #{0} has no retained payload")]
    MissingDefinedValue(u64),

    #[error("Cyclic defined-value reference at #{0}")]
    CyclicDefinedValue(u64),

    #[error(
        "Referenced value #{target} violates a restriction from #{source_id} at {slot:?}: {source}"
    )]
    ReferencedValueDomain {
        source_id: u64,
        slot: Option<crate::tables::AttributeSlot>,
        target: u64,
        #[source]
        source: Box<Self>,
    },

    #[error("This table does not retain schema reference metadata")]
    ReferenceMetadataUnavailable,

    #[error("Entity ID #{0} is duplicated")]
    DuplicatedEntity(u64),

    #[error("Entity '{entity_name}' has no storage in table '{table}'")]
    UnknownEntityName {
        entity_name: String,
        table: &'static str,
    },

    #[error("Multiple storage maps declare entity keyword '{0}'")]
    DuplicateEntityName(&'static str),

    #[error(
        "Expected {expected} entity attributes for {entity}, found {actual}"
    )]
    EntityAttributeCount {
        entity: String,
        expected: usize,
        actual: usize,
    },

    #[error("Invalid attribute {index} in entity {entity}: {source}")]
    EntityAttribute {
        entity: &'static str,
        index: usize,
        #[source]
        source: Box<Self>,
    },

    #[error("A derived parameter (*) is only valid for a redeclared attribute")]
    UnexpectedDerivedParameter,

    #[error(
        "Derived marker mismatch for {entity} attribute {index}: expected derived = {expected}"
    )]
    DerivedMarkerMismatch {
        entity: &'static str,
        index: usize,
        expected: bool,
    },

    #[error("Unknown SELECT wire alternative {0}")]
    UnknownSelectAlternative(String),

    #[error("Unknown member {member} of enumeration {enumeration}")]
    UnknownEnumerationMember {
        enumeration: &'static str,
        member: String,
    },

    #[error("Expected {0} for the EXPRESS domain")]
    DomainShape(&'static str),

    #[error("Aggregate contains {actual} elements, required {min}..={max:?}")]
    AggregateCardinality {
        min: i128,
        max: Option<i128>,
        actual: usize,
    },

    #[error("Duplicate aggregate element at index {0}")]
    DuplicateAggregateElement(usize),

    #[error(
        "String contains {actual} characters, width {width}, fixed = {fixed}"
    )]
    StringWidth {
        width: usize,
        fixed: bool,
        actual: usize,
    },

    #[error("Binary contains {actual} bits, width {width}, fixed = {fixed}")]
    BinaryWidth {
        width: usize,
        fixed: bool,
        actual: usize,
    },

    #[error("Cannot evaluate EXPRESS numeric expression: {0}")]
    NumericEvaluation(&'static str),

    #[error("Cyclic derived attribute {0:?}")]
    CyclicDerivedAttribute(crate::tables::NumericAttribute),

    #[error("Ambiguous derived attribute {0:?}")]
    AmbiguousDerivedAttribute(crate::tables::NumericAttribute),

    #[error("Unsupported derived expression: {0}")]
    UnsupportedDerivation(&'static str),

    #[error("Cannot evaluate dynamic EXPRESS aggregate bound: {0}")]
    DynamicAggregateBound(&'static str),

    #[error("Cannot evaluate dynamic EXPRESS {kind}: {expression}")]
    DynamicTypeSpec {
        kind: &'static str,
        expression: &'static str,
    },

    #[error(
        "REAL requires {required} decimal digits of precision; f64 guarantees {supported}"
    )]
    UnsupportedRealPrecision { required: usize, supported: usize },

    #[error("Missing partial entity record {0}")]
    MissingEntityComponent(&'static str),

    #[error("Duplicate partial entity record {0}")]
    DuplicateEntityComponent(String),

    #[error("Expected a list of entity attributes for {0}")]
    ExpectedEntityAttributes(String),

    #[error("Entity #{id} has multiple matching concrete types: {types:?}")]
    AmbiguousEntityProjection { id: u64, types: Vec<&'static str> },

    #[error("Abstract entity {0} cannot be instantiated without a subtype")]
    AbstractEntity(&'static str),

    #[error("Subtype constraint for {entity} rejects {types:?}")]
    InvalidSubtypeCombination {
        entity: &'static str,
        types: Vec<&'static str>,
    },

    #[error(
        "Complex entity #{0} is missing a required ancestor or contains a non-entity component"
    )]
    InvalidComplexEntity(u64),

    #[error("Complex entity #{0} cannot be represented by this typed table")]
    UnsupportedComplexEntity(u64),
}

impl de::Error for Error {
    fn custom<T>(msg: T) -> Self
    where
        T: fmt::Display,
    {
        Self::DeserializeFailed(msg.to_string())
    }
}

impl ser::Error for Error {
    fn custom<T>(msg: T) -> Self
    where
        T: fmt::Display,
    {
        Self::SerializeFailed(msg.to_string())
    }
}

/// Error while tokenizing STEP input
pub struct TokenizeFailed {
    rendered_error: String,
}

impl fmt::Debug for TokenizeFailed {
    fn fmt(
        &self,
        f: &mut fmt::Formatter<'_>,
    ) -> std::result::Result<(), fmt::Error> {
        write!(
            f,
            "Error while tokenizing STEP input\n{}",
            self.rendered_error
        )?;
        Ok(())
    }
}

// Use same output as Debug
impl fmt::Display for TokenizeFailed {
    fn fmt(
        &self,
        f: &mut fmt::Formatter<'_>,
    ) -> std::result::Result<(), fmt::Error> {
        fmt::Debug::fmt(self, f)
    }
}

impl std::error::Error for TokenizeFailed {}

impl TokenizeFailed {
    #[must_use = "the constructed parse diagnostic must be reported or returned"]
    pub fn new(
        input: &str,
        err: nom_language::error::VerboseError<&str>,
    ) -> Self {
        Self {
            rendered_error: nom_language::error::convert_error(input, err),
        }
    }
}
