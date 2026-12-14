//! Structural wire-layout dependencies, independent of population membership.
//!
//! The graph retains canonical declaration indices and distinguishes mandatory
//! layout edges from conditional SELECT alternatives. It is not a schema
//! population closure: subtype constraints, implicit algorithm dependencies,
//! and contextual SELECT extensions require additional analysis.

use super::{
    Constraints, Named, Namespace, Scope, ScopeType, SemanticError, Visibility,
};
use crate::ast::Type;
use std::collections::HashSet;

/// Role of a named declaration in an authored wire layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WireEdgeKind {
    Alias,
    AggregateElement,
    SelectAlternative,
    Supertype,
    Attribute,
}

impl WireEdgeKind {
    /// Whether following this edge is required for the authored layout.
    #[must_use = "conditional choices must not become required layout dependencies"]
    pub const fn required(self) -> bool {
        !matches!(self, Self::SelectAlternative)
    }
}

/// A dependency resolved in the declaring schema, not the consuming schema.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WireEdge {
    pub target: usize,
    pub kind: WireEdgeKind,
    pub visibility: Visibility,
}

/// An authored name visible in the queried schema.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WireRoot<'st> {
    pub name: &'st str,
    pub target: usize,
    pub visibility: Visibility,
}

/// A possible selection requiring population-aware domain analysis.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WireChoice {
    pub source: usize,
    pub edge: WireEdge,
}

/// Structural closure of the schema's explicitly visible data declarations.
///
/// This is a layout plan, not an instantiability or conformance judgment.
/// In particular, conditional SELECT edges are retained without admitting
/// their target declarations into the required closure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WirePlan<'st> {
    pub roots: Vec<WireRoot<'st>>,
    pub required: Vec<usize>,
    pub choices: Vec<WireChoice>,
}

pub(super) fn plan<'st>(
    ns: &Namespace<'st>,
    roots: Vec<WireRoot<'st>>,
) -> Result<WirePlan<'st>, SemanticError> {
    let mut pending = roots
        .iter()
        .rev()
        .map(|root| root.target)
        .collect::<Vec<_>>();
    let mut seen = HashSet::new();
    let mut required = Vec::new();
    let mut choices = Vec::new();
    while let Some(index) = pending.pop() {
        if !seen.insert(index) {
            continue;
        }
        required.push(index);
        let edges = ns.wire_dependencies(index)?;
        for edge in edges {
            if !edge.kind.required() {
                choices.push(WireChoice {
                    source: index,
                    edge: *edge,
                });
            }
        }
        pending.extend(
            edges
                .iter()
                .rev()
                .filter(|edge| edge.kind.required())
                .map(|edge| edge.target),
        );
    }
    Ok(WirePlan {
        roots,
        required,
        choices,
    })
}

fn local_target(
    ns: &Namespace<'_>,
    edge: WireEdge,
) -> Result<usize, SemanticError> {
    if edge.visibility != Visibility::Local {
        return Err(SemanticError::UnsupportedInterfacedLayout(
            ns.at(edge.target)?.0.clone(),
        ));
    }
    Ok(edge.target)
}

fn edge(
    ns: &Namespace<'_>,
    scope: &Scope,
    name: &str,
    kind: WireEdgeKind,
) -> Result<WireEdge, SemanticError> {
    let symbol = ns.resolve_named_symbol(scope, name)?;
    if kind == WireEdgeKind::Supertype && symbol.path.ty != ScopeType::Entity {
        return Err(SemanticError::ExpectedEntity(symbol.path));
    }
    Ok(WireEdge {
        target: symbol.index,
        kind,
        visibility: symbol.visibility,
    })
}

fn type_edges(
    ns: &Namespace<'_>,
    scope: &Scope,
    mut ty: &Type,
    kind: WireEdgeKind,
    edges: &mut Vec<WireEdge>,
) -> Result<(), SemanticError> {
    // All aggregate shapes have one element domain. A nested aggregate is
    // therefore a path, not a branching graph, until a named type is reached.
    loop {
        match ty {
            Type::Named(name) => {
                edges.push(edge(ns, scope, name, kind)?);
                return Ok(());
            }
            Type::Select { types, .. } => {
                for name in types {
                    edges.push(edge(
                        ns,
                        scope,
                        name,
                        WireEdgeKind::SelectAlternative,
                    )?);
                }
                return Ok(());
            }
            Type::Set { base, .. }
            | Type::Bag { base, .. }
            | Type::List { base, .. }
            | Type::Array { base, .. }
            | Type::Aggregate { base, .. } => ty = base,
            _ => return Ok(()),
        }
    }
}

