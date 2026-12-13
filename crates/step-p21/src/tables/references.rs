//! Deferred, nonrecursive validation of typed STEP graph edges.
use super::{
    AttributeSlot, Domain, EntityLayout,
    domain::{NumericCheck, ValueKey},
    numeric::{NumericAttribute, NumericContext, NumericRead, NumericValue},
    numeric_inputs::{CapturedInputs, CapturedRead, DeferredNumericCheck},
    uniqueness::{KeyTarget, UniqueCheck},
};
use crate::{
    ast::{Name, Parameter},
    error::{Error, Result},
};
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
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

/// Capture the numeric inputs needed by a deferred domain check. Values
/// are evaluated in the referring entity, not the target's declaration.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct ValueRestriction {
    original: Domain,
    narrowed: Domain,
    reads: CapturedInputs,
    path: Vec<u64>,
}

impl ValueRestriction {
    fn new(
        original: Domain,
        narrowed: Domain,
        context: &dyn NumericContext,
    ) -> Self {
        let reads = CapturedInputs::capture(
            original.numeric_reads().chain(narrowed.numeric_reads()),
            context,
        );
        Self {
            original,
            narrowed,
            reads,
            path: Vec::new(),
        }
    }

    fn validate(
        &self,
        id: u64,
        name: &'static str,
        value: &DefinedValue,
        obligation: &Obligation,
    ) -> Result<CollectedChecks> {
        if self.path.contains(&id) {
            return Err(Error::CyclicDefinedValue(id));
        }
        let narrowed = if self.original.select_reference() {
            self.narrowed.selected_domain(name).ok_or_else(|| {
                Error::UnknownSelectAlternative(name.to_owned())
            })?
        } else {
            self.narrowed
        };
        let context = DeferredContext {
            reads: &self.reads,
            collector: ReferenceCollector::new(obligation.source),
            slot: obligation.slot,
        };
        narrowed
            .validate_restriction(value.domain, &value.parameter, &context)
            .map_err(|source| Error::ReferencedValueDomain {
                source_id: obligation.source,
                slot: obligation.slot,
                target: id,
                source: Box::new(source),
            })?;
        let mut edges = context.collector.edges.into_inner();
        for (_, edge) in &mut edges {
            if let Some(restriction) = &mut edge.restriction {
                restriction.path.clone_from(&self.path);
                restriction.path.push(id);
            }
        }
        Ok(CollectedChecks {
            edges,
            unique: context.collector.unique_checks.into_inner(),
            numeric: context.collector.numeric_checks.into_inner(),
        })
    }
}

struct CollectedChecks {
    edges: Vec<(Name, Obligation)>,
    unique: Vec<UniqueCheck>,
    numeric: Vec<DeferredNumericCheck>,
}

#[derive(Debug, Clone, PartialEq)]
struct DefinedValue {
    domain: Domain,
    parameter: Parameter,
}

struct DeferredContext<'a> {
    reads: &'a CapturedInputs,
    collector: ReferenceCollector,
    slot: Option<AttributeSlot>,
}

