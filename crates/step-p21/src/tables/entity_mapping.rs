//! Schema-aware internal and external Part 21 entity mapping.
use super::numeric::{
    self, NumericAttribute, NumericContext, NumericDerivation, NumericProgram,
    NumericRead, NumericValue,
};
use crate::{
    ast::{Parameter, Record, SubSuperRecord},
    error::{Error, Result},
    tables::{Domain, Holder, ReferenceCollector, SubtypeConstraint},
};
use serde::Deserialize;
use std::{
    cell::{OnceCell, RefCell},
    collections::{BTreeSet, HashMap, HashSet},
    sync::OnceLock,
};

/// One EXPRESS declaration's explicit attributes and direct supertypes,
/// in SUBTYPE OF order.
#[derive(Debug)]
pub struct EntityLayout {
    pub name: &'static str,
    pub attribute_count: usize,
    pub parents: &'static [&'static Self],
    pub abstract_entity: bool,
    pub constraint: Option<SubtypeConstraint>,
    pub derived_slots: &'static [AttributeSlot],
    pub numeric_derivations: &'static [NumericDerivation],
    pub numeric_observations: &'static [(NumericAttribute, NumericRead)],
    pub attribute_restrictions: &'static [AttributeRestriction],
    pub total_over: &'static [&'static [&'static str]],
}

/// Original position of a redeclared explicit attribute.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AttributeSlot {
    pub entity: &'static str,
    pub index: usize,
}

/// A redeclaration restricts the value without changing its original encoding.
#[derive(Debug, Clone, Copy)]
pub struct AttributeRestriction {
    pub slot: AttributeSlot,
    pub original: Domain,
    pub narrowed: Domain,
    pub optional: bool,
}

#[derive(Debug, Clone)]
pub(super) enum LayoutViolation {
    Abstract(&'static str),
    Combination {
        entity: &'static str,
        types: Vec<&'static str>,
    },
}

impl From<LayoutViolation> for Error {
    fn from(violation: LayoutViolation) -> Self {
        match violation {
            LayoutViolation::Abstract(entity) => Self::AbstractEntity(entity),
            LayoutViolation::Combination { entity, types } => {
                Self::InvalidSubtypeCombination { entity, types }
            }
        }
    }
}

/// Cache schema-only internal mapping validity once per generated entity type.
/// Every instance of that concrete type has the same inheritance closure.
#[derive(Debug)]
pub struct InternalValidation(
    OnceLock<std::result::Result<(), LayoutViolation>>,
);

impl InternalValidation {
    #[must_use = "the returned cache is used to validate internal mapping"]
    pub const fn new() -> Self {
        Self(OnceLock::new())
    }

    /// Check the concrete layout without recomputing its graph on every record.
    ///
    /// # Errors
    /// Returns an error when the entity's inheritance closure is not
    /// instantiable.
    pub fn check(&self, layout: &'static EntityLayout) -> Result<()> {
        self.0
            .get_or_init(|| EntityLayout::validate(&layout.ancestry()))
            .clone()
            .map_err(Error::from)
    }
}

impl Default for InternalValidation {
    fn default() -> Self {
        Self::new()
    }
}

impl EntityLayout {
    /// Multiple inheritance can encounter a declaration more than once.
    #[must_use = "the decoder needs to know whether component slices may be reused"]
    pub const fn needs_replay(&self) -> bool {
        if self.parents.len() > 1 {
            true
        } else if let Some(parent) = self.parents.first() {
            parent.needs_replay()
        } else {
            false
        }
    }

    /// The full ancestry closure, including this entity.
    pub(super) fn ancestry(
        &'static self,
    ) -> HashMap<&'static str, &'static Self> {
        let mut layouts = HashMap::new();
        let mut pending = vec![self];
        while let Some(layout) = pending.pop() {
            if layouts.insert(layout.name, layout).is_none() {
                pending.extend(layout.parents.iter().copied());
            }
        }
        layouts
    }

