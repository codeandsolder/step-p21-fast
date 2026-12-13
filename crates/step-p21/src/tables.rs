//! Handling "exchange structure graph" as tables
//!
//! Since records in an exchange structure has references to other records,
//! then consists a graph.
//!
//! - An exchange structure corresponds to a graph, we call it "exchange
//!   structure graph" here.
//! - A node of graph corresponds to a record.
//! - An edge of graph corresponds to a reference in a record.
//!
//! Creating table from exchange structure AST
//! -------------------------------------------
//! Let us consider a simple EXPRESS schema:
//!
//! ```text
//! ENTITY a;
//!   x: INTEGER;
//!   y: INTEGER;
//! END_ENTITY;
//!
//! ENTITY b;
//!   z: INTEGER;
//!   w: a;
//! END_ENTITY;
//! ```
//!
//! Corresponding data section in STEP file will be something like following
//! (skip HEADER section):
//!
//! ```text
//! DATA;
//!   #1 = A(1, 2);
//!   #2 = A(3, 4);
//!   #3 = B(5, #1);
//!   #4 = B(6, #1);
//!   #5 = B(7, #2);
//!   #6 = B(8, A((9, 10)));
//! ENDSEC;
//! ```
//!
//! In this example, `#3` and `#4` has reference to `#1`.
//! There will exist non-exclusive reference between entity instances generally,
//! and thus the data must be regarded as a graph.
//!
//! `step_p21` will parse this data section into following tables:
//!
//! | Table (a) | x (i64) | y (i64) |
//! |:----------|:--------|:--------|
//! | `#1`      | 1       | 2       |
//! | `#2`      | 3       | 4       |
//!
//! | Table (b) | z (i64) | w (a) |
//! |:----------|:--------|:------|
//! | `#3`      | 5       | `#1`  |
//! | `#4`      | 6       | `#1`  |
//! | `#5`      | 7       | `#2`  |
//! | `#6`      | 8       | `A((9, 10))` |
//!
//! Each columns are defined by EXPRESS schema.
//! `x`, `y`, and `z` are specified as integer in EXPRESS, and will be treated
//! as `i64` in Rust code. The simple types in EXPRESS are mapped into Rust
//! primitive types. The ENTITY `a` will be treated as a Rust struct like
//!
//! ```
//! struct A {
//!     x: i64,
//!     y: i64,
//! }
//! ```
//!
//! The ENTITY `b` has to support both reference and inline struct like as `#4`
//! and `#6`. For this purpose, [`PlaceHolder`] exists:
//!
//! ```
//! # use step_p21::ast::Name;
//! enum PlaceHolder<T> {
//!     /// For reference, e.g. `#1`
//!     Ref(Name),
//!     /// For inline typed parameter, e.g. `A((9, 10))`
//!     Owned(T),
//! }
//! ```
//!
//! Then following two Rust structs will be defined:
//!
//! ```
//! # use step_p21::tables::PlaceHolder;
//! # struct A {}
//! # struct AHolder {}
//! struct B {
//!     z: i64,
//!     w: A,
//! }
//! struct BHolder {
//!     z: i64,
//!     w: PlaceHolder<AHolder>,
//! }
//! ```
//!
//! There also a function [`IntoOwned::into_owned`] to convert a holder struct
//! `BHolder` into owned struct `B`.
//! `AHolder` will also be introduced to keep consistency.
//! These are automated by [`step_p21_derive::Holder`] proc-macro.

use crate::{
    ast::{DataSection, Name, Parameter, Record, SubSuperRecord},
    error::{Error, Result},
};
use serde::{
    Deserialize,
    de::{self, IntoDeserializer, VariantAccess},
};
use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
    fmt,
    marker::PhantomData,
};

mod complex_instances;
mod domain;
pub use domain::{
    AggregateKind, BoundValue, Domain, NamedDomain, ScalarDomain,
};