pub(super) fn declaration_edges(
    ns: &Namespace<'_>,
    index: usize,
) -> Result<Vec<WireEdge>, SemanticError> {
    let (path, declaration) = ns.at(index)?;
    let mut edges = Vec::new();
    match declaration {
        Named::Type(declaration) => {
            let ty = &declaration.underlying_type;
            let kind = if matches!(ty, Type::Named(_)) {
                WireEdgeKind::Alias
            } else {
                WireEdgeKind::AggregateElement
            };
            type_edges(ns, &path.scope, ty, kind, &mut edges)?;
        }
        Named::Entity(entity) => {
            if let Some(subtype) = &entity.subtype_of {
                for name in &subtype.entity_references {
                    edges.push(edge(
                        ns,
                        &path.scope,
                        name,
                        WireEdgeKind::Supertype,
                    )?);
                }
            }
            for attribute in &entity.attributes {
                type_edges(
                    ns,
                    &path.scope,
                    &attribute.ty,
                    WireEdgeKind::Attribute,
                    &mut edges,
                )?;
            }
        }
        _ => return Err(SemanticError::ExpectedNamedType(path.clone())),
    }
    Ok(edges)
}

#[derive(Clone, Copy)]
pub(super) enum AliasMode {
    Preserve,
    Expand,
}

/// Resolve the underlying representation of a named alias chain. An entity
/// ends the chain without a type expression. Aggregate/SELECT boundaries
/// are not followed.
pub(super) fn alias_terminal<'st>(
    ns: &Namespace<'st>,
    scope: &Scope,
    ty: &'st Type,
) -> Result<Option<&'st Type>, SemanticError> {
    let Type::Named(name) = ty else {
        return Ok(Some(ty));
    };
    let mut index = ns.resolve_named_symbol(scope, name)?.index;
    let mut seen = HashSet::new();
    loop {
        let (path, declaration) = ns.at(index)?;
        let Named::Type(declaration) = declaration else {
            return Ok(None);
        };
        let ty = &declaration.underlying_type;
        if !matches!(ty, Type::Named(_)) {
            return Ok(Some(ty));
        }
        if !seen.insert(index) {
            return Err(SemanticError::CyclicTypeAlias(path.clone()));
        }
        let [edge] = ns.wire_dependencies(index)? else {
            return Err(SemanticError::InvalidPath(path.clone()));
        };
        index = edge.target;
    }
}

