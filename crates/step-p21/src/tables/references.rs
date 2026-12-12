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
    collections::{BTreeMap, BTreeSet, HashMap},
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

/// Most reference domains name exactly one declaration. Keep that common
/// case inline instead of allocating a vector for each edge.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum ReferenceTypes {
    One(ReferenceType),
    Alternatives(Vec<ReferenceType>),
}

impl ReferenceTypes {
    pub(super) fn alternatives(mut types: Vec<ReferenceType>) -> Self {
        types.sort_unstable();
        types.dedup();
        match types.as_slice() {
            [one] => Self::One(*one),
            _ => Self::Alternatives(types),
        }
    }

    pub(super) fn as_slice(&self) -> &[ReferenceType] {
        match self {
            Self::One(one) => std::slice::from_ref(one),
            Self::Alternatives(types) => types,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Obligation {
    source: u64,
    slot: Option<AttributeSlot>,
    expected: ReferenceTypes,
}

impl Obligation {
    fn check(&self, id: u64, target: &ReferenceTarget) -> Result<()> {
        if self
            .expected
            .as_slice()
            .iter()
            .any(|expected| target.matches(*expected))
        {
            Ok(())
        } else {
            Err(Error::ReferenceTargetMismatch {
                source_id: self.source,
                slot: self.slot,
                target: id,
                expected: self.expected.as_slice().to_vec(),
                actual: target.clone(),
            })
        }
    }
}

/// A temporary per-record sink, shared by all projections of a complex record.
/// Only reference identities and expected types survive hydration.
pub struct ReferenceCollector {
    edges: RefCell<Vec<(Name, Obligation)>>,
    source: u64,
}

impl ReferenceCollector {
    #[must_use = "the collector records typed references during hydration"]
    pub const fn new(source: u64) -> Self {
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
        expected: Option<ReferenceTypes>,
        name: &Name,
    ) {
        let Some(expected) = expected else {
            return;
        };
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
    pending: BTreeMap<u64, BTreeSet<Obligation>>,
    external: BTreeSet<(Name, Obligation)>,
}

impl ReferenceIndex {
    /// Whether a record identity already exists in this graph.
    #[must_use = "the identity index enforces file-wide uniqueness"]
    pub fn contains(&self, id: u64) -> bool {
        self.targets.contains_key(&id)
    }

    /// Stage a decoded record, checking known targets and resolving edges
    /// that previously referred to this ID. Only pending obligations survive.
    ///
    /// # Errors
    /// Returns an error if a known target has the wrong type or a duplicate
    /// identity is encountered. The committed index remains unchanged.
    #[doc(hidden)]
    pub fn stage(
        &mut self,
        existing: &Self,
        id: u64,
        target: ReferenceTarget,
        collector: ReferenceCollector,
    ) -> Result<()> {
        if self.contains(id) || existing.contains(id) {
            return Err(Error::DuplicatedEntity(id));
        }
        for edge in existing.pending.get(&id).into_iter().flatten() {
            edge.check(id, &target)?;
        }
        for edge in self.pending.remove(&id).into_iter().flatten() {
            edge.check(id, &target)?;
        }
        self.targets.insert(id, target);
        for (name, obligation) in collector.edges.into_inner() {
            if let Name::Entity(id) = name {
                if let Some(target) =
                    self.targets.get(&id).or_else(|| existing.targets.get(&id))
                {
                    obligation.check(id, target)?;
                } else {
                    self.pending.entry(id).or_default().insert(obligation);
                }
            } else {
                self.external.insert((name, obligation));
            }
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

    /// Number of distinct unresolved reference obligations, including external
    /// names.
    #[must_use = "the count indicates whether more reference resolution is needed"]
    pub fn pending_count(&self) -> usize {
        self.pending.values().map(BTreeSet::len).sum::<usize>()
            + self.external.len()
    }
}