mod entity_mapping;
mod references;
pub use references::{
    ReferenceCollector, ReferenceIndex, ReferenceTarget, ReferenceType,
};
mod expression_value;
pub use expression_value::{ExpressionValue, SequenceKind, SequenceValue};
mod numeric;
mod numeric_evaluation;
mod numeric_inputs;
pub use numeric::{
    NumericAccess, NumericAccessNode, NumericAlternative, NumericAttribute,
    NumericDerivation, NumericIndex, NumericInstruction, NumericOperator,
    NumericPathCandidate, NumericPathStep, NumericProgram, NumericRead,
    NumericUnary, NumericValue,
};
mod subtype_constraint;
mod uniqueness;
pub use complex_instances::{
    ComplexInstance, ComplexInstances, ComplexPlan, ComplexSlot,
};
pub use entity_mapping::{
    AttributeRestriction, AttributeSlot, EntityHolder, EntityLayout,
    EntityParts, InstanceLayout, InternalValidation,
};
pub use subtype_constraint::SubtypeConstraint;

/// Trait for resolving a reference through entity id
pub trait IntoOwned: Clone + 'static {
    type Owned;
    type Table;
    ///
    /// # Errors
    /// Returns an error when a referenced entity is missing or cannot be
    /// converted to its owned representation.
    fn into_owned(self, table: &Self::Table) -> Result<Self::Owned> {
        self.into_owned_with(table, &mut ResolutionContext::default())
    }

    /// Resolve within the current traversal rather than starting a new one.
    ///
    /// # Errors
    /// Returns an error for a missing, cyclic or otherwise invalid reference.
    fn into_owned_with(
        self,
        table: &Self::Table,
        context: &mut ResolutionContext,
    ) -> Result<Self::Owned>;
}

impl<T: IntoOwned> IntoOwned for Vec<T> {
    type Owned = Vec<T::Owned>;
    type Table = T::Table;

    fn into_owned_with(
        self,
        table: &Self::Table,
        context: &mut ResolutionContext,
    ) -> Result<Self::Owned> {
        self.into_iter()
            .map(|x| x.into_owned_with(table, context))
            .collect()
    }
}

/// Active entity IDs on a single owned-value resolution path.
///
/// IDs are removed when unwinding the path, so sharing a referenced entity
/// between siblings is legal while an actual back edge is an error.
#[derive(Debug, Default)]
pub struct ResolutionContext {
    active: HashSet<u64>,
}

impl ResolutionContext {
    fn resolve<T>(
        &mut self,
        id: u64,
        resolve: impl FnOnce(&mut Self) -> Result<T>,
    ) -> Result<T> {
        if !self.active.insert(id) {
            return Err(Error::CyclicEntityReference(id));
        }
        let result = resolve(self);
        self.active.remove(&id);
        result
    }
}

/// Trait for a field of tables
pub trait Holder: IntoOwned {
    fn name() -> &'static str;
    fn attr_len() -> usize;

