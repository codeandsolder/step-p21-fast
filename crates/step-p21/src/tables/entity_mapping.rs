//! Schema-aware internal and external Part 21 entity mapping.
use crate::{
    ast::{Parameter, Record, SubSuperRecord},
    error::{Error, Result},
    tables::Holder,
};
use serde::Deserialize;
use std::collections::HashSet;

/// One EXPRESS declaration's explicit attributes and direct supertypes,
/// in SUBTYPE OF order.
#[derive(Debug)]
pub struct EntityLayout {
    pub name: &'static str,
    pub attribute_count: usize,
    pub parents: &'static [&'static Self],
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

    pub(super) fn matches(&self, names: &HashSet<&str>) -> bool {
        let mut seen = HashSet::new();
        let mut pending = vec![self];
        while let Some(layout) = pending.pop() {
            if seen.insert(layout.name) {
                if !names.contains(layout.name) {
                    return false;
                }
                pending.extend(layout.parents.iter().copied());
            }
        }
        seen.len() == names.len()
    }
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
    seen: Vec<(&'static str, &'a [Parameter])>,
    replay: bool,
    consumed: usize,
    total: usize,
}

impl<'a> EntityParts<'a> {
    fn internal(record: &'a Record, replay: bool) -> Result<Self> {
        let Parameter::List(values) = &record.parameter else {
            return Err(Error::ExpectedEntityAttributes(record.name.clone()));
        };
        Ok(Self {
            source: Source::Internal(values),
            seen: Vec::new(),
            replay,
            consumed: 0,
            total: values.len(),
        })
    }

    const fn external(record: &'a SubSuperRecord) -> Self {
        Self {
            source: Source::External(record),
            seen: Vec::new(),
            replay: true,
            consumed: 0,
            total: record.0.len(),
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
        if self.replay {
            self.seen.push((layout.name, values));
        }
        self.consumed += match &self.source {
            Source::Internal(_) => values.len(),
            Source::External(_) => 1,
        };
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
        layout: &'static EntityLayout,
        values: &'a [Parameter],
        index: usize,
    ) -> Result<T> {
        let value =
            values
                .get(index)
                .ok_or_else(|| Error::EntityAttributeCount {
                    entity: layout.name.to_owned(),
                    expected: layout.attribute_count,
                    actual: values.len(),
                })?;
        T::deserialize(value).map_err(|source| Error::EntityAttribute {
            entity: layout.name,
            index,
            source: Box::new(source),
        })
    }
}

/// Generated entity holders share one decoder for both wire mappings.
pub trait EntityHolder: Holder {
    const LAYOUT: EntityLayout;

    /// Decode the parent components, then the local explicit attributes.
    ///
    /// # Errors
    /// Returns an error for an invalid entity component.
    fn decode_parts(parts: &mut EntityParts<'_>) -> Result<Self>;

    /// Decode a flat, internally mapped entity record.
    ///
    /// # Errors
    /// Returns an error for the wrong entity type or invalid attributes.
    fn decode_internal(record: &Record) -> Result<Self> {
        if record.name != Self::LAYOUT.name {
            return Err(Error::UnknownEntityName {
                entity_name: record.name.clone(),
                table: Self::LAYOUT.name,
            });
        }
        let mut parts =
            EntityParts::internal(record, Self::LAYOUT.needs_replay())?;
        let value = Self::decode_parts(&mut parts)?;
        parts.finish(Self::LAYOUT.name)?;
        Ok(value)
    }

    /// Decode a complete externally mapped entity with one concrete leaf.
    ///
    /// # Errors
    /// Returns an error for incomplete, surplus or invalid components.
    fn decode_external(record: &SubSuperRecord) -> Result<Self> {
        let mut parts = EntityParts::external(record);
        let value = Self::decode_parts(&mut parts)?;
        parts.finish(Self::LAYOUT.name)?;
        Ok(value)
    }
}
