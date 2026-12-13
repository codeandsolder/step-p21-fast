//! Schema-independent access to authored Part 21 DATA-section records.
//!
//! These helpers operate on a single section's local numeric entity IDs.
//! Named and value references are available through the general visitors;
//! external reference resolution and EXPRESS validation are separate concerns.

use crate::ast::{EntityInstance, Name, Parameter, Record};
use std::collections::{HashMap, HashSet};

/// Index entity IDs by original ordinal. For duplicate IDs this tolerant
/// index retains the last occurrence, as required by some CAD repair callers.
#[must_use = "the index is needed to locate authored records"]
pub fn build_index(entities: &[EntityInstance]) -> HashMap<u64, usize> {
    entities
        .iter()
        .enumerate()
        .map(|(index, entity)| (entity_id(entity), index))
        .collect()
}

/// Return a simple record without flattening a complex instance.
#[must_use = "the record is returned for inspection"]
pub const fn simple_record(entity: &EntityInstance) -> Option<&Record> {
    match entity {
        EntityInstance::Simple { record, .. } => Some(record),
        EntityInstance::Complex { .. } => None,
    }
}

/// Mutably borrow a simple record without flattening a complex instance.
#[must_use = "the record is returned for editing"]
pub const fn simple_record_mut(
    entity: &mut EntityInstance,
) -> Option<&mut Record> {
    match entity {
        EntityInstance::Simple { record, .. } => Some(record),
        EntityInstance::Complex { .. } => None,
    }
}

/// Return all authored components, including the single record of a simple
/// instance.
#[must_use = "the record slice is returned for inspection"]
pub fn records(entity: &EntityInstance) -> &[Record] {
    match entity {
        EntityInstance::Simple { record, .. } => std::slice::from_ref(record),
        EntityInstance::Complex { subsuper, .. } => &subsuper.0,
    }
}

/// Mutably borrow all authored components without constructing a new record
/// list.
#[must_use = "the record slice is returned for editing"]
pub fn records_mut(entity: &mut EntityInstance) -> &mut [Record] {
    match entity {
        EntityInstance::Simple { record, .. } => std::slice::from_mut(record),
        EntityInstance::Complex { subsuper, .. } => &mut subsuper.0,
    }
}

/// Find an authored component by its exact wire keyword.
#[must_use = "the matching record is returned for inspection"]
pub fn record_named<'a>(
    entity: &'a EntityInstance,
    name: &str,
) -> Option<&'a Record> {
    records(entity).iter().find(|record| record.name == name)
}

/// Return the authored numeric entity ID.
#[must_use = "the ID identifies the authored entity"]
pub const fn entity_id(entity: &EntityInstance) -> u64 {
    match entity {
        EntityInstance::Simple { id, .. }
        | EntityInstance::Complex { id, .. } => *id,
    }
}

/// Read a local numeric entity reference without coercing other reference
/// kinds.
#[must_use = "the ID identifies the referenced entity"]
pub const fn entity_ref_value(parameter: &Parameter) -> Option<u64> {
    match parameter {
        Parameter::Ref(Name::Entity(id)) => Some(*id),
        _ => None,
    }
}

/// Visit all references in parameter order, including nested typed values
/// and aggregates. Repeated occurrences and non-entity names are preserved.
pub fn visit_parameter_refs<'a>(
    parameter: &'a Parameter,
    visit: &mut impl FnMut(&'a Name),
) {
    match parameter {
        Parameter::Ref(name) => visit(name),
        Parameter::List(values) => {
            for value in values {
                visit_parameter_refs(value, visit);
            }
        }
        Parameter::Typed { parameter, .. } => {
            visit_parameter_refs(parameter, visit);
        }
        _ => {}
    }
}

/// Mutably visit all reference occurrences in authored order.
pub fn visit_parameter_refs_mut(
    parameter: &mut Parameter,
    visit: &mut impl FnMut(&mut Name),
) {
    match parameter {
        Parameter::Ref(name) => visit(name),
        Parameter::List(values) => {
            for value in values {
                visit_parameter_refs_mut(value, visit);
            }
        }
        Parameter::Typed { parameter, .. } => {
            visit_parameter_refs_mut(parameter, visit);
        }
        _ => {}
    }
}

/// Visit local numeric entity references in a parameter.
pub fn visit_parameter_entity_refs(
    parameter: &Parameter,
    visit: &mut impl FnMut(u64),
) {
    visit_parameter_refs(parameter, &mut |name| {
        if let Name::Entity(id) = name {
            visit(*id);
        }
    });
}

/// Visit all references of a simple or complex instance in authored order.
pub fn visit_refs<'a>(
    entity: &'a EntityInstance,
    visit: &mut impl FnMut(&'a Name),
) {
    for record in records(entity) {
        visit_parameter_refs(&record.parameter, visit);
    }
}