    /// Schema layout for an EXPRESS entity, rather than a defined type.
    #[must_use = "the returned layout describes the holder's wire mapping"]
    fn layout() -> Option<&'static EntityLayout> {
        None
    }

    /// Defined-type wire domain, if this holder represents a defined value.
    #[must_use = "the domain controls structural validation"]
    fn domain() -> Option<Domain> {
        None
    }

    /// Decode a STEP simple record with the holder's wire mapping.
    ///
    /// # Errors
    /// Returns an error when the record cannot be decoded into this holder.
    fn decode_record(record: &Record) -> Result<Self>
    where
        Self: de::DeserializeOwned,
    {
        Self::decode_record_collect(record, None)
    }

    /// Decode a record and optionally collect its typed graph edges.
    ///
    /// # Errors
    /// Returns an error for an invalid record.
    #[doc(hidden)]
    fn decode_record_collect(
        record: &Record,
        collector: Option<&ReferenceCollector>,
    ) -> Result<Self>
    where
        Self: de::DeserializeOwned,
    {
        if let Some(domain) = Self::domain() {
            let Parameter::List(values) = &record.parameter else {
                return Err(Error::DomainShape("defined type record"));
            };
            let [value] = values.as_slice() else {
                return Err(Error::EntityAttributeCount {
                    entity: record.name.clone(),
                    expected: 1,
                    actual: values.len(),
                });
            };
            if let Some(collector) = collector {
                domain.validate_in(value, Some(collector))?;
                collector.retain_value(domain, value);
            } else {
                domain.validate(value)?;
            }
        }
        Deserialize::deserialize(record)
    }

    /// Decode an externally mapped instance into this holder.
    ///
    /// # Errors
    /// Returns an error for an incompatible or malformed complex instance.
    fn decode_complex(id: u64, _record: &SubSuperRecord) -> Result<Self>
    where
        Self: de::DeserializeOwned,
    {
        Err(Error::UnsupportedComplexEntity(id))
    }
    /// Decode one leaf projection of an already schema-validated complex
    /// instance.
    ///
    /// # Errors
    /// Returns an error if the requested projection cannot be hydrated.
    fn decode_projection(
        id: u64,
        record: &SubSuperRecord,
        mapping: &InstanceLayout,
    ) -> Result<Self>
    where
        Self: de::DeserializeOwned,
    {
        Self::decode_projection_collect(id, record, mapping, None)
    }

    /// Decode a projection and optionally collect its typed graph edges.
    ///
    /// # Errors
    /// Returns an error for an invalid projection.
    #[doc(hidden)]
    fn decode_projection_collect(
        id: u64,
        _record: &SubSuperRecord,
        _mapping: &InstanceLayout,
        _collector: Option<&ReferenceCollector>,
    ) -> Result<Self>
    where
        Self: de::DeserializeOwned,
    {
        Err(Error::UnsupportedComplexEntity(id))
    }
}

pub trait WithVisitor {
    type Visitor: for<'de> de::Visitor<'de, Value = Self>;
    fn visitor_new() -> Self::Visitor;
}

/// A nonrecursive view of one concrete type of a logical entity instance.
#[derive(Debug)]
pub struct HolderMatch<'table, T: Holder> {
    pub type_name: &'static str,
    pub holder: Cow<'table, T>,
}

/// Typed access to a graph. Holder access never follows entity references.
pub trait EntityTable<T: Holder<Table = Self>> {
    /// Find a single typed projection, borrowing concrete stored holders.
    ///
    /// # Errors
    /// Returns an error if a projection cannot be hydrated, or multiple
    /// independent concrete types match a polymorphic query.
    fn get_holder(&self, entity_id: u64) -> Result<Option<Cow<'_, T>>>;

    /// All distinct concrete leaf projections matching the requested type.
    ///
    /// # Errors
    /// Returns an error if a matching projection cannot be hydrated.
    fn matching_holders(
        &self,
        entity_id: u64,
    ) -> Result<Vec<HolderMatch<'_, T>>> {
        Ok(self
            .get_holder(entity_id)?
            .into_iter()
            .map(|holder| HolderMatch {
                type_name: T::name(),
                holder,
            })
            .collect())
    }

    /// Materialize a single owned value, following references.
    ///
    /// # Errors
    /// Returns an error for missing, ambiguous or cyclic references.
    fn get_owned(&self, entity_id: u64) -> Result<T::Owned> {
        self.resolve_entity(entity_id, &mut ResolutionContext::default())?
            .ok_or(Error::UnknownEntity(entity_id))
    }

    /// Resolve within a single traversal.
    ///
    /// # Errors
    /// Returns an error if an existing entity cannot be resolved.
    fn resolve_entity(
        &self,
        entity_id: u64,
        context: &mut ResolutionContext,
    ) -> Result<Option<T::Owned>> {
        let Some(holder) = self.get_holder(entity_id)? else {
            return Ok(None);
        };
        context
            .resolve(entity_id, |context| {
                holder.into_owned().into_owned_with(self, context)
            })
            .map(Some)
    }

    /// Iterate over distinct instance IDs represented by this type.
    fn entity_ids(&self) -> Box<dyn Iterator<Item = u64> + '_>;

    /// Get each owned entity exactly once, with lookup's projection semantics.
    fn owned_iter<'table>(
        &'table self,
    ) -> Box<dyn Iterator<Item = Result<T::Owned>> + 'table> {
        Box::new(self.entity_ids().map(|id| self.get_owned(id)))
    }
}