    pub(super) fn connected(
        layouts: &HashMap<&'static str, &'static Self>,
    ) -> bool {
        let mut neighbours = HashMap::<_, Vec<_>>::new();
        for layout in layouts.values() {
            for parent in layout.parents {
                neighbours.entry(layout.name).or_default().push(parent.name);
                neighbours.entry(parent.name).or_default().push(layout.name);
            }
        }
        let mut pending = layouts
            .keys()
            .next()
            .copied()
            .into_iter()
            .collect::<Vec<_>>();
        let mut seen = std::collections::HashSet::new();
        while let Some(name) = pending.pop() {
            if seen.insert(name) {
                pending.extend(
                    neighbours.get(name).into_iter().flatten().copied(),
                );
            }
        }
        seen.len() == layouts.len()
    }

    pub(super) fn validate(
        layouts: &HashMap<&'static str, &'static Self>,
    ) -> std::result::Result<(), LayoutViolation> {
        let mut children = HashMap::<_, BTreeSet<_>>::new();
        for layout in layouts.values() {
            for parent in layout.parents {
                children.entry(parent.name).or_default().insert(layout.name);
            }
        }
        for layout in layouts.values() {
            let empty = BTreeSet::new();
            let selected = children.get(layout.name).unwrap_or(&empty);
            if selected.is_empty() && layout.abstract_entity {
                return Err(LayoutViolation::Abstract(layout.name));
            }
            if (!selected.is_empty()
                && layout.constraint.is_some_and(|rule| !rule.admits(selected)))
                || layout.total_over.iter().any(|group| {
                    !group.iter().any(|name| selected.contains(name))
                })
            {
                return Err(LayoutViolation::Combination {
                    entity: layout.name,
                    types: selected.iter().copied().collect(),
                });
            }
        }
        Ok(())
    }
}

/// Effective schema metadata for a complete instance.
///
/// Independent projections share this mapping, including all external facets.
#[derive(Debug, Clone)]
pub struct InstanceLayout {
    derived: Vec<AttributeSlot>,
    derivations: Vec<ResolvedDerivation>,
    restrictions: Vec<AttributeRestriction>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ResolvedDerivation {
    attribute: NumericAttribute,
    programs: Vec<NumericProgram>,
}

impl InstanceLayout {
    #[must_use = "the mapping determines omitted slots and effective derivations"]
    pub fn for_entity(layout: &'static EntityLayout) -> Self {
        Self::from_components(&layout.ancestry())
    }

    pub(super) fn from_components(
        layouts: &HashMap<&'static str, &'static EntityLayout>,
    ) -> Self {
        let mut derived: Vec<_> = layouts
            .values()
            .flat_map(|layout| layout.derived_slots.iter().copied())
            .collect();
        derived.sort_unstable();
        derived.dedup();

        let mut candidates = HashMap::<_, Vec<_>>::new();
        for layout in layouts.values() {
            for derivation in layout.numeric_derivations {
                candidates
                    .entry(derivation.attribute)
                    .or_default()
                    .push((*layout, derivation.program));
            }
        }
        // Select the most specific declaring component(s). A diamond path to
        // the same declaration is already deduplicated by the component map.
        let mut ancestry = HashMap::new();
        let mut derivations = Vec::with_capacity(candidates.len());
        for (attribute, definitions) in candidates {
            let mut maximal = definitions
                .iter()
                .filter(|(candidate, _)| {
                    !definitions.iter().any(|(other, _)| {
                        other.name != candidate.name
                            && ancestry
                                .entry(other.name)
                                .or_insert_with(|| other.ancestry())
                                .contains_key(candidate.name)
                    })
                })
                .collect::<Vec<_>>();
            // Deterministic metadata and error reporting, even when the
            // source record changes its partial entity order.
            maximal.sort_unstable_by_key(|(layout, _)| layout.name);
            let programs =
                maximal.into_iter().map(|(_, program)| *program).collect();
            derivations.push(ResolvedDerivation {
                attribute,
                programs,
            });
        }
        derivations.sort_unstable_by_key(|derivation| derivation.attribute);
        let mut restricting = layouts
            .values()
            .filter(|layout| !layout.attribute_restrictions.is_empty())
            .copied()
            .collect::<Vec<_>>();
        restricting.sort_unstable_by_key(|layout| layout.name);
        let mut restrictions: Vec<_> = restricting
            .iter()
            .flat_map(|layout| layout.attribute_restrictions.iter().copied())
            .collect();
        restrictions.sort_by_key(|restriction| restriction.slot);
        Self {
            derived,
            derivations,
            restrictions,
        }
    }