impl NumericContext for DeferredContext<'_> {
    fn read(
        &self,
        attribute: NumericAttribute,
        read: NumericRead,
    ) -> Result<NumericValue> {
        self.reads
            .evaluate(&|name, _| {
                Err(Error::PendingNumericReference(name.clone()))
            })
            .read(attribute, read)
    }

    fn capture_read(
        &self,
        attribute: NumericAttribute,
        read: NumericRead,
    ) -> CapturedRead {
        self.reads.get(attribute, read)
    }

    fn defer_numeric(&self, check: NumericCheck) -> bool {
        self.collector.record_numeric(self.slot, check, self);
        true
    }

    fn unique_values(&self, keys: Vec<(usize, ValueKey<'static>)>) {
        self.collector.record_uniqueness(self.slot, keys);
    }

    fn reference(&self, domain: Domain, name: &Name) {
        self.collector.record(self.slot, domain, name);
    }

    fn restricted_reference(
        &self,
        original: Domain,
        narrowed: Domain,
        name: &Name,
    ) {
        self.collector
            .record_restriction(self.slot, original, narrowed, name, self);
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Obligation {
    source: u64,
    slot: Option<AttributeSlot>,
    expected: ReferenceTypes,
    restriction: Option<Box<ValueRestriction>>,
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
    value: RefCell<Option<DefinedValue>>,
    unique_checks: RefCell<Vec<UniqueCheck>>,
    numeric_checks: RefCell<Vec<DeferredNumericCheck>>,
}

impl ReferenceCollector {
    #[must_use = "the collector records typed references during hydration"]
    pub const fn new(source: u64) -> Self {
        Self {
            source,
            edges: RefCell::new(Vec::new()),
            value: RefCell::new(None),
            unique_checks: RefCell::new(Vec::new()),
            numeric_checks: RefCell::new(Vec::new()),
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

    pub(super) fn record_uniqueness(
        &self,
        slot: Option<AttributeSlot>,
        keys: Vec<(usize, ValueKey<'static>)>,
    ) {
        self.unique_checks.borrow_mut().push(UniqueCheck {
            source: self.source,
            slot,
            keys,
        });
    }

    pub(super) fn record_numeric(
        &self,
        slot: Option<AttributeSlot>,
        check: NumericCheck,
        context: &dyn NumericContext,
    ) {
        self.numeric_checks.borrow_mut().push(DeferredNumericCheck {
            source: self.source,
            slot,
            check,
            inputs: CapturedInputs::capture(check.reads(), context),
        });
    }

    pub(super) fn retain_value(&self, domain: Domain, parameter: &Parameter) {
        *self.value.borrow_mut() = Some(DefinedValue {
            domain,
            parameter: parameter.clone(),
        });
    }

    pub(super) fn record_restriction(
        &self,
        slot: Option<AttributeSlot>,
        original: Domain,
        narrowed: Domain,
        name: &Name,
        context: &dyn NumericContext,
    ) {
        let Some(expected) = narrowed.restricted_reference_types(original)
        else {
            return;
        };
        let restriction = expected
            .as_slice()
            .iter()
            .any(|kind| matches!(kind, ReferenceType::Defined(_)))
            .then(|| {
                Box::new(ValueRestriction::new(original, narrowed, context))
            });
        self.edges.borrow_mut().push((
            name.clone(),
            Obligation {
                source: self.source,
                slot,
                expected,
                restriction,
            },
        ));
    }

    fn record_types(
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
                restriction: None,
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

    fn unique_values(&self, keys: Vec<(usize, ValueKey<'static>)>) {
        self.record_uniqueness(None, keys);
    }

    fn reference(&self, domain: Domain, name: &Name) {
        self.record(None, domain, name);
    }
}

/// Defined values must be finite even when the schema is recursive.
/// Entity identities terminate value expansion and may be cyclic.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct ValueGraph {
    outgoing: HashMap<u64, HashSet<u64>>,
    incoming: HashSet<u64>,
}

impl ValueGraph {
    fn insert(
        &mut self,
        existing: &Self,
        source: u64,
        target: u64,
    ) -> Result<()> {
        if source == target {
            return Err(Error::CyclicDefinedValue(target));
        }
        if self
            .outgoing
            .get(&source)
            .is_some_and(|targets| targets.contains(&target))
            || existing
                .outgoing
                .get(&source)
                .is_some_and(|targets| targets.contains(&target))
        {
            return Ok(());
        }
        // A node with no incoming edge cannot close a cycle. This makes
        // ordinary chains cheap in either record order.
        if (self.incoming.contains(&source)
            || existing.incoming.contains(&source))
            && self.reaches(existing, target, source)
        {
            return Err(Error::CyclicDefinedValue(source));
        }
        self.outgoing.entry(source).or_default().insert(target);
        self.incoming.insert(target);
        Ok(())
    }

    fn reaches(&self, existing: &Self, from: u64, to: u64) -> bool {
        let mut pending = vec![from];
        let mut seen = HashSet::new();
        while let Some(node) = pending.pop() {
            if node == to {
                return true;
            }
            if seen.insert(node) {
                pending.extend(
                    self.outgoing.get(&node).into_iter().flatten().copied(),
                );
                pending.extend(
                    existing.outgoing.get(&node).into_iter().flatten().copied(),
                );
            }
        }
        false
    }

    fn extend(&mut self, staged: Self) {
        for (source, targets) in staged.outgoing {
            self.outgoing.entry(source).or_default().extend(targets);
        }
        self.incoming.extend(staged.incoming);
    }
}

/// Reference metadata committed atomically alongside the typed maps.
/// Pending local edges are indexed by target ID, so appending a section only
/// revisits obligations for newly arrived targets.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ReferenceIndex {
    targets: HashMap<u64, ReferenceTarget>,
    values: HashMap<u64, DefinedValue>,
    value_graph: ValueGraph,
    pending: BTreeMap<u64, BTreeSet<Obligation>>,
    external: BTreeSet<(Name, Obligation)>,
    pending_unique: BTreeMap<Name, BTreeSet<UniqueCheck>>,
    pending_numeric: BTreeMap<Name, BTreeSet<DeferredNumericCheck>>,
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
        let mut edges = collector.edges.into_inner();
        edges.extend(
            existing
                .pending
                .get(&id)
                .into_iter()
                .flatten()
                .cloned()
                .map(|edge| (Name::Entity(id), edge)),
        );
        edges.extend(
            self.pending
                .remove(&id)
                .into_iter()
                .flatten()
                .map(|edge| (Name::Entity(id), edge)),
        );
        self.targets.insert(id, target);
        if let Some(value) = collector.value.into_inner() {
            self.values.insert(id, value);
        }
        let mut unique = collector.unique_checks.into_inner();
        unique.extend(
            existing
                .pending_unique
                .get(&Name::Entity(id))
                .into_iter()
                .flatten()
                .cloned(),
        );
        unique.extend(
            self.pending_unique
                .remove(&Name::Entity(id))
                .into_iter()
                .flatten(),
        );
        let mut numeric = collector.numeric_checks.into_inner();
        numeric.extend(
            existing
                .pending_numeric
                .get(&Name::Entity(id))
                .into_iter()
                .flatten()
                .cloned(),
        );
        numeric.extend(
            self.pending_numeric
                .remove(&Name::Entity(id))
                .into_iter()
                .flatten(),
        );
        let mut checks = CollectedChecks {
            edges,
            unique,
            numeric,
        };
        self.resolve_edges(existing, &mut checks)?;
        self.validate_unique(existing, checks.unique)?;
        self.validate_numeric(existing, checks.numeric)
    }

    fn resolve_edges(
        &mut self,
        existing: &Self,
        collected: &mut CollectedChecks,
    ) -> Result<()> {
        while let Some((name, obligation)) = collected.edges.pop() {
            let Name::Entity(id) = name else {
                self.external.insert((name, obligation));
                continue;
            };
            let Some(target) =
                self.targets.get(&id).or_else(|| existing.targets.get(&id))
            else {
                self.pending.entry(id).or_default().insert(obligation);
                continue;
            };
            obligation.check(id, target)?;
            if let ReferenceTarget::Defined(name) = target {
                if self.values.contains_key(&obligation.source)
                    || existing.values.contains_key(&obligation.source)
                {
                    self.value_graph.insert(
                        &existing.value_graph,
                        obligation.source,
                        id,
                    )?;
                }
                if let Some(restriction) = &obligation.restriction {
                    let value = self
                        .values
                        .get(&id)
                        .or_else(|| existing.values.get(&id))
                        .ok_or(Error::MissingDefinedValue(id))?;
                    let checks =
                        restriction.validate(id, name, value, &obligation)?;
                    collected.edges.extend(checks.edges);
                    collected.unique.extend(checks.unique);
                    collected.numeric.extend(checks.numeric);
                }
            }
        }
        Ok(())
    }

    fn key_target(&self, existing: &Self, name: &Name) -> Result<KeyTarget> {
        let Name::Entity(id) = name else {
            return Ok(KeyTarget::Pending);
        };
        match self.targets.get(id).or_else(|| existing.targets.get(id)) {
            Some(ReferenceTarget::Entity(_)) => Ok(KeyTarget::Entity),
            Some(ReferenceTarget::Defined(_)) => {
                let value = self
                    .values
                    .get(id)
                    .or_else(|| existing.values.get(id))
                    .ok_or(Error::MissingDefinedValue(*id))?;
                Ok(KeyTarget::Value(
                    value
                        .domain
                        .equality_key(&value.parameter)?
                        .map(ValueKey::into_owned),
                ))
            }
            None => Ok(KeyTarget::Pending),
        }
    }

    fn validate_unique(
        &mut self,
        existing: &Self,
        checks: Vec<UniqueCheck>,
    ) -> Result<()> {
        for check in checks {
            if let Some(missing) =
                check.validate(|name| self.key_target(existing, name))?
            {
                self.pending_unique
                    .entry(missing)
                    .or_default()
                    .insert(check);
            }
        }
        Ok(())
    }

    fn numeric_reference<'a>(
        &'a self,
        existing: &'a Self,
        mut name: &'a Name,
        read: NumericRead,
    ) -> Result<NumericValue> {
        let mut visited = HashSet::new();
        loop {
            let Name::Entity(id) = name else {
                return Err(Error::PendingNumericReference(name.clone()));
            };
            if !visited.insert(*id) {
                return Err(Error::CyclicDefinedValue(*id));
            }
            match self.targets.get(id).or_else(|| existing.targets.get(id)) {
                None => {
                    return Err(Error::PendingNumericReference(name.clone()));
                }
                Some(ReferenceTarget::Entity(_)) => {
                    return Err(Error::NumericEvaluation(
                        "numeric observation of an entity identity",
                    ));
                }
                Some(ReferenceTarget::Defined(_)) => {}
            }
            let value = self
                .values
                .get(id)
                .or_else(|| existing.values.get(id))
                .ok_or(Error::MissingDefinedValue(*id))?;
            let mut parameter = &value.parameter;
            while let Parameter::Typed {
                parameter: inner, ..
            } = parameter
            {
                parameter = inner;
            }
            if let Parameter::Ref(next) = parameter {
                name = next;
            } else {
                return read.read(parameter);
            }
        }
    }

    fn validate_numeric(
        &mut self,
        existing: &Self,
        checks: Vec<DeferredNumericCheck>,
    ) -> Result<()> {
        for check in checks {
            if let Some(missing) = check.validate(&|name, read| {
                self.numeric_reference(existing, name, read)
            })? {
                self.pending_numeric
                    .entry(missing)
                    .or_default()
                    .insert(check);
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
            self.pending_unique.remove(&Name::Entity(*id));
            self.pending_numeric.remove(&Name::Entity(*id));
        }
        self.targets.extend(staged.targets);
        self.values.extend(staged.values);
        self.value_graph.extend(staged.value_graph);
        for (id, edges) in staged.pending {
            self.pending.entry(id).or_default().extend(edges);
        }
        self.external.extend(staged.external);
        for (name, checks) in staged.pending_unique {
            self.pending_unique.entry(name).or_default().extend(checks);
        }
        for (name, checks) in staged.pending_numeric {
            self.pending_numeric.entry(name).or_default().extend(checks);
        }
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
        if let Some((name, _)) = self.pending_numeric.first_key_value() {
            return Err(Error::PendingNumericReference(name.clone()));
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
