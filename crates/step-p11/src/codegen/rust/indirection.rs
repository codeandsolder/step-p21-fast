//! Break by-value Rust layout cycles without boxing ordinary acyclic fields.
//!
//! Inheritance embeds concrete parents; aggregate and polymorphic enum
//! alternatives already have indirection. Only reference fields inside a
//! strongly connected component of the remaining layout graph need boxing.
use crate::ir::{Schema, TypeDecl, TypeRef};
use std::collections::HashMap;

pub(super) struct Indirection<'a> {
    ids: HashMap<&'a str, usize>,
    components: Vec<usize>,
}

impl<'a> Indirection<'a> {
    pub(super) fn new(schema: &'a Schema) -> Self {
        let ids: HashMap<_, _> = schema
            .entities
            .iter()
            .map(|entity| entity.name.as_str())
            .chain(schema.types.iter().map(TypeDecl::id))
            .enumerate()
            .map(|(index, name)| (name, index))
            .collect();
        let mut edges = vec![Vec::new(); ids.len()];
        for entity in &schema.entities {
            let from = ids[entity.name.as_str()];
            for parent in &entity.supertypes {
                if let TypeRef::Entity { name, .. } = parent
                    && let Some(&to) = ids.get(name.as_str())
                {
                    edges[from].push(to);
                }
            }
            for attribute in &entity.attributes {
                if let Some(to) = direct_target(&ids, &attribute.ty) {
                    edges[from].push(to);
                }
            }
        }
        for ty in &schema.types {
            if let TypeDecl::Rename(rename) = ty
                && let Some(to) = direct_target(&ids, &rename.ty)
            {
                edges[ids[ty.id()]].push(to);
            }
        }
        let components = strongly_connected(&edges);
        Self { ids, components }
    }

    pub(super) fn box_reference(&self, owner: &str, ty: &TypeRef) -> bool {
        self.ids
            .get(owner)
            .zip(direct_target(&self.ids, ty))
            .is_some_and(|(&from, to)| {
                self.components[from] == self.components[to]
            })
    }
}

fn direct_target(ids: &HashMap<&str, usize>, ty: &TypeRef) -> Option<usize> {
    match ty {
        TypeRef::Named { name, .. }
        | TypeRef::Entity {
            name,
            is_supertype: false,
            ..
        } => ids.get(name.as_str()).copied(),
        _ => None,
    }
}

/// Iterative Kosaraju traversal: schema size, not Rust stack depth, limits
/// the number of declarations that can participate in a layout cycle.
fn strongly_connected(edges: &[Vec<usize>]) -> Vec<usize> {
    let mut reversed = vec![Vec::new(); edges.len()];
    for (from, targets) in edges.iter().enumerate() {
        for &to in targets {
            reversed[to].push(from);
        }
    }
    let mut seen = vec![false; edges.len()];
    let mut order = Vec::with_capacity(edges.len());
    for root in 0..edges.len() {
        if seen[root] {
            continue;
        }
        let mut pending = vec![(root, false)];
        while let Some((node, finished)) = pending.pop() {
            if finished {
                order.push(node);
            } else if !std::mem::replace(&mut seen[node], true) {
                pending.push((node, true));
                pending.extend(
                    edges[node].iter().rev().map(|&child| (child, false)),
                );
            }
        }
    }
    let mut components = vec![usize::MAX; edges.len()];
    for root in order.into_iter().rev() {
        if components[root] != usize::MAX {
            continue;
        }
        let mut pending = vec![root];
        while let Some(node) = pending.pop() {
            if components[node] == usize::MAX {
                components[node] = root;
                pending.extend(&reversed[node]);
            }
        }
    }
    components
}