    #[must_use = "the returned slots determine the legal omitted parameters"]
    pub fn derived_slots(&self) -> &[AttributeSlot] {
        &self.derived
    }

    fn restrictions(&self, slot: AttributeSlot) -> &[AttributeRestriction] {
        let start = self
            .restrictions
            .partition_point(|restriction| restriction.slot < slot);
        let rest = &self.restrictions[start..];
        &rest[..rest.partition_point(|restriction| restriction.slot == slot)]
    }

    fn programs(
        &self,
        attribute: NumericAttribute,
    ) -> Option<&[NumericProgram]> {
        self.derivations
            .binary_search_by_key(&attribute, |derivation| derivation.attribute)
            .ok()
            .map(|index| self.derivations[index].programs.as_slice())
    }
}

#[derive(Default)]
struct DerivedState {
    active: HashSet<NumericAttribute>,
    values: HashMap<NumericAttribute, NumericValue>,
}

enum Source<'a> {
    Internal(&'a [Parameter]),
    External(&'a SubSuperRecord),
}

/// A single instance's borrowed component attributes.
///
/// Internal mapping consumes supertype slices on first encounter; a shared
/// ancestor reuses the same slice. External mapping finds each declaration by
/// its keyword.
pub struct EntityParts<'a> {
    source: Source<'a>,
    original: Option<(&'a [Parameter], &'static EntityLayout)>,
    slots: OnceCell<HashMap<&'static str, &'a [Parameter]>>,
    seen: Vec<(&'static str, &'a [Parameter])>,
    replay: bool,
    consumed: usize,
    total: usize,
    mapping: &'a InstanceLayout,
    collector: Option<&'a ReferenceCollector>,
    evaluation: RefCell<DerivedState>,
}

impl<'a> EntityParts<'a> {
    fn internal(
        record: &'a Record,
        layout: &'static EntityLayout,
        mapping: &'a InstanceLayout,
        collector: Option<&'a ReferenceCollector>,
    ) -> Result<Self> {
        let Parameter::List(values) = &record.parameter else {
            return Err(Error::ExpectedEntityAttributes(record.name.clone()));
        };
        Ok(Self {
            source: Source::Internal(values),
            original: Some((values, layout)),
            slots: OnceCell::new(),
            seen: Vec::new(),
            replay: layout.needs_replay(),
            consumed: 0,
            total: values.len(),
            mapping,
            collector,
            evaluation: RefCell::new(DerivedState::default()),
        })
    }

    fn external(
        record: &'a SubSuperRecord,
        mapping: &'a InstanceLayout,
        collector: Option<&'a ReferenceCollector>,
    ) -> Self {
        Self {
            source: Source::External(record),
            original: None,
            slots: OnceCell::new(),
            seen: Vec::new(),
            replay: true,
            consumed: 0,
            total: record.0.len(),
            mapping,
            collector,
            evaluation: RefCell::new(DerivedState::default()),
        }
    }

