//! Borrowed, schema-derived access to authored Part 21 attribute slots.
//!
//! This is structural access, not EXPRESS conformance validation. Values are
//! borrowed from the original AST, including omitted or unset parameters.
//! No typed holder table, graph validation or entity resolution is performed.
use crate::ast::{EntityInstance, Parameter};
use std::{collections::HashSet, hash::Hash};

/// Original explicit attribute identity, qualified by declaring entity.
/// Unlike a flat ordinal, this can be resolved across schema editions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct WireAttribute {
    /// Uppercase declaring entity keyword.
    pub entity: &'static str,
    /// Uppercase original attribute name.
    pub name: &'static str,
}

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
    /// Local original explicit attribute names, in declaration order.
    pub attributes: &'static [&'static str],
    /// Ancestor-first, deduplicated declarations, including this entity last.
    pub components: &'static [WireComponent],
}

/// Borrow authored attributes through a single schema or an edition set.
pub trait WireAccess {
    /// Borrow an original explicit attribute without resolving references.
    #[must_use = "Inspect the borrowed authored attribute."]
    fn attribute<'a>(
        &self,
        entity: &'a EntityInstance,
        attribute: WireAttribute,
    ) -> Option<&'a Parameter>;

    /// Borrow a declaring component, including zero-attribute facets.
    #[must_use = "Inspect the borrowed authored component."]
    fn component<'a>(
        &self,
        entity: &'a EntityInstance,
        declaration: &str,
    ) -> Option<&'a [Parameter]>;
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

// Distinguish an edition that cannot describe this wire record from one
// that does describe it but lacks the requested declaration or attribute.
// The latter must veto a cross-edition consensus.
enum LayoutMatch<T> {
    Inapplicable,
    Missing,
    Found(T),
}

impl<T> LayoutMatch<T> {
    fn applicable(value: Option<T>) -> Self {
        value.map_or(Self::Missing, Self::Found)
    }

    fn value(self) -> Option<T> {
        match self {
            Self::Found(value) => Some(value),
            Self::Inapplicable | Self::Missing => None,
        }
    }

    fn and_then<U>(self, read: impl FnOnce(T) -> Option<U>) -> LayoutMatch<U> {
        match self {
            Self::Found(value) => LayoutMatch::applicable(read(value)),
            Self::Inapplicable => LayoutMatch::Inapplicable,
            Self::Missing => LayoutMatch::Missing,
        }
    }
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
    /// Internal mapping requires the exact total arity. External mapping
    /// requires a unique component of the exact local arity. Other external
    /// components need not be known or valid.
    #[must_use = "Inspect the borrowed component attributes."]
    pub fn component<'a>(
        &self,
        instance: &'a EntityInstance,
        declaring_entity: &str,
    ) -> Option<&'a [Parameter]> {
        self.matching_component(instance, declaring_entity).value()
    }

    fn matching_component<'a>(
        &self,
        instance: &'a EntityInstance,
        declaring_entity: &str,
    ) -> LayoutMatch<&'a [Parameter]> {
        match instance {
            EntityInstance::Simple { record, .. } => {
                let (Some(layout), Parameter::List(values)) =
                    (self.entity(&record.name), &record.parameter)
                else {
                    return LayoutMatch::Inapplicable;
                };
                if values.len() != layout.attribute_count {
                    return LayoutMatch::Inapplicable;
                }
                LayoutMatch::applicable(
                    layout
                        .components
                        .iter()
                        .find(|part| part.entity == declaring_entity)
                        .and_then(|part| {
                            values.get(
                                part.offset
                                    ..part.offset.checked_add(part.count)?,
                            )
                        }),
                )
            }
            EntityInstance::Complex { subsuper, .. } => {
                let Some(layout) = self.entity(declaring_entity) else {
                    return LayoutMatch::Inapplicable;
                };
                let mut matching = subsuper
                    .0
                    .iter()
                    .filter(|record| record.name == declaring_entity);
                let Some(record) = matching.next() else {
                    return LayoutMatch::Inapplicable;
                };
                if matching.next().is_some() {
                    return LayoutMatch::Inapplicable;
                }
                let Parameter::List(values) = &record.parameter else {
                    return LayoutMatch::Inapplicable;
                };
                if values.len() != layout.attributes.len() {
                    return LayoutMatch::Inapplicable;
                }
                LayoutMatch::Found(values.as_slice())
            }
        }
    }

    /// Read an original declared attribute without materializing a holder.
    #[must_use = "Inspect the authored value; omitted and unset remain distinct."]
    pub fn attribute<'a>(
        &self,
        instance: &'a EntityInstance,
        attribute: WireAttribute,
    ) -> Option<&'a Parameter> {
        self.matching_attribute(instance, attribute).value()
    }

    fn matching_attribute<'a>(
        &self,
        instance: &'a EntityInstance,
        attribute: WireAttribute,
    ) -> LayoutMatch<&'a Parameter> {
        self.matching_component(instance, attribute.entity)
            .and_then(|values| {
                let layout = self.entity(attribute.entity)?;
                let index = layout
                    .attributes
                    .iter()
                    .position(|name| *name == attribute.name)?;
                values.get(index)
            })
    }
}

