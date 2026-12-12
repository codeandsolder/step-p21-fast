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
        if names.is_empty() {
            return false;
        }
        match self {
            Self::Reference(name) => names.len() == 1 && names.contains(name),
            Self::OneOf(children) => {
                children.iter().any(|child| child.admits(names))
            }
            Self::And(children) | Self::AndOr(children) => {
                if let Some(result) = self.disjoint_admits(children, names) {
                    return result;
                }
                self.maximal_subsets(names)
                    .iter()
                    .any(|subset| subset == names)
            }
        }
    }

    // Independent factors can be tested independently. This also rejects
    // invalid wide products of ONEOFs without enumerating every combination.
    fn disjoint_admits(
        &self,
        children: &[Self],
        target: &Names,
    ) -> Option<bool> {
        let mut covered = Names::new();
        let mut selections = Vec::with_capacity(children.len());
        for child in children {
            let mut selected = Names::new();
            child.references_in(target, &mut selected);
            if !selected.is_disjoint(&covered) {
                return None;
            }
            covered.extend(selected.iter().copied());
            selections.push(selected);
        }
        Some(
            covered == *target
                && children.iter().zip(selections).all(|(child, selected)| {
                    if selected.is_empty() {
                        matches!(self, Self::AndOr(_))
                    } else {
                        child.admits(&selected)
                    }
                }),
        )
    }

    fn references_in(&self, target: &Names, found: &mut Names) {
        match self {
            Self::Reference(name) => {
                if target.contains(name) {
                    found.insert(*name);
                }
            }
            Self::And(children)
            | Self::AndOr(children)
            | Self::OneOf(children) => {
                for child in *children {
                    child.references_in(target, found);
                }
            }
        }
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
                        if subset == *target {
                            return vec![subset];
                        }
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
    #[test]
    fn wide_disjoint_oneof_products_are_checked_without_expansion() {
        const RULE: SubtypeConstraint = And(&[
            OneOf(&[Reference("A0"), Reference("B0")]),
            OneOf(&[Reference("A1"), Reference("B1")]),
            OneOf(&[Reference("A2"), Reference("B2")]),
            OneOf(&[Reference("A3"), Reference("B3")]),
            OneOf(&[Reference("A4"), Reference("B4")]),
            OneOf(&[Reference("A5"), Reference("B5")]),
            OneOf(&[Reference("A6"), Reference("B6")]),
            OneOf(&[Reference("A7"), Reference("B7")]),
            OneOf(&[Reference("A8"), Reference("B8")]),
            OneOf(&[Reference("A9"), Reference("B9")]),
            OneOf(&[Reference("A10"), Reference("B10")]),
            OneOf(&[Reference("A11"), Reference("B11")]),
            OneOf(&[Reference("A12"), Reference("B12")]),
            OneOf(&[Reference("A13"), Reference("B13")]),
            OneOf(&[Reference("A14"), Reference("B14")]),
            OneOf(&[Reference("A15"), Reference("B15")]),
            OneOf(&[Reference("A16"), Reference("B16")]),
            OneOf(&[Reference("A17"), Reference("B17")]),
            OneOf(&[Reference("A18"), Reference("B18")]),
            OneOf(&[Reference("A19"), Reference("B19")]),
            OneOf(&[Reference("A20"), Reference("B20")]),
            OneOf(&[Reference("A21"), Reference("B21")]),
            OneOf(&[Reference("A22"), Reference("B22")]),
            OneOf(&[Reference("A23"), Reference("B23")]),
            OneOf(&[Reference("A24"), Reference("B24")]),
            OneOf(&[Reference("A25"), Reference("B25")]),
            OneOf(&[Reference("A26"), Reference("B26")]),
            OneOf(&[Reference("A27"), Reference("B27")]),
            OneOf(&[Reference("A28"), Reference("B28")]),
            OneOf(&[Reference("A29"), Reference("B29")]),
            OneOf(&[Reference("A30"), Reference("B30")]),
            OneOf(&[Reference("A31"), Reference("B31")]),
            OneOf(&[Reference("A32"), Reference("B32")]),
            OneOf(&[Reference("A33"), Reference("B33")]),
            OneOf(&[Reference("A34"), Reference("B34")]),
            OneOf(&[Reference("A35"), Reference("B35")]),
            OneOf(&[Reference("A36"), Reference("B36")]),
            OneOf(&[Reference("A37"), Reference("B37")]),
            OneOf(&[Reference("A38"), Reference("B38")]),
            OneOf(&[Reference("A39"), Reference("B39")]),
            OneOf(&[Reference("A40"), Reference("B40")]),
            OneOf(&[Reference("A41"), Reference("B41")]),
            OneOf(&[Reference("A42"), Reference("B42")]),
            OneOf(&[Reference("A43"), Reference("B43")]),
            OneOf(&[Reference("A44"), Reference("B44")]),
            OneOf(&[Reference("A45"), Reference("B45")]),
            OneOf(&[Reference("A46"), Reference("B46")]),
            OneOf(&[Reference("A47"), Reference("B47")]),
        ]);
        let all: Names = [
            "A0", "B0", "A1", "B1", "A2", "B2", "A3", "B3", "A4", "B4", "A5",
            "B5", "A6", "B6", "A7", "B7", "A8", "B8", "A9", "B9", "A10", "B10",
            "A11", "B11", "A12", "B12", "A13", "B13", "A14", "B14", "A15",
            "B15", "A16", "B16", "A17", "B17", "A18", "B18", "A19", "B19",
            "A20", "B20", "A21", "B21", "A22", "B22", "A23", "B23", "A24",
            "B24", "A25", "B25", "A26", "B26", "A27", "B27", "A28", "B28",
            "A29", "B29", "A30", "B30", "A31", "B31", "A32", "B32", "A33",
            "B33", "A34", "B34", "A35", "B35", "A36", "B36", "A37", "B37",
            "A38", "B38", "A39", "B39", "A40", "B40", "A41", "B41", "A42",
            "B42", "A43", "B43", "A44", "B44", "A45", "B45", "A46", "B46",
            "A47", "B47",
        ]
        .into_iter()
        .collect();
        assert!(!RULE.admits(&all));
        let valid: Names = all
            .into_iter()
            .filter(|name| name.starts_with('A'))
            .collect();
        assert!(RULE.admits(&valid));
    }
}
