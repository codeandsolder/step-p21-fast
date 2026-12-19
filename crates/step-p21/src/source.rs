//! Located STEP records and read-only views over the authored exchange.

use crate::{
    ast::{DataSection, EntityInstance, Exchange, Parameter, Record},
    graph::{
        EntityRecords, ReferenceGraph, build_index, entity_id,
        entity_ref_value, indexed_entity, indexed_entry, record_named, records,
        visit_parameter_entity_refs,
    },
};
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, sync::OnceLock};

/// Borrowed view of one authored DATA section with source coordinates.
#[derive(Clone, Copy)]
pub struct StepSection<'a> {
    data_section: usize,
    view: StepSectionView<'a>,
}

impl<'a> StepSection<'a> {
    /// Create a read-only source view using the supplied section-local index.
    #[must_use = "The returned source value carries the requested information."]
    pub const fn new(
        data_section: usize,
        entities: &'a [EntityInstance],
        index: &'a HashMap<u64, usize>,
    ) -> Self {
        Self {
            data_section,
            view: StepSectionView::new(entities, index),
        }
    }

    /// Return the unlocated view of this DATA section.
    #[must_use = "The returned source value carries the requested information."]
    pub const fn view(self) -> StepSectionView<'a> {
        self.view
    }

    /// Resolve an entity in this section by its authored ID.
    #[must_use = "The returned source value carries the requested information."]
    pub fn entity(&self, id: u64) -> Option<StepEntity<'a>> {
        let (ordinal, entity) =
            indexed_entry(id, self.view.entities, self.view.index)?;
        Some(StepEntity {
            source: SourceEntity {
                data_section: self.data_section,
                ordinal,
                id,
            },
            entity,
        })
    }

    /// Iterate the source records in their original order.
    #[must_use = "The returned source value carries the requested information."]
    pub fn iter(&self) -> impl Iterator<Item = StepEntity<'a>> + '_ {
        self.view
            .entities
            .iter()
            .enumerate()
            .map(|(ordinal, entity)| StepEntity {
                source: SourceEntity {
                    data_section: self.data_section,
                    ordinal,
                    id: entity_id(entity),
                },
                entity,
            })
    }
}

/// Parser-neutral entity lookup for callers that have one DATA section's
/// contents but no document-level section index. This view deliberately cannot
/// manufacture [`SourceEntity`] provenance.
pub struct StepSectionView<'a, E: EntityRecords + ?Sized = [EntityInstance]> {
    entities: &'a E,
    index: &'a HashMap<u64, usize>,
}

impl<E: EntityRecords + ?Sized> Copy for StepSectionView<'_, E> {}
impl<E: EntityRecords + ?Sized> Clone for StepSectionView<'_, E> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<'a, E: EntityRecords + ?Sized> StepSectionView<'a, E> {
    /// Create a read-only source view using the supplied section-local index.
    #[must_use = "The returned source value carries the requested information."]
    pub const fn new(entities: &'a E, index: &'a HashMap<u64, usize>) -> Self {
        Self { entities, index }
    }

    /// Resolve an entity in this section by its authored ID.
    #[must_use = "The returned source value carries the requested information."]
    pub fn entity(&self, id: u64) -> Option<StepEntityView<'a>> {
        Some(StepEntityView {
            entity: indexed_entity(id, self.entities, self.index)?,
        })
    }
}

/// Source identity within one immutable exchange snapshot.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
)]
pub struct SourceEntity {
    /// Zero-based DATA section index.
    pub data_section: usize,
    /// Zero-based original record position.
    pub ordinal: usize,
    /// Authored STEP entity ID.
    pub id: u64,
}

/// One located record in a DATA section.
#[derive(Clone, Copy)]
pub struct StepEntity<'a> {
    source: SourceEntity,
    entity: &'a EntityInstance,
}

impl<'a> StepEntity<'a> {
    /// Borrow an explicit EXPRESS attribute using generated wire metadata.
    #[must_use = "Inspect the borrowed authored attribute."]
    pub fn attribute(
        self,
        schema: &impl crate::schema::WireAccess,
        slot: crate::schema::WireAttribute,
    ) -> Option<StepValue<'a>> {
        schema.attribute(self.entity, slot).map(StepValue)
    }

    /// Return the original document-global source location.
    #[must_use = "The returned source value carries the requested information."]
    pub const fn source(self) -> SourceEntity {
        self.source
    }

    /// Reconstruct the authored record in canonical Part 21 text.
    ///
    /// Preserves parameter values, nested lists, typed values and references,
    /// but not the original whitespace or numeric literal spelling.
    /// # Errors
    /// Returns an error when the record cannot be represented in Part 21 text.
    pub fn source_text(self) -> Result<String, crate::text::TextError> {
        let mut text = String::new();
        crate::text::write_entity(self.entity, &mut text)?;
        Ok(text)
    }

    /// Iterate the authored record components without flattening complex
    /// entities.
    pub fn records(self) -> impl Iterator<Item = StepRecord<'a>> {
        records(self.entity).iter().map(StepRecord)
    }

    /// Find a named simple record or component of a complex entity.
    #[must_use = "The returned source value carries the requested information."]
    pub fn record_named(self, name: &str) -> Option<StepRecord<'a>> {
        record_named(self.entity, name).map(StepRecord)
    }
}