    /// Get the explicitly declared attributes of one partial entity.
    ///
    /// # Errors
    /// Returns an error for missing, repeated or incorrectly sized records.
    pub fn take(
        &mut self,
        layout: &'static EntityLayout,
    ) -> Result<&'a [Parameter]> {
        if let Some((_, values)) =
            self.seen.iter().find(|(name, _)| *name == layout.name)
        {
            return Ok(values);
        }
        let values = match &mut self.source {
            Source::Internal(remaining) => {
                let Some((values, rest)) =
                    remaining.split_at_checked(layout.attribute_count)
                else {
                    return Err(Error::EntityAttributeCount {
                        entity: layout.name.to_owned(),
                        expected: layout.attribute_count,
                        actual: remaining.len(),
                    });
                };
                *remaining = rest;
                values
            }
            Source::External(record) => {
                let mut matching =
                    record.0.iter().filter(|part| part.name == layout.name);
                let part = matching
                    .next()
                    .ok_or(Error::MissingEntityComponent(layout.name))?;
                if matching.next().is_some() {
                    return Err(Error::DuplicateEntityComponent(
                        part.name.clone(),
                    ));
                }
                let Parameter::List(values) = &part.parameter else {
                    return Err(Error::ExpectedEntityAttributes(
                        part.name.clone(),
                    ));
                };
                if values.len() != layout.attribute_count {
                    return Err(Error::EntityAttributeCount {
                        entity: layout.name.to_owned(),
                        expected: layout.attribute_count,
                        actual: values.len(),
                    });
                }
                values
            }
        };
        for (index, value) in values.iter().enumerate() {
            let expected = self
                .mapping
                .derived
                .binary_search(&AttributeSlot {
                    entity: layout.name,
                    index,
                })
                .is_ok();
            if expected != matches!(value, Parameter::Omitted) {
                return Err(Error::DerivedMarkerMismatch {
                    entity: layout.name,
                    index,
                    expected,
                });
            }
        }
        if self.replay {
            self.seen.push((layout.name, values));
        }
        self.consumed += match &self.source {
            Source::Internal(_) => values.len(),
            Source::External(_) => 1,
        };
        if let Some(collector) = self.collector
            && !layout.numeric_observations.is_empty()
        {
            collector.retain_observations(layout.numeric_observations, self);
        }
        Ok(values)
    }

    fn finish(self, name: &'static str) -> Result<()> {
        if self.consumed == self.total {
            return Ok(());
        }
        match self.source {
            Source::Internal(_) => Err(Error::EntityAttributeCount {
                entity: name.to_owned(),
                expected: self.consumed,
                actual: self.total,
            }),
            Source::External(_) => Err(Error::DeserializeFailed(format!(
                "Unexpected partial entity records for {name}"
            ))),
        }
    }

    /// Deserialize an attribute without cloning the underlying STEP AST.
    ///
    /// # Errors
    /// Returns an error with the declaring entity and attribute index if
    /// the parameter cannot be decoded.
    pub fn attribute<T: Deserialize<'a>>(
        &self,
        layout: &'static EntityLayout,
        values: &'a [Parameter],
        index: usize,
        domain: Domain,
    ) -> Result<T> {
        let value =
            values
                .get(index)
                .ok_or_else(|| Error::EntityAttributeCount {
                    entity: layout.name.to_owned(),
                    expected: layout.attribute_count,
                    actual: values.len(),
                })?;
        let slot = AttributeSlot {
            entity: layout.name,
            index,
        };
        let context = AttributeContext { parts: self, slot };
        let decode = || {
            if !matches!(value, Parameter::Omitted) {
                domain.validate_in(value, Some(&context))?;
                for restriction in self.mapping.restrictions(AttributeSlot {
                    entity: layout.name,
                    index,
                }) {
                    if restriction.optional
                        && matches!(value, Parameter::NotProvided)
                    {
                        continue;
                    }
                    restriction.narrowed.validate_restriction(
                        restriction.original,
                        value,
                        &context,
                    )?;
                }
            }
            T::deserialize(value)
        };
        decode().map_err(|source| Error::EntityAttribute {
            entity: layout.name,
            index,
            source: Box::new(source),
        })
    }
}

struct AttributeContext<'parts, 'record> {
    parts: &'parts EntityParts<'record>,
    slot: AttributeSlot,
}

impl NumericContext for AttributeContext<'_, '_> {
    fn read(
        &self,
        attribute: NumericAttribute,
        read: NumericRead,
    ) -> Result<NumericValue> {
        self.parts.read(attribute, read)
    }

    fn capture_read(
        &self,
        attribute: NumericAttribute,
        read: NumericRead,
    ) -> super::numeric_inputs::CapturedRead {
        self.parts.capture_read(attribute, read)
    }

    fn defer_numeric(&self, check: super::domain::NumericCheck) -> bool {
        self.parts.collector.is_some_and(|collector| {
            collector.record_numeric(Some(self.slot), check, self);
            true
        })
    }