/// Pick a unique concrete projection; never silently discard another leaf.
///
/// # Errors
/// Returns an error when the requested entity has multiple matching leaves.
pub fn unique_projection<T: Holder>(
    id: u64,
    mut matches: Vec<HolderMatch<'_, T>>,
) -> Result<Option<Cow<'_, T>>> {
    if matches.len() > 1 {
        return Err(Error::AmbiguousEntityProjection {
            id,
            types: matches
                .into_iter()
                .map(|matched| matched.type_name)
                .collect(),
        });
    }
    Ok(matches.pop().map(|matched| matched.holder))
}

/// Keyword-to-storage dispatch shared by named and positional tables.
/// The map's actual value type determines its STEP identity.
pub struct TableDispatch {
    slots: HashMap<&'static str, (usize, Option<&'static EntityLayout>)>,
    targets: HashMap<&'static str, ReferenceTarget>,
}

impl TableDispatch {
    #[must_use = "the dispatch index is used for data section hydration"]
    pub fn new(capacity: usize) -> Self {
        Self {
            slots: HashMap::with_capacity(capacity),
            targets: HashMap::new(),
        }
    }

    /// Register the actual holder type, independently of the Rust field name.
    ///
    /// # Errors
    /// Returns an error if another storage map claims the same keyword.
    pub fn register<T: Holder>(
        &mut self,
        _map: &HashMap<u64, T, impl std::hash::BuildHasher>,
        index: usize,
    ) -> Result<()> {
        match self.slots.entry(T::name()) {
            std::collections::hash_map::Entry::Vacant(slot) => {
                slot.insert((index, T::layout()));
                Ok(())
            }
            std::collections::hash_map::Entry::Occupied(_) => {
                Err(Error::DuplicateEntityName(T::name()))
            }
        }
    }

    /// Look up the selected storage slot.
    #[must_use = "the returned slot selects a holder map"]
    pub fn slot(&self, keyword: &str) -> Option<usize> {
        self.slots.get(keyword).map(|(index, _)| *index)
    }

    /// Identify the target type of a simple record. Reuse ancestry storage
    /// across all records of one declaration in a section.
    ///
    /// # Errors
    /// Returns an error if the record keyword is unregistered.
    pub fn reference_target(
        &mut self,
        keyword: &str,
    ) -> Result<ReferenceTarget> {
        if let Some(target) = self.targets.get(keyword) {
            return Ok(target.clone());
        }
        let (&name, &(_, layout)) = self
            .slots
            .get_key_value(keyword)
            .ok_or_else(|| Error::UnknownEntityName {
                entity_name: keyword.to_owned(),
                table: "reference graph",
            })?;
        let target = layout.map_or(
            ReferenceTarget::Defined(name),
            ReferenceTarget::from_layout,
        );
        self.targets.insert(name, target.clone());
        Ok(target)
    }

