//! Borrowed, schema-derived access to authored Part 21 attribute slots.
//!
//! This is structural access, not EXPRESS conformance validation. Values are
//! borrowed from the original AST, including omitted or unset parameters.
//! No typed holder table, graph validation or entity resolution is performed.
use crate::{
    ast::{EntityInstance, Parameter},
    tables::AttributeSlot,
};
use std::{collections::HashSet, hash::Hash};

/// One declaration's explicit attributes in an internally mapped instance.
#[derive(Debug, Clone, Copy)]
pub struct WireComponent {
    /// Original declaring entity's uppercase Part 21 keyword.
    pub entity: &'static str,
    /// Offset in the complete flat parameter list.
    pub offset: usize,
    /// Number of original explicit attributes (including derived wire slots).
    pub count: usize,
}

/// The complete internal wire layout of one entity declaration.
#[derive(Debug, Clone, Copy)]
pub struct WireEntity {
    /// Uppercase Part 21 keyword.
    pub keyword: &'static str,
    /// Total number of parameters in the internally mapped record.
    pub attribute_count: usize,
    /// Ancestor-first, deduplicated declarations, including this entity last.
    pub components: &'static [WireComponent],
}

/// Static EXPRESS wire layout metadata generated from a schema.
///
/// Layouts are sorted by keyword; attribute lookup allocates no storage and
/// does not copy values. External mapping permits independently readable
/// components even when other components are unsupported by the consumer.
#[derive(Debug, Clone, Copy)]
pub struct WireSchema {
    entities: &'static [WireEntity],
}

impl WireSchema {
    /// Construct from generated metadata sorted by ascending wire keyword.
    #[must_use = "Use the schema to interpret authored entity attributes."]
    pub const fn new(entities: &'static [WireEntity]) -> Self {
        Self { entities }
    }

    /// Find a declaration by its wire keyword.
    #[must_use = "Inspect the declaration if present in this schema."]
    pub fn entity(&self, keyword: &str) -> Option<&'static WireEntity> {
        let index = self
            .entities
            .binary_search_by_key(&keyword, |entity| entity.keyword)
            .ok()?;
        self.entities.get(index)
    }

    /// Borrow the original explicit attributes of the nominated component.
    ///
    /// For internal mapping, require the exact total arity and use the
    /// compiler's ancestor-first offsets. For external mapping, require an
    /// unambiguous component with the exact local arity. Other external
    /// components need not be known or valid; this does not certify the
    /// complete instance, its attribute domains or subtype constraints.
    #[must_use = "Inspect the borrowed component attributes."]
    pub fn component<'a>(
        &self,
        instance: &'a EntityInstance,
        declaring_entity: &str,
    ) -> Option<&'a [Parameter]> {
        match instance {
            EntityInstance::Simple { record, .. } => {
                let layout = self.entity(&record.name)?;
                let Parameter::List(values) = &record.parameter else {
                    return None;
                };
                if values.len() != layout.attribute_count {
                    return None;
                }
                let part = layout
                    .components
                    .iter()
                    .find(|part| part.entity == declaring_entity)?;
                values.get(part.offset..part.offset.checked_add(part.count)?)
            }
            EntityInstance::Complex { subsuper, .. } => {
                let layout = self.entity(declaring_entity)?;
                let part = layout.components.last()?;
                if part.entity != declaring_entity {
                    return None;
                }
                let mut matching = subsuper
                    .0
                    .iter()
                    .filter(|record| record.name == declaring_entity);
                let record = matching.next()?;
                if matching.next().is_some() {
                    return None;
                }
                let Parameter::List(values) = &record.parameter else {
                    return None;
                };
                (values.len() == part.count).then_some(values.as_slice())
            }
        }
    }

    /// Read an original declared attribute slot without materializing a holder.
    #[must_use = "Inspect the authored value; omitted and unset remain distinct."]
    pub fn attribute<'a>(
        &self,
        instance: &'a EntityInstance,
        slot: AttributeSlot,
    ) -> Option<&'a Parameter> {
        self.component(instance, slot.entity)?.get(slot.index)
    }
}

/// Shared Part 21 inheritance traversal for both generated wire layouts and
/// typed-holder decoding. Parents are visited in declaration order, shared
/// ancestors exactly once, and the entity itself after its ancestors.
///
/// The input is a legalized, acyclic inheritance graph.
#[doc(hidden)]
#[must_use = "The ordered declarations determine inherited wire offsets."]
pub fn ancestor_first<T: Copy, K: Eq + Hash, P: IntoIterator<Item = T>>(
    root: T,
    identity: impl Fn(T) -> K,
    parents: impl Fn(T) -> P,
) -> Vec<T>
where
    P::IntoIter: DoubleEndedIterator,
{
    let mut pending = vec![(root, false)];
    let mut visited = HashSet::new();
    let mut ordered = Vec::new();
    while let Some((entity, ready)) = pending.pop() {
        if ready {
            ordered.push(entity);
        } else if visited.insert(identity(entity)) {
            pending.push((entity, true));
            pending.extend(
                parents(entity)
                    .into_iter()
                    .rev()
                    .map(|parent| (parent, false)),
            );
        }
    }
    ordered
}