/// An unlocated entity view.
#[derive(Clone, Copy)]
pub struct StepEntityView<'a> {
    entity: &'a EntityInstance,
}

impl<'a> StepEntityView<'a> {
    /// Borrow an explicit EXPRESS attribute using generated wire metadata.
    #[must_use = "Inspect the borrowed authored attribute."]
    pub fn attribute(
        self,
        schema: &impl crate::schema::WireAccess,
        slot: crate::schema::WireAttribute,
    ) -> Option<StepValue<'a>> {
        schema.attribute(self.entity, slot).map(StepValue)
    }

    /// Borrow an explicit component, including inherited zero-attribute facets.
    #[must_use = "Inspect the borrowed authored component."]
    pub fn component(
        self,
        schema: &impl crate::schema::WireAccess,
        declaration: &str,
    ) -> Option<StepList<'a>> {
        schema.component(self.entity, declaration).map(StepList)
    }

    /// Find a named simple record or component of a complex entity.
    #[must_use = "The returned source value carries the requested information."]
    pub fn record_named(self, name: &str) -> Option<StepRecord<'a>> {
        record_named(self.entity, name).map(StepRecord)
    }
}

/// Read-only view of a STEP record.
#[derive(Clone, Copy)]
pub struct StepRecord<'a>(&'a Record);

impl<'a> StepRecord<'a> {
    /// The authored record type name.
    #[must_use = "The returned source value carries the requested information."]
    pub fn name(self) -> &'a str {
        &self.0.name
    }

    /// Visit every local entity reference, including nested and typed
    /// parameters, in authored parameter order. Repeated references remain
    /// observable.
    pub fn visit_entity_refs(self, mut visit: impl FnMut(u64)) {
        visit_parameter_entity_refs(&self.0.parameter, &mut visit);
    }

    /// Return the record parameter value.
    #[must_use = "The returned source value carries the requested information."]
    pub const fn value(self) -> StepValue<'a> {
        StepValue(&self.0.parameter)
    }
}

/// Read-only view of a STEP parameter.
#[derive(Clone, Copy)]
pub struct StepValue<'a>(&'a Parameter);

impl<'a> StepValue<'a> {
    /// Read a parameter as a list, without coercion.
    #[must_use = "The returned source value carries the requested information."]
    pub fn list(self) -> Option<StepList<'a>> {
        match self.0 {
            Parameter::List(items) => Some(StepList(items)),
            _ => None,
        }
    }

    /// Read a string-valued parameter.
    #[must_use = "The returned source value carries the requested information."]
    pub fn string(self) -> Option<&'a str> {
        match self.0 {
            Parameter::String(value) => Some(value),
            _ => None,
        }
    }

    /// Read the enumeration token without surrounding dots.
    #[must_use = "The returned source value carries the requested information."]
    pub fn enumeration(self) -> Option<&'a str> {
        match self.0 {
            Parameter::Enumeration(value) => Some(value),
            _ => None,
        }
    }

    /// Read a reference to a DATA entity.
    #[must_use = "The returned source value carries the requested information."]
    pub const fn entity_ref(self) -> Option<u64> {
        entity_ref_value(self.0)
    }

    /// Read a typed parameter and its inner value.
    #[must_use = "The returned source value carries the requested information."]
    pub fn typed(self) -> Option<(&'a str, Self)> {
        match self.0 {
            Parameter::Typed { keyword, parameter } => {
                Some((keyword, Self(parameter.as_ref())))
            }
            _ => None,
        }
    }

    /// Read a real or exactly representable integer value.
    #[must_use = "The returned source value carries the requested information."]
    pub fn number(self) -> Option<f64> {
        number(self.0)
    }

    /// Check whether the parameter is explicitly omitted.
    #[must_use = "The returned source value carries the requested information."]
    pub const fn is_not_provided(self) -> bool {
        matches!(self.0, Parameter::NotProvided)
    }
}

/// Read-only view of a STEP parameter list.
#[derive(Clone, Copy)]
pub struct StepList<'a>(&'a [Parameter]);

impl<'a> StepList<'a> {
    /// Return the number of list elements.
    #[must_use = "The returned source value carries the requested information."]
    pub const fn len(self) -> usize {
        self.0.len()
    }

    /// Whether this parameter list has no elements.
    #[must_use = "Inspect the list emptiness result."]
    pub const fn is_empty(self) -> bool {
        self.0.is_empty()
    }