/// Visit local numeric entity references of a simple or complex instance.
pub fn visit_entity_refs(entity: &EntityInstance, visit: &mut impl FnMut(u64)) {
    for record in records(entity) {
        visit_parameter_entity_refs(&record.parameter, visit);
    }
}

/// Mutably visit every reference in a simple or complex instance.
pub fn visit_refs_mut(
    entity: &mut EntityInstance,
    visit: &mut impl FnMut(&mut Name),
) {
    for record in records_mut(entity) {
        visit_parameter_refs_mut(&mut record.parameter, visit);
    }
}

/// Rewrite numeric entity references using one simultaneous alias substitution.
/// Value references and constant names are deliberately unaffected.
pub fn rewrite_entity_refs(
    entity: &mut EntityInstance,
    aliases: &HashMap<u64, u64, impl std::hash::BuildHasher>,
) {
    visit_refs_mut(entity, &mut |name| {
        if let Name::Entity(id) = name
            && let Some(&replacement) = aliases.get(id)
        {
            *id = replacement;
        }
    });
}

/// Immutable STEP entity-reference snapshot.
///
/// `forward` preserves reference occurrence order. `inbound` represents unique
/// parent entities, so repeated references from one parent do not masquerade as
/// multiple parents. Build both directions in one entity traversal when a pass
/// needs reachability or garbage-collection information.
#[derive(Debug, Default)]
pub struct ReferenceGraph {
    forward: HashMap<u64, Vec<u64>>,
    inbound: HashMap<u64, Vec<u64>>,
}

impl ReferenceGraph {
    /// Build a local reference graph without resolving or copying target
    /// records. For malformed duplicate IDs, preserve every authored dependency
    /// rather than silently dropping edges from the earlier record.
    #[must_use = "the graph is needed for subsequent reference queries"]
    pub fn new(entities: &[EntityInstance]) -> Self {
        let mut forward: HashMap<u64, Vec<u64>> =
            HashMap::with_capacity(entities.len());
        let mut inbound: HashMap<u64, Vec<u64>> =
            HashMap::with_capacity(entities.len());
        for entity in entities {
            let parent = entity_id(entity);
            let mut children = Vec::new();
            visit_entity_refs(entity, &mut |child| children.push(child));
            if children.is_empty() {
                continue;
            }
            let entry = forward.entry(parent);
            let repeated_parent = matches!(
                &entry,
                std::collections::hash_map::Entry::Occupied(_)
            );
            for &child in &children {
                let parents = inbound.entry(child).or_default();
                if parents.last().copied() != Some(parent)
                    && !(repeated_parent && parents.contains(&parent))
                {
                    parents.push(parent);
                }
            }
            match entry {
                std::collections::hash_map::Entry::Vacant(slot) => {
                    slot.insert(children);
                }
                std::collections::hash_map::Entry::Occupied(mut slot) => {
                    slot.get_mut().extend(children);
                }
            }
        }
        Self { forward, inbound }
    }

    /// All outgoing references, in occurrence order.
    #[must_use = "the slice contains the outgoing dependencies"]
    pub fn refs(&self, id: u64) -> &[u64] {
        self.forward.get(&id).map_or(&[], Vec::as_slice)
    }

    /// Distinct parent IDs for every referenced target.
    #[must_use = "the map contains the reverse dependencies"]
    pub const fn inbound(&self) -> &HashMap<u64, Vec<u64>> {
        &self.inbound
    }

    /// Every reference to this entity must occur exactly once, in the
    /// designated parameter of an allowed simple parent record.
    #[must_use = "the result describes the reference graph"]
    pub fn references_only_in_slot(
        &self,
        id: u64,
        entities: &[EntityInstance],
        index: &HashMap<u64, usize>,
        parent_names: &[&str],
        slot: usize,
    ) -> bool {
        self.references_only_in_slots(id, entities, index, |name| {
            parent_names.contains(&name).then_some(slot)
        })
    }

    /// The permitted slot can depend on the consuming STEP record type.
    #[must_use = "the result describes the reference graph"]
    pub fn references_only_in_slots(
        &self,
        id: u64,
        entities: &[EntityInstance],
        index: &HashMap<u64, usize>,
        slot_for_name: impl Fn(&str) -> Option<usize>,
    ) -> bool {
        self.inbound.get(&id).is_some_and(|parents| {
            !parents.is_empty()
                && parents.iter().all(|parent| {
                    let Some(entity) = index
                        .get(parent)
                        .and_then(|&position| entities.get(position))
                        .filter(|entity| entity_id(entity) == *parent)
                    else {
                        return false;
                    };
                    let Some(record) = simple_record(entity) else {
                        return false;
                    };
                    let Parameter::List(params) = &record.parameter else {
                        return false;
                    };
                    let Some(slot) = slot_for_name(&record.name) else {
                        return false;
                    };
                    if params.get(slot).and_then(entity_ref_value) != Some(id) {
                        return false;
                    }
                    self.refs(*parent)
                        .iter()
                        .filter(|&&child| child == id)
                        .count()
                        == 1
                })
        })
    }

