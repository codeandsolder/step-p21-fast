//! Match one actual subtype combination against the symbolic schema rule.
use std::collections::BTreeSet;

type Names = BTreeSet<&'static str>;

/// A symbolic EXPRESS subtype constraint over concrete declaration names.
#[derive(Debug, Clone, Copy)]
pub enum SubtypeConstraint {
    Reference(&'static str),
    And(&'static [Self]),
    AndOr(&'static [Self]),
    OneOf(&'static [Self]),
}

impl SubtypeConstraint {
    /// Does this expression admit exactly the requested set?
    #[must_use = "the result determines whether the instance is legal"]
    pub fn admits(&self, names: &BTreeSet<&'static str>) -> bool {
        !names.is_empty()
            && self
                .maximal_subsets(names)
                .iter()
                .any(|subset| subset == names)
    }

    // Only keep maximal achievable subsets of the target. At every ancestor
    // of the expression, a larger subset is at least as useful as a smaller
    // one: union is monotone and all subsets already lie inside the target.
    // In particular a wide disjoint ANDOR produces a single result rather
    // than expanding its powerset.
    fn maximal_subsets(&self, target: &Names) -> Vec<Names> {
        match self {
            Self::Reference(name) => {
                if target.contains(name) {
                    vec![Names::from([*name])]
                } else {
                    Vec::new()
                }
            }
            Self::OneOf(children) => {
                let mut result = Vec::new();
                for child in *children {
                    for subset in child.maximal_subsets(target) {
                        insert_maximal(&mut result, subset);
                    }
                }
                result
            }
            Self::And(children) | Self::AndOr(children) => {
                let required = matches!(self, Self::And(_));
                let mut result = vec![Names::new()];
                for child in *children {
                    let choices = child.maximal_subsets(target);
                    if choices.is_empty() {
                        if required {
                            return Vec::new();
                        }
                        continue;
                    }
                    let mut next = Vec::new();
                    for existing in &result {
                        for choice in &choices {
                            insert_maximal(
                                &mut next,
                                existing.union(choice).copied().collect(),
                            );
                        }
                    }
                    result = next;
                }
                result.retain(|subset| !subset.is_empty());
                result
            }
        }
    }
}

fn insert_maximal(sets: &mut Vec<Names>, candidate: Names) {
    if sets.iter().any(|existing| candidate.is_subset(existing)) {
        return;
    }
    sets.retain(|existing| !existing.is_subset(&candidate));
    sets.push(candidate);
}

#[cfg(test)]
mod tests {
    use super::*;
    use SubtypeConstraint::{And, AndOr, OneOf, Reference};

    #[test]
    fn overlapping_factors_match_exact_unions() {
        const RULE: SubtypeConstraint = And(&[
            OneOf(&[Reference("A"), Reference("B")]),
            OneOf(&[Reference("B"), Reference("C")]),
        ]);
        for (names, expected) in [
            (vec![], false),
            (vec!["A"], false),
            (vec!["B"], true),
            (vec!["C"], false),
            (vec!["A", "B"], true),
            (vec!["A", "C"], true),
            (vec!["B", "C"], true),
            (vec!["A", "B", "C"], false),
        ] {
            assert_eq!(RULE.admits(&names.into_iter().collect()), expected);
        }
    }

    #[test]
    fn andor_does_not_require_unselected_factors() {
        const RULE: SubtypeConstraint =
            AndOr(&[And(&[Reference("A"), Reference("B")]), Reference("C")]);
        assert!(RULE.admits(&Names::from(["C"])));
        assert!(RULE.admits(&Names::from(["A", "B", "C"])));
        assert!(!RULE.admits(&Names::from(["A", "C"])));
    }
}