    fn unique_values(
        &self,
        keys: Vec<(usize, super::domain::ValueKey<'static>)>,
    ) {
        if let Some(collector) = self.parts.collector {
            collector.record_uniqueness(Some(self.slot), keys);
        }
    }

    fn reference(&self, domain: Domain, name: &crate::ast::Name) {
        if let Some(collector) = self.parts.collector {
            collector.record(Some(self.slot), domain, name);
        }
    }

    fn restricted_reference(
        &self,
        original: Domain,
        narrowed: Domain,
        name: &crate::ast::Name,
    ) {
        if let Some(collector) = self.parts.collector {
            collector.record_restriction(
                Some(self.slot),
                original,
                narrowed,
                name,
                self,
            );
        }
    }
}

impl EntityParts<'_> {
    fn parameter(&self, slot: AttributeSlot) -> Result<&Parameter> {
        let missing = || Error::NumericEvaluation("missing attribute slot");
        if let Some((_, values)) =
            self.seen.iter().find(|(name, _)| *name == slot.entity)
        {
            return values.get(slot.index).ok_or_else(missing);
        }
        match &self.source {
            Source::External(record) => {
                let mut components = record
                    .0
                    .iter()
                    .filter(|component| component.name == slot.entity);
                let component = components.next().ok_or_else(missing)?;
                if components.next().is_some() {
                    return Err(Error::DuplicateEntityComponent(
                        component.name.clone(),
                    ));
                }
                let Parameter::List(values) = &component.parameter else {
                    return Err(missing());
                };
                values.get(slot.index).ok_or_else(missing)
            }
            Source::Internal(_) => {
                let (values, root) = self.original.ok_or_else(missing)?;
                let slots =
                    self.slots.get_or_init(|| internal_slots(root, values));
                slots
                    .get(slot.entity)
                    .and_then(|values| values.get(slot.index))
                    .ok_or_else(missing)
            }
        }
    }
}

impl NumericContext for EntityParts<'_> {
    fn capture_read(
        &self,
        attribute: NumericAttribute,
        read: NumericRead,
    ) -> super::numeric_inputs::CapturedRead {
        use super::numeric_inputs::CapturedRead;
        if let Some(programs) = self.mapping.programs(attribute) {
            return if matches!(
                read,
                NumericRead::Value
                    | NumericRead::RealValue
                    | NumericRead::IntegerValue
            ) {
                CapturedRead::Derived(programs.to_vec())
            } else {
                CapturedRead::from_result(self.read(attribute, read), read)
            };
        }
        let NumericAttribute::Explicit(slot) = attribute else {
            return CapturedRead::from_result(self.read(attribute, read), read);
        };
        let read = self.effective_read(slot, read);
        CapturedRead::from_result(
            self.parameter(slot).and_then(|value| read.read(value)),
            read,
        )
    }

    fn read(
        &self,
        attribute: NumericAttribute,
        read: NumericRead,
    ) -> Result<NumericValue> {
        if let Some(programs) = self.mapping.programs(attribute) {
            if !matches!(
                read,
                NumericRead::Value
                    | NumericRead::RealValue
                    | NumericRead::IntegerValue
            ) {
                return Err(Error::NumericEvaluation(
                    "derived aggregate or string observation unsupported",
                ));
            }
            self.derived_value(attribute, programs)
        } else if let NumericAttribute::Explicit(slot) = attribute {
            self.effective_read(slot, read).read(self.parameter(slot)?)
        } else {
            Err(Error::NumericEvaluation("missing derived declaration"))
        }
    }
}

impl EntityParts<'_> {
    fn effective_read(
        &self,
        slot: AttributeSlot,
        read: NumericRead,
    ) -> NumericRead {
        if matches!(read, NumericRead::Value | NumericRead::RealValue)
            && self
                .mapping
                .restrictions(slot)
                .iter()
                .any(|restriction| restriction.narrowed.requires_integer())
        {
            NumericRead::IntegerValue
        } else {
            read
        }
    }

    fn derived_value(
        &self,
        attribute: NumericAttribute,
        programs: &[NumericProgram],
    ) -> Result<NumericValue> {
        {
            let mut state = self.evaluation.borrow_mut();
            if let Some(value) = state.values.get(&attribute) {
                return Ok(*value);
            }
            if !state.active.insert(attribute) {
                return Err(Error::CyclicDerivedAttribute(attribute));
            }
        }
        let result = numeric::evaluate_derivations(attribute, programs, self);
        let mut state = self.evaluation.borrow_mut();
        state.active.remove(&attribute);
        if let Ok(value) = result {
            state.values.insert(attribute, value);
        }
        result
    }
}