    /// Validate the complete component set and select its maximal concrete
    /// types.
    ///
    /// # Errors
    /// Returns an error for unknown, duplicate, missing, or incompatible
    /// components.
    pub fn complex_plan(
        &self,
        id: u64,
        record: &SubSuperRecord,
        table: &'static str,
    ) -> Result<ComplexPlan> {
        let mut layouts = HashMap::with_capacity(record.0.len());
        let mut indices = HashMap::with_capacity(record.0.len());
        for component in &record.0 {
            let Some(&(index, layout)) =
                self.slots.get(component.name.as_str())
            else {
                return Err(Error::UnknownEntityName {
                    entity_name: component.name.clone(),
                    table,
                });
            };
            let Some(layout) = layout else {
                return Err(Error::UnsupportedComplexEntity(id));
            };
            if layouts.insert(layout.name, layout).is_some() {
                return Err(Error::DuplicateEntityComponent(
                    component.name.clone(),
                ));
            }
            indices.insert(layout.name, index);
        }
        let mut parents = HashSet::new();
        for layout in layouts.values() {
            for parent in layout.parents {
                if !layouts.contains_key(parent.name) {
                    return Err(Error::MissingEntityComponent(parent.name));
                }
                parents.insert(parent.name);
            }
        }
        EntityLayout::validate(&layouts)?;
        let mut leaves: Vec<_> = layouts
            .keys()
            .filter(|name| !parents.contains(*name))
            .map(|&name| ComplexSlot {
                index: indices[name],
                name,
            })
            .collect();
        leaves.sort_unstable_by_key(|slot| slot.name);
        if leaves.is_empty() || !EntityLayout::connected(&layouts) {
            return Err(Error::InvalidComplexEntity(id));
        }
        Ok(ComplexPlan {
            leaves,
            mapping: InstanceLayout::from_components(&layouts),
            target: ReferenceTarget::from_components(layouts.keys().copied()),
        })
    }
}

/// Create Table from [`DataSection`]
pub trait TableInit: Default {
    /// Canonical storage for externally mapped multi-leaf instances.
    #[must_use = "the returned store provides complex instance identity"]
    fn complex_instances(&self) -> Option<&ComplexInstances> {
        None
    }

    /// Metadata for nonrecursive graph validation, if the table opts in.
    #[must_use = "the index contains unresolved reference obligations"]
    fn reference_index(&self) -> Option<&ReferenceIndex> {
        None
    }

    /// Require every reference to have a known, compatible local target.
    ///
    /// # Errors
    /// Reports dangling references, unresolved external references or a table
    /// that does not provide schema reference metadata.
    fn validate_references(&self) -> Result<()> {
        self.reference_index()
            .ok_or(Error::ReferenceMetadataUnavailable)?
            .validate_complete()
    }

    /// Append a DATA section atomically, leaving the table unchanged on error.
    ///
    /// # Errors
    /// Returns an error if an entity cannot be decoded or inserted into the
    /// table.
    fn append_data_section(&mut self, section: &DataSection) -> Result<()>;

    ///
    /// # Errors
    /// Returns an error if an entity cannot be decoded or inserted into the
    /// table.
    fn from_data_section(section: &DataSection) -> Result<Self> {
        let mut table = Self::default();
        table.append_data_section(section)?;
        Ok(table)
    }

    ///
    /// # Errors
    /// Returns an error if an entity cannot be decoded or inserted into the
    /// table.
    fn from_data_sections(sections: &[DataSection]) -> Result<Self> {
        let mut table = Self::default();
        for section in sections {
            table.append_data_section(section)?;
        }
        if table.reference_index().is_some() {
            table.validate_references()?;
        }
        Ok(table)
    }
}

/// Access a concrete holder without recursively expanding the reference graph.
///
/// # Errors
/// Returns an error when a matching complex projection cannot be decoded.
pub fn find_holder<'table, T: Holder + de::DeserializeOwned>(
    map: &'table HashMap<u64, T, impl std::hash::BuildHasher>,
    complex: Option<&'table ComplexInstances>,
    id: u64,
) -> Result<Option<Cow<'table, T>>> {
    if let Some(holder) = map.get(&id) {
        return Ok(Some(Cow::Borrowed(holder)));
    }
    complex
        .and_then(|store| store.get(id))
        .filter(|instance| instance.has_leaf(T::name()))
        .map(|instance| {
            // The canonical record was hydrated and its graph obligations
            // registered before commit. A projection must not require every
            // graph target to be present again just to expose its holder.
            let collector = ReferenceCollector::new(id);
            T::decode_projection_collect(
                id,
                instance.record(),
                instance.mapping(),
                Some(&collector),
            )
            .map(Cow::Owned)
        })
        .transpose()
}

