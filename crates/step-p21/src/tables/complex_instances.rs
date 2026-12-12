//! One canonical record per multi-leaf entity, with a lightweight leaf index.
use crate::{
    ast::SubSuperRecord,
    tables::{AttributeSlot, InstanceLayout, ReferenceTarget},
};
use std::collections::{HashMap, HashSet};

/// One storage slot selected by schema-aware external mapping.
#[derive(Debug, Clone, Copy)]
pub struct ComplexSlot {
    pub index: usize,
    pub name: &'static str,
}

/// Validated maximal leaf types, sorted by wire keyword.
#[derive(Debug)]
pub struct ComplexPlan {
    pub leaves: Vec<ComplexSlot>,
    pub mapping: InstanceLayout,
    pub target: ReferenceTarget,
}

/// Multi-leaf instance data is retained once, not copied into independent maps.
#[derive(Debug, Clone)]
pub struct ComplexInstance {
    record: SubSuperRecord,
    leaves: Vec<&'static str>,
    mapping: InstanceLayout,
}

impl PartialEq for ComplexInstance {
    fn eq(&self, other: &Self) -> bool {
        self.record == other.record && self.leaves == other.leaves
    }
}

impl ComplexInstance {
    #[must_use = "the borrowed record is the canonical entity representation"]
    pub const fn record(&self) -> &SubSuperRecord {
        &self.record
    }

    #[must_use = "the returned types identify the concrete entity facets"]
    pub fn leaves(&self) -> &[&'static str] {
        &self.leaves
    }

    #[must_use = "the returned slots describe which parameters are derived"]
    pub fn derived_slots(&self) -> &[AttributeSlot] {
        self.mapping.derived_slots()
    }

    #[must_use = "all leaf projections share the same effective mapping"]
    pub const fn mapping(&self) -> &InstanceLayout {
        &self.mapping
    }

    #[must_use = "the result determines whether this projection is available"]
    pub fn has_leaf(&self, name: &str) -> bool {
        self.leaves.contains(&name)
    }
}

/// Canonical store for instances with more than one maximal entity type.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ComplexInstances {
    instances: HashMap<u64, ComplexInstance>,
    by_leaf: HashMap<&'static str, HashSet<u64>>,
}

impl ComplexInstances {
    #[must_use = "the result provides the requested complex instance"]
    pub fn get(&self, id: u64) -> Option<&ComplexInstance> {
        self.instances.get(&id)
    }

    pub fn ids(&self) -> impl Iterator<Item = u64> + '_ {
        self.instances.keys().copied()
    }

    pub fn leaf_ids(&self, name: &str) -> impl Iterator<Item = u64> + '_ {
        self.by_leaf
            .get(name)
            .into_iter()
            .flat_map(|ids| ids.iter().copied())
    }

    /// Stage a new validated instance. Generated TableInit guarantees
    /// uniqueness across all existing and staged instances.
    #[doc(hidden)]
    pub fn insert(
        &mut self,
        id: u64,
        mut record: SubSuperRecord,
        plan: ComplexPlan,
    ) {
        record
            .0
            .sort_unstable_by(|left, right| left.name.cmp(&right.name));
        let leaves: Vec<_> =
            plan.leaves.into_iter().map(|slot| slot.name).collect();
        for &leaf in &leaves {
            self.by_leaf.entry(leaf).or_default().insert(id);
        }
        self.instances.insert(
            id,
            ComplexInstance {
                record,
                leaves,
                mapping: plan.mapping,
            },
        );
    }

    /// Commit a previously validated and disjoint staged section.
    #[doc(hidden)]
    pub fn extend(&mut self, staged: Self) {
        self.instances.extend(staged.instances);
        for (leaf, ids) in staged.by_leaf {
            self.by_leaf.entry(leaf).or_default().extend(ids);
        }
    }
}