/// The same ancestor-first ordering as `decode_parts`, deduplicating diamonds.
/// Only invoked for a dynamic read; ordinary records do not build a slot map.
fn internal_slots<'a>(
    root: &'static EntityLayout,
    mut values: &'a [Parameter],
) -> HashMap<&'static str, &'a [Parameter]> {
    let mut pending = vec![(root, false)];
    let mut visited = std::collections::HashSet::new();
    let mut slots = HashMap::new();
    while let Some((layout, ready)) = pending.pop() {
        if ready {
            let Some((component, remaining)) =
                values.split_at_checked(layout.attribute_count)
            else {
                // decode_parts will reject a truncated record, including
                // requests for any slot not present in this partial index.
                break;
            };
            slots.insert(layout.name, component);
            values = remaining;
        } else if visited.insert(layout.name) {
            pending.push((layout, true));
            pending.extend(
                layout.parents.iter().rev().map(|parent| (*parent, false)),
            );
        }
    }
    slots
}

/// Generated entity holders share one decoder for both wire mappings.
pub trait EntityHolder: Holder {
    const LAYOUT: EntityLayout;

    /// Cached effective mapping for this concrete entity.
    fn instance_layout() -> &'static InstanceLayout;

    /// Decode the parent components, then the local explicit attributes.
    ///
    /// # Errors
    /// Returns an error for an invalid entity component.
    fn decode_parts(parts: &mut EntityParts<'_>) -> Result<Self>;

    /// Validate the schema's internal mapping for this concrete entity.
    ///
    /// # Errors
    /// Returns an error when its complete inheritance closure is not
    /// instantiable.
    fn validate_internal() -> Result<()> {
        EntityLayout::validate(&Self::LAYOUT.ancestry()).map_err(Error::from)
    }

    /// Decode a flat, internally mapped entity record.
    ///
    /// # Errors
    /// Returns an error for the wrong entity type or invalid attributes.
    fn decode_internal(record: &Record) -> Result<Self> {
        Self::decode_internal_collect(record, None)
    }

    /// Decode and collect typed graph edges.
    ///
    /// # Errors
    /// Returns an error if hydration fails.
    #[doc(hidden)]
    fn decode_internal_collect(
        record: &Record,
        collector: Option<&ReferenceCollector>,
    ) -> Result<Self> {
        if record.name != Self::LAYOUT.name {
            return Err(Error::UnknownEntityName {
                entity_name: record.name.clone(),
                table: Self::LAYOUT.name,
            });
        }
        Self::validate_internal()?;
        let mut parts = EntityParts::internal(
            record,
            &Self::LAYOUT,
            Self::instance_layout(),
            collector,
        )?;
        let value = Self::decode_parts(&mut parts)?;
        parts.finish(Self::LAYOUT.name)?;
        Ok(value)
    }

    /// Decode a complete externally mapped entity with one concrete leaf.
    ///
    /// # Errors
    /// Returns an error for incomplete, surplus or invalid components.
    fn decode_external(record: &SubSuperRecord) -> Result<Self> {
        Self::validate_internal()?;
        let mut parts =
            EntityParts::external(record, Self::instance_layout(), None);
        let value = Self::decode_parts(&mut parts)?;
        parts.finish(Self::LAYOUT.name)?;
        Ok(value)
    }
    /// Decode this entity's ancestry from a validated multi-leaf instance.
    ///
    /// # Errors
    /// Returns an error if its required components cannot be decoded.
    fn decode_projection(
        record: &SubSuperRecord,
        mapping: &InstanceLayout,
    ) -> Result<Self> {
        <Self as EntityHolder>::decode_projection_collect(record, mapping, None)
    }

    /// Decode one projection and collect its typed graph edges.
    ///
    /// # Errors
    /// Returns an error if hydration fails.
    #[doc(hidden)]
    fn decode_projection_collect(
        record: &SubSuperRecord,
        mapping: &InstanceLayout,
        collector: Option<&ReferenceCollector>,
    ) -> Result<Self> {
        Self::decode_parts(&mut EntityParts::external(
            record, mapping, collector,
        ))
    }
}
