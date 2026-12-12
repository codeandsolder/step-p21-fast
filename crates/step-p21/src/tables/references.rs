//! Deferred, nonrecursive validation of typed STEP graph edges.
use super::{
    AttributeSlot, Domain, EntityLayout,
    numeric::{NumericAttribute, NumericContext, NumericRead, NumericValue},
};
use crate::{
    ast::Name,
    error::{Error, Result},
};
use std::{
    cell::RefCell,
    collections::{BTreeMap, HashMap},
    sync::Arc,
};

/// The concrete identity of a stored record, including its entity ancestry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReferenceTarget {
    Entity(Arc<[&'static str]>),
    Defined(&'static str),
}

impl ReferenceTarget {
    pub(super) fn from_layout(layout: &'static EntityLayout) -> Self {
        Self::from_components(layout.ancestry().into_keys())
    }

    pub(super) fn from_components(
        names: impl IntoIterator<Item = &'static str>,
    ) -> Self {
        let mut names: Vec<_> = names.into_iter().collect();
        names.sort_unstable();
        names.dedup();
        Self::Entity(names.into())
    }

    fn matches(&self, expected: ReferenceType) -> bool {
        match (self, expected) {
            (Self::Entity(names), ReferenceType::Entity(name)) => {
                names.binary_search(&name).is_ok()
            }
            (Self::Defined(actual), ReferenceType::Defined(expected)) => {
                *actual == expected
            }
            _ => false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ReferenceType {
    Entity(&'static str),
    Defined(&'static str),
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Obligation {
    source: u64,
    slot: Option<AttributeSlot>,
    expected: Vec<ReferenceType>,
}

impl Obligation {
    fn check(&self, id: u64, target: &ReferenceTarget) -> Result<()> {
        if self
            .expected
            .iter()
            .any(|expected| target.matches(*expected))
        {
            Ok(())
        } else {
            Err(Error::ReferenceTargetMismatch {
                source_id: self.source,
                slot: self.slot,
                target: id,
                expected: self.expected.clone(),
                actual: target.clone(),
            })
        }
    }
}

/// A temporary per-record sink, shared by all projections of a complex record.
/// Only reference identities and expected types survive hydration.
#[derive(Default)]
pub struct ReferenceCollector {
    edges: RefCell<Vec<(Name, Obligation)>>,
    source: u64,
}

impl ReferenceCollector {
    #[must_use = "the collector records typed references during hydration"]
    pub fn new(source: u64) -> Self {
        Self {
            source,
            edges: RefCell::new(Vec::new()),
        }
    }

    pub(super) fn record(
        &self,
        slot: Option<AttributeSlot>,
        domain: Domain,
        name: &Name,
    ) {
        self.record_types(slot, domain.reference_types(), name);
    }

    pub(super) fn record_types(
        &self,
        slot: Option<AttributeSlot>,
        expected: Option<Vec<ReferenceType>>,
        name: &Name,
    ) {
        let Some(mut expected) = expected else {
            return;
        };
        expected.sort_unstable();
        expected.dedup();
        self.edges.borrow_mut().push((
            name.clone(),
            Obligation {
                source: self.source,
                slot,
                expected,
            },
        ));
    }
}

impl NumericContext for ReferenceCollector {
    fn read(
        &self,
        _attribute: NumericAttribute,
        _read: NumericRead,
    ) -> Result<NumericValue> {
        Err(Error::NumericEvaluation("no entity context"))
    }

    fn reference(&self, domain: Domain, name: &Name) {
        self.record(None, domain, name);
    }
}

/// Reference metadata committed atomically alongside the typed maps.
/// Pending local edges are indexed by target ID, so appending a section only
/// revisits obligations for newly arrived targets.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReferenceIndex {
    targets: HashMap<u64, ReferenceTarget>,
    pending: BTreeMap<u64, Vec<Obligation>>,
    external: Vec<(Name, Obligation)>,
}

impl ReferenceIndex {
    /// Stage a newly decoded record and its reference obligations.
    #[doc(hidden)]
    pub fn stage(
        &mut self,
        id: u64,
        target: ReferenceTarget,
        collector: ReferenceCollector,
    ) {
        self.targets.insert(id, target);
        for (name, obligation) in collector.edges.into_inner() {
            if let Name::Entity(id) = name {
                self.pending.entry(id).or_default().push(obligation);
            } else {
                self.external.push((name, obligation));
            }
        }
    }

    /// Check new targets and edges without changing the existing index.
    ///
    /// # Errors
    /// Returns an error when a known reference target has the wrong type.
    #[doc(hidden)]
    pub fn validate_stage(&self, staged: &mut Self) -> Result<()> {
        for (&id, target) in &staged.targets {
            if let Some(edges) = self.pending.get(&id) {
                for edge in edges {
                    edge.check(id, target)?;
                }
            }
        }
        let mut resolved = Vec::new();
        for (&id, edges) in &staged.pending {
            if let Some(target) =
                staged.targets.get(&id).or_else(|| self.targets.get(&id))
            {
                for edge in edges {
                    edge.check(id, target)?;
                }
                resolved.push(id);
            }
        }
        for id in resolved {
            staged.pending.remove(&id);
        }
        Ok(())
    }

    /// Commit a validated stage. The generated table decoder has already
    /// checked uniqueness and all newly resolved edges.
    #[doc(hidden)]
    pub fn commit(&mut self, staged: Self) {
        for id in staged.targets.keys() {
            self.pending.remove(id);
        }
        self.targets.extend(staged.targets);
        for (id, edges) in staged.pending {
            self.pending.entry(id).or_default().extend(edges);
        }
        self.external.extend(staged.external);
    }

    /// Check that every reference in the local graph has a known target.
    ///
    /// # Errors
    /// Reports dangling local references or unresolved external/value names.
    pub fn validate_complete(&self) -> Result<()> {
        if let Some((&target, edges)) = self.pending.first_key_value()
            && let Some(edge) = edges.first()
        {
            return Err(Error::DanglingReference {
                source_id: edge.source,
                slot: edge.slot,
                target,
            });
        }
        if let Some((name, _)) = self.external.first() {
            return Err(Error::UnsupportedReference(name.clone()));
        }
        Ok(())
    }

    /// Number of unresolved reference occurrences, including external names.
    #[must_use = "the count indicates whether more reference resolution is needed"]
    pub fn pending_count(&self) -> usize {
        self.pending.values().map(Vec::len).sum::<usize>() + self.external.len()
    }
}