impl WireAccess for WireSchema {
    fn attribute<'a>(
        &self,
        entity: &'a EntityInstance,
        attribute: WireAttribute,
    ) -> Option<&'a Parameter> {
        Self::attribute(self, entity, attribute)
    }

    fn component<'a>(
        &self,
        entity: &'a EntityInstance,
        declaration: &str,
    ) -> Option<&'a [Parameter]> {
        Self::component(self, entity, declaration)
    }
}

/// A collection of schema editions used when an exchange does not nominate
/// one known schema. Never choose an arbitrary edition's conflicting offset.
#[derive(Debug, Clone, Copy)]
pub struct WireSchemaSet {
    schemas: &'static [&'static WireSchema],
}

impl WireSchemaSet {
    /// Construct a set of independently generated schemas.
    #[must_use = "Use the schema set for unambiguous cross-edition access."]
    pub const fn new(schemas: &'static [&'static WireSchema]) -> Self {
        Self { schemas }
    }

    /// Borrow a component only if every matching wire layout agrees.
    #[must_use = "Inspect the unambiguously located component."]
    pub fn component<'a>(
        &self,
        entity: &'a EntityInstance,
        declaration: &str,
    ) -> Option<&'a [Parameter]> {
        self.consensus(|schema| schema.matching_component(entity, declaration))
    }

    /// Borrow an attribute only if every matching wire layout points to the
    /// very same authored parameter, not merely an equal parameter value.
    #[must_use = "Inspect the unambiguously located authored attribute."]
    pub fn attribute<'a>(
        &self,
        entity: &'a EntityInstance,
        attribute: WireAttribute,
    ) -> Option<&'a Parameter> {
        self.consensus(|schema| schema.matching_attribute(entity, attribute))
    }

    fn consensus<'a, T: ?Sized>(
        &self,
        locate: impl Fn(&WireSchema) -> LayoutMatch<&'a T>,
    ) -> Option<&'a T> {
        let mut chosen: Option<&'a T> = None;
        for schema in self.schemas {
            let candidate = match locate(schema) {
                LayoutMatch::Inapplicable => continue,
                LayoutMatch::Missing => return None,
                LayoutMatch::Found(candidate) => candidate,
            };
            if chosen.is_some_and(|previous| !std::ptr::eq(previous, candidate))
            {
                return None;
            }
            chosen = Some(candidate);
        }
        chosen
    }
}

impl WireAccess for WireSchemaSet {
    fn attribute<'a>(
        &self,
        entity: &'a EntityInstance,
        attribute: WireAttribute,
    ) -> Option<&'a Parameter> {
        Self::attribute(self, entity, attribute)
    }

    fn component<'a>(
        &self,
        entity: &'a EntityInstance,
        declaration: &str,
    ) -> Option<&'a [Parameter]> {
        Self::component(self, entity, declaration)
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
) -> impl Iterator<Item = T>
where
    P::IntoIter: DoubleEndedIterator,
{
    let mut pending = vec![(root, false)];
    let mut visited = HashSet::new();
    std::iter::from_fn(move || {
        while let Some((entity, ready)) = pending.pop() {
            if ready {
                return Some(entity);
            }
            if visited.insert(identity(entity)) {
                pending.push((entity, true));
                pending.extend(
                    parents(entity)
                        .into_iter()
                        .rev()
                        .map(|parent| (parent, false)),
                );
            }
        }
        None
    })
}