    /// Reachable present IDs, including the supplied roots.
    #[must_use = "the result describes the reference graph"]
    pub fn descendant_closure(
        &self,
        present: &HashMap<u64, usize>,
        roots: &HashSet<u64>,
    ) -> HashSet<u64> {
        let mut descendants = HashSet::with_capacity(roots.len());
        let mut stack = roots.iter().copied().collect::<Vec<_>>();
        while let Some(id) = stack.pop() {
            if !present.contains_key(&id) || !descendants.insert(id) {
                continue;
            }
            stack.extend(self.refs(id).iter().copied().filter(|child| {
                present.contains_key(child) && !descendants.contains(child)
            }));
        }
        descendants
    }

    /// Collect only explicitly eligible candidates, starting from roots that
    /// the caller has already detached by rewriting references. A candidate
    /// is deleted when its last live parent disappears. Cycles survive unless
    /// the caller has explicitly detached a root that breaks the cycle.
    ///
    /// The worklist visits each dead parent once. Repeated occurrences of the
    /// same child in one parent count as a single reference, just as inbound
    /// does; shared descendants remain live until every parent is dead.
    #[must_use = "the result describes the reference graph"]
    pub fn collect_detached_candidates(
        &self,
        candidates: &HashSet<u64>,
        delete: HashSet<u64>,
    ) -> HashSet<u64> {
        self.collect_detached_with_roots(candidates, delete, |_| true)
    }

    /// Remove candidate descendants only from designated roots. An unrelated
    /// orphan inside the candidate set is not itself a deletion root.
    #[must_use = "the result describes the reference graph"]
    pub fn collect_detached_from_roots(
        &self,
        candidates: &HashSet<u64>,
        roots: &HashSet<u64>,
    ) -> HashSet<u64> {
        self.collect_detached_with_roots(candidates, HashSet::new(), |id| {
            roots.contains(&id)
        })
    }

    fn collect_detached_with_roots(
        &self,
        candidates: &HashSet<u64>,
        mut delete: HashSet<u64>,
        root_eligible: impl Fn(u64) -> bool,
    ) -> HashSet<u64> {
        let mut live_parent_counts = HashMap::with_capacity(candidates.len());
        let mut ready = Vec::new();
        for &id in candidates {
            if delete.contains(&id) {
                continue;
            }
            let parents = self.inbound.get(&id).map_or(&[][..], Vec::as_slice);
            // Only seed an unreferenced entity if its root eligibility is
            // established. A nonroot with parents is still eligible after
            // its last parent is deleted (including predeleted roots).
            if parents.is_empty() && !root_eligible(id) {
                continue;
            }
            let count = parents
                .iter()
                .filter(|parent| !delete.contains(parent))
                .count();
            live_parent_counts.insert(id, count);
            if count == 0 {
                ready.push(id);
            }
        }

        let mut visited_children = HashSet::new();
        while let Some(id) = ready.pop() {
            live_parent_counts.remove(&id);
            delete.insert(id);
            visited_children.clear();
            for &child in self.refs(id) {
                if let Some(count) = live_parent_counts.get_mut(&child)
                    && visited_children.insert(child)
                {
                    *count -= 1;
                    if *count == 0 {
                        ready.push(child);
                    }
                }
            }
        }
        debug_assert!(self.forward.iter().all(|(id, children)| {
            delete.contains(id)
                || children.iter().all(|child| !delete.contains(child))
        }));
        delete
    }

    /// Collect descendants after callers have already decided that `delete`
    /// roots are being removed. Shared descendants survive while any live
    /// parent remains.
    #[must_use = "the result describes the reference graph"]
    pub fn detached_descendant_closure(
        &self,
        present: &HashMap<u64, usize>,
        roots: &HashSet<u64>,
        delete: HashSet<u64>,
    ) -> HashSet<u64> {
        let candidates = self.descendant_closure(present, roots);
        self.collect_detached_candidates(&candidates, delete)
    }

    /// Collect roots and descendants only when they are genuinely detached from
    /// the surviving graph. This is the safe variant for speculative cleanup.
    #[must_use = "the result describes the reference graph"]
    pub fn prunable_descendant_closure(
        &self,
        present: &HashMap<u64, usize>,
        roots: &HashSet<u64>,
    ) -> HashSet<u64> {
        let candidates = self.descendant_closure(present, roots);
        self.collect_detached_candidates(&candidates, HashSet::new())
    }
}