/// Traverse SELECT alternatives using declaration identity and source order.
/// Direct SELECT declarations are transparent; defined aliases may be
/// terminal wire identities or expanded for entity navigation.
pub(super) fn choices(
    ns: &Namespace<'_>,
    scope: &Scope,
    names: &[String],
    aliases: AliasMode,
    subtypes: Option<&Constraints>,
) -> Result<Vec<usize>, SemanticError> {
    let mut pending = names
        .iter()
        .rev()
        .map(|name| ns.resolve(scope, name).map(|(_, index)| index))
        .collect::<Result<Vec<_>, _>>()?;
    let mut seen = HashSet::new();
    let mut leaves = Vec::new();
    while let Some(index) = pending.pop() {
        if !seen.insert(index) {
            continue;
        }
        let (path, declaration) = ns.at(index)?;
        match declaration {
            Named::Type(declaration) => {
                let expand =
                    matches!(declaration.underlying_type, Type::Select { .. })
                        || (matches!(aliases, AliasMode::Expand)
                            && matches!(
                                declaration.underlying_type,
                                Type::Named(_)
                            ));
                if expand {
                    for edge in ns.wire_dependencies(index)?.iter().rev() {
                        // Until contextual codegen exists, foreign type
                        // references still require a diagnostic.
                        pending.push(local_target(ns, *edge)?);
                    }
                } else {
                    leaves.push(index);
                }
            }
            Named::Entity(_) => {
                leaves.push(index);
                if let Some(constraints) = subtypes {
                    for subtype in
                        constraints.direct_subtypes(path).iter().rev()
                    {
                        pending.push(ns.get(subtype)?.1);
                    }
                }
            }
            _ => return Err(SemanticError::ExpectedNamedType(path.clone())),
        }
    }
    Ok(leaves)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ast::SyntaxTree, ir::Path};

    #[test]
    fn layout_edges_preserve_lexical_identity_and_conditional_choices() {
        let tree = SyntaxTree::parse(r"
            SCHEMA consumer;
                USE FROM source (item_type AS foreign_item, choice_type);
                TYPE item_type = REAL; END_TYPE;
                TYPE wrapper = LIST [0:?] OF LIST [1:?] OF foreign_item; END_TYPE;
                ENTITY child SUBTYPE OF (base);
                    payload : wrapper;
                    choice : choice_type;
                END_ENTITY;
                ENTITY base; END_ENTITY;
            END_SCHEMA;
            SCHEMA source;
                TYPE item_type = hidden_scalar; END_TYPE;
                TYPE hidden_scalar = INTEGER; END_TYPE;
                TYPE choice_type = SELECT (item_type, remote_entity); END_TYPE;
                ENTITY remote_entity; END_ENTITY;
                ENTITY unrelated SUBTYPE OF (remote_entity); END_ENTITY;
            END_SCHEMA;
        ").unwrap();
        let ns = Namespace::new(&tree).unwrap();
        let root = Scope::root();
        let consumer = root.schema("consumer");
        let source = root.schema("source");
        let wrapper = ns.resolve_symbol(&consumer, "wrapper").unwrap();
        let foreign = ns.resolve_symbol(&source, "item_type").unwrap();
        let local = ns.resolve_symbol(&consumer, "item_type").unwrap();
        let choice = ns.resolve_symbol(&consumer, "choice_type").unwrap();
        let child = ns.resolve_symbol(&consumer, "child").unwrap();
        let remote = ns.resolve_symbol(&source, "remote_entity").unwrap();
        assert_ne!(foreign.index, local.index);
        assert_eq!(
            ns.wire_dependencies(wrapper.index).unwrap(),
            [WireEdge {
                target: foreign.index,
                kind: WireEdgeKind::AggregateElement,
                visibility: Visibility::Used
            }]
        );
        assert_eq!(
            ns.wire_dependencies(choice.index).unwrap(),
            [
                WireEdge {
                    target: foreign.index,
                    kind: WireEdgeKind::SelectAlternative,
                    visibility: Visibility::Local
                },
                WireEdge {
                    target: remote.index,
                    kind: WireEdgeKind::SelectAlternative,
                    visibility: Visibility::Local
                },
            ]
        );
        let edges = ns.wire_dependencies(child.index).unwrap();
        assert_eq!(edges.len(), 3);
        assert_eq!(
            ns.at(edges[0].target).unwrap().0,
            Path::entity(&consumer, "base")
        );
        assert_eq!(edges[0].kind, WireEdgeKind::Supertype);
        assert_eq!(edges[1].target, wrapper.index);
        assert_eq!(edges[1].kind, WireEdgeKind::Attribute);
        assert_eq!(edges[2].target, choice.index);
        assert_eq!(edges[2].visibility, Visibility::Used);
        assert!(ns.resolve_symbol(&consumer, "remote_entity").is_err());
        let plan = ns.wire_plan(&consumer).unwrap();
        assert!(plan.roots.iter().any(|root| root.name == "foreign_item"
            && root.target == foreign.index
            && root.visibility == Visibility::Used));
        assert!(plan.required.contains(&foreign.index));
        assert!(plan.required.contains(&local.index));
        let hidden = ns.resolve_symbol(&source, "hidden_scalar").unwrap();
        assert!(plan.required.contains(&hidden.index));
        assert!(ns.resolve_symbol(&consumer, "hidden_scalar").is_err());
        assert!(!plan.roots.iter().any(|root| root.target == hidden.index));
        assert!(!plan.required.contains(&remote.index));
        assert!(
            plan.choices
                .iter()
                .any(|choice_edge| choice_edge.source == choice.index
                    && choice_edge.edge.target == remote.index)
        );
        assert!(
            ns.wire_plan(&source)
                .unwrap()
                .required
                .contains(&remote.index)
        );
    }
}
