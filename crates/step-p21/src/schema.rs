//! Borrowed, schema-derived access to authored Part 21 attribute slots.
//!
//! This is structural access, not EXPRESS conformance validation. Values are
//! borrowed from the original AST, including omitted or unset parameters.
//! No typed holder table, graph validation or entity resolution is performed.
use crate::ast::{EntityInstance, Parameter};
use std::{
    collections::{HashMap, HashSet},
    hash::Hash,
    sync::OnceLock,
};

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
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WireComponent {
    /// Original declaring entity's uppercase Part 21 keyword.
    pub entity: &'static str,
    /// Offset in the complete flat parameter list.
    pub offset: usize,
    /// Original local attribute identities in wire order, including derived
    /// slots.
    pub attributes: &'static [&'static str],
}

/// The complete internal wire layout of one entity declaration.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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

// A matched source component, with the original attribute identities from
// the same declaration layout. No second declaration lookup is necessary.
struct AuthoredComponent<'a> {
    values: &'a [Parameter],
    attributes: &'static [&'static str],
}

impl<'a> AuthoredComponent<'a> {
    fn attribute(&self, name: &str) -> Option<&'a Parameter> {
        self.values
            .get(self.attributes.iter().position(|slot| *slot == name)?)
    }
}

// Select the actual source record once, then consider only the layouts of
// that keyword. An incompatible arity does not participate in consensus;
// a compatible layout lacking the requested component or slot vetoes it.
fn locate<
    'a,
    T: ?Sized,
    K: PartialEq,
    I: Iterator<Item = &'static WireEntity>,
>(
    instance: &'a EntityInstance,
    declaration: &str,
    layouts: impl FnOnce(&str) -> I,
    read: impl Fn(AuthoredComponent<'a>) -> Option<(&'a T, K)>,
) -> Option<&'a T> {
    let (record, external) = match instance {
        EntityInstance::Simple { record, .. } => (record, false),
        EntityInstance::Complex { subsuper, .. } => {
            let mut matching = subsuper
                .0
                .iter()
                .filter(|record| record.name == declaration);
            let record = matching.next()?;
            if matching.next().is_some() {
                return None;
            }
            (record, true)
        }
    };
    let Parameter::List(values) = &record.parameter else {
        return None;
    };
    let mut chosen: Option<(&'a T, K)> = None;
    for layout in layouts(&record.name) {
        let component = if external {
            if values.len() != layout.attributes.len() {
                continue;
            }
            AuthoredComponent {
                values,
                attributes: layout.attributes,
            }
        } else {
            if values.len() != layout.attribute_count {
                continue;
            }
            let part = layout
                .components
                .iter()
                .find(|part| part.entity == declaration)?;
            AuthoredComponent {
                values: values.get(
                    part.offset
                        ..part.offset.checked_add(part.attributes.len())?,
                )?,
                attributes: part.attributes,
            }
        };
        let (candidate, identity) = read(component)?;
        if let Some((previous, key)) = &chosen
            && (!std::ptr::eq(*previous, candidate) || *key != identity)
        {
            return None;
        }
        chosen = Some((candidate, identity));
    }
    chosen.map(|(value, _)| value)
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
        locate(
            instance,
            declaring_entity,
            |name| self.entity(name).into_iter(),
            |part| Some((part.values, part.attributes)),
        )
    }

    /// Read an original declared attribute without materializing a holder.
    #[must_use = "Inspect the authored value; omitted and unset remain distinct."]
    pub fn attribute<'a>(
        &self,
        instance: &'a EntityInstance,
        attribute: WireAttribute,
    ) -> Option<&'a Parameter> {
        locate(
            instance,
            attribute.entity,
            |name| self.entity(name).into_iter(),
            |part| part.attribute(attribute.name).map(|value| (value, ())),
        )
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
#[derive(Debug)]
pub struct WireSchemaSet {
    schemas: &'static [&'static WireSchema],
    layouts: OnceLock<HashMap<&'static str, Vec<&'static WireEntity>>>,
}

impl WireSchemaSet {
    /// Construct a set of independently generated schemas.
    #[must_use = "Use the schema set for unambiguous cross-edition access."]
    pub const fn new(schemas: &'static [&'static WireSchema]) -> Self {
        Self {
            schemas,
            layouts: OnceLock::new(),
        }
    }

    fn layouts(&self, keyword: &str) -> &[&'static WireEntity] {
        // Deduplicate equal structural layouts once for the lifetime of the
        // schema set. Edition provenance is irrelevant to wire agreement.
        // Crucially, distinct attribute identities and positions remain
        // distinct.
        self.layouts
            .get_or_init(|| {
                let mut index = HashMap::<_, Vec<_>>::new();
                for schema in self.schemas {
                    for entity in schema.entities {
                        let layouts = index.entry(entity.keyword).or_default();
                        if !layouts.contains(&entity) {
                            layouts.push(entity);
                        }
                    }
                }
                index
            })
            .get(keyword)
            .map_or(&[], Vec::as_slice)
    }

    /// Borrow a component only if matching layouts agree on its source span
    /// and on every local attribute name in wire order. Equal arities alone
    /// do not make a positional decoder portable between editions.
    #[must_use = "Inspect the unambiguously located component."]
    pub fn component<'a>(
        &self,
        entity: &'a EntityInstance,
        declaration: &str,
    ) -> Option<&'a [Parameter]> {
        locate(
            entity,
            declaration,
            |name| self.layouts(name).iter().copied(),
            |part| Some((part.values, part.attributes)),
        )
    }

    /// Borrow an attribute only if every matching wire layout points to the
    /// very same authored parameter, not merely an equal parameter value.
    #[must_use = "Inspect the unambiguously located authored attribute."]
    pub fn attribute<'a>(
        &self,
        entity: &'a EntityInstance,
        attribute: WireAttribute,
    ) -> Option<&'a Parameter> {
        locate(
            entity,
            attribute.entity,
            |name| self.layouts(name).iter().copied(),
            |part| part.attribute(attribute.name).map(|value| (value, ())),
        )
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