/// Enumerate concrete map entries and matching complex instance IDs.
pub fn concrete_ids<'table, T: Holder>(
    map: &'table HashMap<u64, T, impl std::hash::BuildHasher>,
    complex: Option<&'table ComplexInstances>,
) -> impl Iterator<Item = u64> + 'table {
    map.keys().copied().chain(
        complex
            .into_iter()
            .flat_map(|store| store.leaf_ids(T::name())),
    )
}

/// Validate a typed projection and collect its graph edges.
///
/// # Errors
/// Returns an error if hydration fails.
#[doc(hidden)]
pub fn validate_projection_collect<T: Holder + de::DeserializeOwned>(
    _map: &HashMap<u64, T, impl std::hash::BuildHasher>,
    id: u64,
    record: &SubSuperRecord,
    mapping: &InstanceLayout,
    collector: Option<&ReferenceCollector>,
) -> Result<()> {
    T::decode_projection_collect(id, record, mapping, collector).map(drop)
}

/// Helper function to implement `TableInit` trait
///
/// # Errors
/// Returns an error if a record cannot be decoded or its entity identifier is
/// duplicated.
pub fn insert_record<'de, T: de::Deserialize<'de>>(
    table: &mut HashMap<u64, T, impl std::hash::BuildHasher>,
    id: u64,
    record: &'de Record,
) -> crate::error::Result<()> {
    match table.entry(id) {
        std::collections::hash_map::Entry::Vacant(slot) => {
            slot.insert(de::Deserialize::deserialize(record)?);
            Ok(())
        }
        std::collections::hash_map::Entry::Occupied(_) => {
            Err(Error::DuplicatedEntity(id))
        }
    }
}

/// Owned value or reference through entity/value id
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlaceHolder<T> {
    Ref(Name),
    Owned(T),
}

impl<T: Holder> IntoOwned for PlaceHolder<T>
where
    T::Table: EntityTable<T>,
{
    type Owned = T::Owned;
    type Table = T::Table;

    /// Get owned value, or look up entity table and clone it for a reference.
    ///
    /// Errors
    /// -------
    /// - if table lookup failed, i.e. unknown entity id not registered in the
    ///   table
    fn into_owned_with(
        self,
        table: &Self::Table,
        context: &mut ResolutionContext,
    ) -> Result<T::Owned> {
        match self {
            Self::Ref(id) => match id {
                Name::Entity(id) => table
                    .resolve_entity(id, context)?
                    .ok_or(Error::UnknownEntity(id)),
                reference => Err(Error::UnsupportedReference(reference)),
            },
            Self::Owned(a) => a.into_owned_with(table, context),
        }
    }
}

impl<T: Holder> PlaceHolder<T>
where
    T::Table: EntityTable<T>,
{
    /// Resolve this edge without expanding the referenced entity's own edges.
    ///
    /// # Errors
    /// Returns an error for a missing or unsupported reference or malformed
    /// projection.
    pub fn resolve_holders<'table>(
        &'table self,
        table: &'table T::Table,
    ) -> Result<Vec<HolderMatch<'table, T>>> {
        match self {
            Self::Owned(holder) => Ok(vec![HolderMatch {
                type_name: T::name(),
                holder: Cow::Borrowed(holder),
            }]),
            Self::Ref(Name::Entity(id)) => {
                let matches = table.matching_holders(*id)?;
                if matches.is_empty() {
                    Err(Error::UnknownEntity(*id))
                } else {
                    Ok(matches)
                }
            }
            Self::Ref(reference) => {
                Err(Error::UnsupportedReference(reference.clone()))
            }
        }
    }
}

impl<T: Holder> From<T> for PlaceHolder<T> {
    fn from(owned: T) -> Self {
        Self::Owned(owned)
    }
}

impl<T> From<Name> for PlaceHolder<T> {
    fn from(rvalue: Name) -> Self {
        Self::Ref(rvalue)
    }
}