    /// Read the indexed list element.
    #[must_use = "The returned source value carries the requested information."]
    pub fn get(self, index: usize) -> Option<StepValue<'a>> {
        self.0.get(index).map(StepValue)
    }

    /// Iterate the source records in their original order.
    #[must_use = "The returned source value carries the requested information."]
    pub fn iter(self) -> impl Iterator<Item = StepValue<'a>> {
        self.0.iter().map(StepValue)
    }
}

/// Read a real or exactly representable integer without implicit coercion.
#[must_use = "Inspect the numeric parameter result."]
pub fn number(parameter: &Parameter) -> Option<f64> {
    match parameter {
        Parameter::Real(value) => Some(*value),
        Parameter::Integer(value) => exact_integer(*value),
        _ => None,
    }
}

// A binary64 has 53 significant bits; integers with trailing zero bits may
// remain exactly representable even when their magnitude exceeds 2^53.
fn exact_integer(value: i64) -> Option<f64> {
    let magnitude = value.unsigned_abs();
    if magnitude != 0
        && magnitude.bit_width() - magnitude.trailing_zeros()
            > f64::MANTISSA_DIGITS
    {
        return None;
    }
    let high = u32::try_from(magnitude >> 32).ok()?;
    let low = u32::try_from(magnitude & u64::from(u32::MAX)).ok()?;
    let converted = f64::from(high).mul_add(4_294_967_296.0, f64::from(low));
    Some(if value.is_negative() {
        -converted
    } else {
        converted
    })
}

/// A parsed exchange with lazily constructed, section-local lookup and
/// reference indexes. The original AST is the only owned record storage.
#[derive(Debug)]
pub struct IndexedExchange {
    exchange: Exchange,
    caches: OnceLock<Vec<SectionCache>>,
}

#[derive(Debug, Default)]
struct SectionCache {
    index: OnceLock<HashMap<u64, usize>>,
    references: OnceLock<ReferenceGraph>,
}

impl IndexedExchange {
    /// Take ownership of the original exchange without indexing any entities.
    #[must_use = "The returned exchange owns the source records."]
    pub const fn new(exchange: Exchange) -> Self {
        Self {
            exchange,
            caches: OnceLock::new(),
        }
    }

    /// The original exchange, including all non-DATA sections.
    #[must_use = "The returned exchange exposes the original source."]
    pub const fn exchange(&self) -> &Exchange {
        &self.exchange
    }

    /// Recover the owned exchange without copying its records.
    #[must_use = "The returned exchange contains the original records."]
    pub fn into_exchange(self) -> Exchange {
        self.exchange
    }

    /// Edit the exchange in place. All old indexes are discarded before
    /// mutation; the new DATA-section layout is recognized even if the
    /// operation panics and is caught by the caller.
    pub fn edit<T>(&mut self, edit: impl FnOnce(&mut Exchange) -> T) -> T {
        let _ = self.caches.take();
        // Recreate caches lazily on the next query, even after unwind.
        edit(&mut self.exchange)
    }

    fn caches(&self) -> &[SectionCache] {
        self.caches.get_or_init(|| {
            (0..self.exchange.data.len())
                .map(|_| SectionCache::default())
                .collect()
        })
    }

    /// Authored ID to ordinal, scoped to a single DATA section.
    #[must_use = "The returned index locates records by entity ID."]
    pub fn index(&self, section: usize) -> Option<&HashMap<u64, usize>> {
        let data = self.exchange.data.get(section)?;
        let cache = self.caches().get(section)?;
        Some(cache.index.get_or_init(|| build_index(&data.entities)))
    }

    /// Borrow the authored section, retaining its original coordinates.
    #[must_use = "The returned view exposes the authored section."]
    pub fn section(&self, section: usize) -> Option<StepSection<'_>> {
        let data = self.exchange.data.get(section)?;
        Some(StepSection::new(
            section,
            &data.entities,
            self.index(section)?,
        ))
    }

    /// Reference adjacency, computed only for consumers needing it.
    #[must_use = "The returned graph exposes section-local dependencies."]
    pub fn references(&self, section: usize) -> Option<&ReferenceGraph> {
        let data = self.exchange.data.get(section)?;
        let cache = self.caches().get(section)?;
        Some(
            cache
                .references
                .get_or_init(|| ReferenceGraph::new(&data.entities)),
        )
    }

    /// Iterate DATA sections and their shared lookup indexes in authored order.
    pub fn indexed_sections(
        &self,
    ) -> impl Iterator<Item = (&DataSection, &HashMap<u64, usize>)> {
        self.exchange
            .data
            .iter()
            .zip(self.caches())
            .map(|(data, cache)| {
                (
                    data,
                    cache.index.get_or_init(|| build_index(&data.entities)),
                )
            })
    }
}