impl<'de, T: Holder + WithVisitor + Deserialize<'de>> Deserialize<'de>
    for PlaceHolder<T>
{
    fn deserialize<D>(deserializer: D) -> ::std::result::Result<Self, D::Error>
    where
        D: de::Deserializer<'de>,
    {
        if T::domain().is_some() {
            return deserializer.deserialize_newtype_struct(
                DEFINED_PLACEHOLDER_MARKER,
                PlaceHolderVisitor::<T>::default(),
            );
        }
        deserializer.deserialize_tuple_struct(
            T::name(),
            T::attr_len(),
            PlaceHolderVisitor::<T>::default(),
        )
    }
}

pub(crate) const DEFINED_PLACEHOLDER_MARKER: &str =
    "step_p21::DefinedPlaceHolder";

struct PlaceHolderVisitor<T> {
    phantom: PhantomData<T>,
}

impl<T> Default for PlaceHolderVisitor<T> {
    fn default() -> Self {
        Self {
            phantom: PhantomData,
        }
    }
}

impl<'de, T: Deserialize<'de> + Holder + WithVisitor> de::Visitor<'de>
    for PlaceHolderVisitor<T>
{
    type Value = PlaceHolder<T>;

    fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        write!(formatter, "PlaceHolder<{}>", std::any::type_name::<T>())
    }

    fn visit_newtype_struct<D>(
        self,
        deserializer: D,
    ) -> ::std::result::Result<Self::Value, D::Error>
    where
        D: de::Deserializer<'de>,
    {
        T::deserialize(deserializer).map(PlaceHolder::Owned)
    }

    fn visit_i64<E>(self, v: i64) -> ::std::result::Result<Self::Value, E>
    where
        E: de::Error,
    {
        Ok(PlaceHolder::Owned(T::deserialize(v.into_deserializer())?))
    }

    fn visit_f64<E>(self, v: f64) -> ::std::result::Result<Self::Value, E>
    where
        E: de::Error,
    {
        Ok(PlaceHolder::Owned(T::deserialize(v.into_deserializer())?))
    }

    fn visit_str<E>(self, v: &str) -> ::std::result::Result<Self::Value, E>
    where
        E: de::Error,
    {
        Ok(PlaceHolder::Owned(T::deserialize(v.into_deserializer())?))
    }

    fn visit_seq<A>(
        self,
        seq: A,
    ) -> ::std::result::Result<Self::Value, A::Error>
    where
        A: de::SeqAccess<'de>,
    {
        let visitor = T::visitor_new();
        Ok(PlaceHolder::Owned(visitor.visit_seq(seq)?))
    }

    // For Ref(Name)
    fn visit_enum<A>(
        self,
        data: A,
    ) -> ::std::result::Result<Self::Value, A::Error>
    where
        A: de::EnumAccess<'de>,
    {
        let (key, variant): (String, _) = data.variant()?;
        match key.as_str() {
            "Entity" => {
                let value: u64 = variant.newtype_variant()?;
                Ok(PlaceHolder::Ref(Name::Entity(value)))
            }
            "Value" => {
                let value: u64 = variant.newtype_variant()?;
                Ok(PlaceHolder::Ref(Name::Value(value)))
            }
            "ConstantEntity" => {
                let name: Box<str> = variant.newtype_variant()?;
                Ok(PlaceHolder::Ref(Name::ConstantEntity(name)))
            }
            "ConstantValue" => {
                let name: Box<str> = variant.newtype_variant()?;
                Ok(PlaceHolder::Ref(Name::ConstantValue(name)))
            }
            _ => Err(de::Error::unknown_variant(
                &key,
                &["Entity", "Value", "ConstantEntity", "ConstantValue"],
            )),
        }
    }

    // Entry point for Record or Parameter::Typed
    fn visit_map<A>(
        self,
        map: A,
    ) -> ::std::result::Result<Self::Value, A::Error>
    where
        A: de::MapAccess<'de>,
    {
        let visitor = T::visitor_new();
        Ok(PlaceHolder::Owned(visitor.visit_map(map)?))
    }
}
