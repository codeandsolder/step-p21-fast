//! Resolve redeclarations to the original explicit wire slot. The Part 21
//! mapping always uses the original explicit declaration's type and position.
use super::{
    Constraints, Legalize, Namespace, Scope, SemanticError, TypeRef,
    entity::{AttributeRestriction, AttributeSlot, Entity},
};
use crate::ast::{self, AttributeDecl};
use std::collections::{BTreeSet, HashMap, HashSet};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) enum Origin {
    Explicit(AttributeSlot),
    Derived { entity: String, name: String },
    Inverse { entity: String, name: String },
}

#[derive(Debug, Clone, Default)]
pub(super) struct Visible {
    names: HashMap<String, HashSet<Origin>>,
    ancestors: HashSet<String>,
    declared: HashSet<Origin>,
    declared_names: HashMap<String, HashSet<Origin>>,
    derived: BTreeSet<AttributeSlot>,
    inherited_derived: BTreeSet<AttributeSlot>,
}

impl Visible {
    pub(super) fn contains(&self, name: &str) -> bool {
        self.names
            .get(name)
            .is_some_and(|origins| !origins.is_empty())
    }

    pub(super) fn origin(&self, name: &str) -> Option<Origin> {
        let origins = self.names.get(name)?;
        if origins.len() != 1 {
            return None;
        }
        origins.iter().next().cloned()
    }

    pub(super) fn declared_origins(
        &self,
        name: &str,
    ) -> impl Iterator<Item = &Origin> {
        self.declared_names.get(name).into_iter().flatten()
    }

    pub(super) fn declared_origin(&self, name: &str) -> Option<Origin> {
        let mut origins = self.declared_origins(name);
        let origin = origins.next()?;
        origins.next().is_none().then(|| origin.clone())
    }

    pub(super) fn has_group(&self, group: &str) -> bool {
        self.ancestors.contains(group)
    }

    fn inherit(&mut self, parent: &Self, name: &str) {
        self.inherited_derived.extend(
            parent
                .derived
                .iter()
                .chain(&parent.inherited_derived)
                .cloned(),
        );
        self.ancestors.insert(name.to_owned());
        self.ancestors.extend(parent.ancestors.iter().cloned());
        for (name, origins) in &parent.names {
            self.names
                .entry(name.clone())
                .or_default()
                .extend(origins.iter().cloned());
        }
    }

    fn declare(&mut self, name: &str, origin: Origin) {
        self.declared.insert(origin.clone());
        self.declared_names
            .entry(name.to_owned())
            .or_default()
            .insert(origin.clone());
        self.names
            .entry(name.to_owned())
            .or_default()
            .insert(origin);
    }

    fn redeclare(
        &mut self,
        entity: &str,
        decl: &AttributeDecl,
        kind: Kind,
        resolved: &HashMap<String, Self>,
    ) -> Result<(), SemanticError> {
        let AttributeDecl::Qualified {
            group,
            attribute,
            rename,
        } = decl
        else {
            return Ok(());
        };
        let invalid = || SemanticError::InvalidAttributeRedeclaration {
            entity: entity.to_owned(),
            group: group.clone(),
            attribute: attribute.clone(),
        };
        if !self.ancestors.contains(group) {
            return Err(invalid());
        }
        let group_layout = resolved.get(group).ok_or_else(invalid)?;
        let origin = group_layout
            .declared_origin(attribute)
            .ok_or_else(invalid)?;
        if !self.declared.insert(origin.clone()) {
            return Err(invalid());
        }
        let origin = &origin;
        self.declared_names
            .entry(attribute.clone())
            .or_default()
            .insert(origin.clone());
        match (kind, origin) {
            (Kind::Explicit, Origin::Explicit(slot))
                if !self.inherited_derived.contains(slot) => {}
            (Kind::Inverse, Origin::Inverse { .. })
            | (Kind::Derived, Origin::Derived { .. }) => {}
            (Kind::Derived, Origin::Explicit(slot)) => {
                self.derived.insert(slot.clone());
            }
            _ => return Err(invalid()),
        }
        // ISO 10303-11 9.2.3.4: RENAMED adds an identifier. The
        // original identifier remains visible and names the same attribute.
        if let Some(rename) = rename {
            if self.contains(rename) {
                return Err(invalid());
            }
            self.declare(rename, origin.clone());
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
enum Kind {
    Explicit,
    Derived,
    Inverse,
}

fn resolve(
    entity: &ast::Entity,
    resolved: &HashMap<String, Visible>,
) -> Result<Visible, SemanticError> {
    let mut visible = Visible::default();
    if let Some(parents) = &entity.subtype_of {
        for parent in &parents.entity_references {
            if let Some(parent_layout) = resolved.get(parent) {
                visible.inherit(parent_layout, parent);
            }
        }
    }
    let mut index = 0;
    for attr in &entity.attributes {
        if let AttributeDecl::Reference(name) = &attr.name {
            visible.declare(
                name,
                Origin::Explicit(AttributeSlot {
                    entity: entity.name.clone(),
                    index,
                }),
            );
            index += 1;
        } else {
            visible.redeclare(
                &entity.name,
                &attr.name,
                Kind::Explicit,
                resolved,
            )?;
        }
    }
    if let Some(derive) = &entity.derive_clause {
        for attr in &derive.attributes {
            if let AttributeDecl::Reference(name) = &attr.attr {
                visible.declare(
                    name,
                    Origin::Derived {
                        entity: entity.name.clone(),
                        name: name.clone(),
                    },
                );
            } else {
                visible.redeclare(
                    &entity.name,
                    &attr.attr,
                    Kind::Derived,
                    resolved,
                )?;
            }
        }
    }
    if let Some(inverse) = &entity.inverse_clause {
        for attr in &inverse.attributes {
            if let AttributeDecl::Reference(name) = &attr.name {
                visible.declare(
                    name,
                    Origin::Inverse {
                        entity: entity.name.clone(),
                        name: name.clone(),
                    },
                );
            } else {
                visible.redeclare(
                    &entity.name,
                    &attr.name,
                    Kind::Inverse,
                    resolved,
                )?;
            }
        }
    }
    Ok(visible)
}

fn has_redeclarations(entity: &ast::Entity) -> bool {
    const fn qualified(decl: &AttributeDecl) -> bool {
        matches!(decl, AttributeDecl::Qualified { .. })
    }
    entity.attributes.iter().any(|attr| qualified(&attr.name))
        || entity.derive_clause.as_ref().is_some_and(|clause| {
            clause.attributes.iter().any(|attr| qualified(&attr.attr))
        })
        || entity.inverse_clause.as_ref().is_some_and(|clause| {
            clause.attributes.iter().any(|attr| qualified(&attr.name))
        })
}

/// The inheritance graph has already been checked for cycles and missing
/// declarations. Visit parents before children, independent of source order.
pub(super) fn resolve_all(
    schema: &ast::Schema,
) -> Result<HashMap<String, Visible>, SemanticError> {
    // Kahn traversal gives a linear-time ordering even for reverse-declared
    // deep hierarchies. Names and ancestor visibility are computed once.
    let mut resolved = HashMap::with_capacity(schema.entities.len());
    let mut pending = HashMap::with_capacity(schema.entities.len());
    let mut children = HashMap::<&str, Vec<&ast::Entity>>::new();
    let mut ready = Vec::new();
    for entity in &schema.entities {
        let parents = entity
            .subtype_of
            .as_ref()
            .map_or(&[][..], |decl| decl.entity_references.as_slice());
        if parents.is_empty() {
            ready.push(entity);
        } else {
            pending.insert(entity.name.as_str(), parents.len());
            for parent in parents {
                children.entry(parent).or_default().push(entity);
            }
        }
    }
    while let Some(entity) = ready.pop() {
        let visible = resolve(entity, &resolved)?;
        resolved.insert(entity.name.clone(), visible);
        for child in children.remove(entity.name.as_str()).into_iter().flatten()
        {
            if let Some(count) = pending.get_mut(child.name.as_str()) {
                *count -= 1;
                if *count == 0 {
                    ready.push(child);
                }
            }
        }
    }
    if resolved.len() != schema.entities.len() {
        return Err(SemanticError::UnsupportedConstruct {
            context: "attribute mapping",
            detail: "unresolved inheritance graph".to_owned(),
        });
    }
    Ok(resolved)
}

/// Explicit redeclarations narrow the semantic domain, never the wire layout.
pub(super) fn restrictions(
    ns: &Namespace,
    ss: &Constraints,
    scope: &Scope,
    entity: &ast::Entity,
) -> Result<Vec<AttributeRestriction>, SemanticError> {
    let mut result = Vec::new();
    for attr in &entity.attributes {
        let AttributeDecl::Qualified {
            group, attribute, ..
        } = &attr.name
        else {
            continue;
        };
        let invalid = || SemanticError::InvalidAttributeRedeclaration {
            entity: entity.name.clone(),
            group: group.clone(),
            attribute: attribute.clone(),
        };
        let Some(Origin::Explicit(slot)) =
            ns.attribute_origin(scope, Some(group), attribute)?
        else {
            return Err(invalid());
        };
        let schema = scope.popped().ok_or_else(invalid)?;
        let (_, index) = ns.resolve_entity(&schema, &slot.entity)?;
        let super::Named::Entity(declaration) = ns.at(index)?.1 else {
            return Err(invalid());
        };
        let original = declaration
            .attributes
            .iter()
            .filter(|attr| matches!(attr.name, AttributeDecl::Reference(_)))
            .nth(slot.index)
            .ok_or_else(invalid)?;
        if attr.optional && !original.optional {
            return Err(invalid());
        }
        let original = TypeRef::legalize(
            ns,
            ss,
            &schema.entity(&slot.entity),
            &original.ty,
        )?;
        let narrowed = TypeRef::legalize(ns, ss, scope, &attr.ty)?;
        if !super::specialization::compatible(ns, ss, &original, &narrowed)? {
            return Err(invalid());
        }
        result.push(AttributeRestriction {
            slot,
            original,
            narrowed,
            optional: attr.optional,
        });
    }
    Ok(result)
}

pub(super) fn apply(
    ns: &Namespace,
    ss: &Constraints,
    scope: &Scope,
    schema: &ast::Schema,
    entities: &mut [Entity],
) -> Result<(), SemanticError> {
    if !schema.entities.iter().any(has_redeclarations) {
        return Ok(());
    }
    let resolved = ns.attribute_layouts(scope)?;
    validate_inherited_restrictions(ns, ss, resolved, entities)?;
    let mut derivable = HashSet::new();
    for entity in entities.iter_mut() {
        if let Some(visible) = resolved.get(&entity.name) {
            entity.derived_slots = visible.derived.iter().cloned().collect();
            derivable.extend(visible.derived.iter().cloned());
        }
    }
    for entity in entities {
        for (index, attr) in entity.attributes.iter_mut().enumerate() {
            attr.may_be_derived = derivable.contains(&AttributeSlot {
                entity: entity.name.clone(),
                index,
            });
        }
    }
    Ok(())
}

fn validate_inherited_restrictions(
    ns: &Namespace,
    ss: &Constraints,
    resolved: &HashMap<String, Visible>,
    entities: &[Entity],
) -> Result<(), SemanticError> {
    // Only entities declaring restrictions need comparison. Independent
    // sibling restrictions are intersected at runtime, never ordered.
    let restricted: Vec<_> = entities
        .iter()
        .filter(|entity| !entity.redeclarations.is_empty())
        .collect();
    for entity in &restricted {
        let Some(visible) = resolved.get(&entity.name) else {
            continue;
        };
        for ancestor in restricted
            .iter()
            .filter(|parent| visible.has_group(&parent.name))
        {
            for narrowed in &entity.redeclarations {
                for original in ancestor
                    .redeclarations
                    .iter()
                    .filter(|original| original.slot == narrowed.slot)
                {
                    if (narrowed.optional && !original.optional)
                        || !super::specialization::compatible(
                            ns,
                            ss,
                            &original.narrowed,
                            &narrowed.narrowed,
                        )?
                    {
                        return Err(
                            SemanticError::InvalidAttributeRedeclaration {
                                entity: entity.name.clone(),
                                group: ancestor.name.clone(),
                                attribute: format!(
                                    "{}[{}]",
                                    narrowed.slot.entity, narrowed.slot.index
                                ),
                            },
                        );
                    }
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use crate::{
        ast::SyntaxTree,
        ir::{IR, SemanticError},
    };

    #[test]
    fn redeclarations_require_a_declaring_group_and_a_fresh_alias() {
        for source in [
            r"SCHEMA s; ENTITY root; cap : INTEGER; END_ENTITY;
            ENTITY mid SUBTYPE OF (root); END_ENTITY;
            ENTITY leaf SUBTYPE OF (mid); SELF\mid.cap : INTEGER; END_ENTITY; END_SCHEMA;",
            r"SCHEMA s; ENTITY root; cap : INTEGER; n : INTEGER; END_ENTITY;
            ENTITY leaf SUBTYPE OF (root); SELF\root.cap RENAMED n : INTEGER; END_ENTITY; END_SCHEMA;",
        ] {
            let tree = SyntaxTree::parse(source).unwrap();
            assert!(matches!(
                IR::from_syntax_tree(&tree),
                Err(SemanticError::InvalidAttributeRedeclaration { .. })
            ));
        }
    }

    #[test]
    fn incompatible_or_widening_explicit_redeclarations_are_rejected() {
        for (original, narrowed) in [
            ("INTEGER", "STRING"),
            ("BOOLEAN", "LOGICAL"),
            ("STRING(2)", "STRING(3)"),
            ("BINARY(2) FIXED", "BINARY(2)"),
            ("SET [1:3] OF INTEGER", "SET [0:3] OF INTEGER"),
            ("LIST [1:3] OF UNIQUE INTEGER", "LIST [1:3] OF INTEGER"),
            ("ARRAY [1:3] OF INTEGER", "ARRAY [0:2] OF INTEGER"),
            ("LIST [1:3] OF INTEGER", "BAG [1:3] OF INTEGER"),
        ] {
            let source = format!(
                r"SCHEMA s; ENTITY root; data : {original}; END_ENTITY; ENTITY child SUBTYPE OF (root); SELF\root.data : {narrowed}; END_ENTITY; END_SCHEMA;"
            );
            let tree = SyntaxTree::parse(&source).unwrap();
            assert!(
                matches!(
                    IR::from_syntax_tree(&tree),
                    Err(SemanticError::InvalidAttributeRedeclaration { .. })
                ),
                "{original} -> {narrowed}"
            );
        }
        let source = r"SCHEMA s; ENTITY root; data : OPTIONAL STRING; END_ENTITY;
            ENTITY child SUBTYPE OF (root); SELF\root.data : STRING(2); END_ENTITY;
            ENTITY leaf SUBTYPE OF (child); SELF\root.data : OPTIONAL STRING(3); END_ENTITY; END_SCHEMA;";
        let tree = SyntaxTree::parse(source).unwrap();
        assert!(matches!(
            IR::from_syntax_tree(&tree),
            Err(SemanticError::InvalidAttributeRedeclaration { .. })
        ));
    }

    #[test]
    fn entity_select_redeclaration_must_contain_only_subtypes() {
        for (alternatives, valid) in [
            ("left, right", true),
            ("left, unrelated", false),
            ("left, count", false),
        ] {
            let source = format!(
                r"SCHEMA s;
                TYPE count = INTEGER; END_TYPE;
                ENTITY item; END_ENTITY;
                ENTITY left SUBTYPE OF (item); END_ENTITY;
                ENTITY right SUBTYPE OF (item); END_ENTITY;
                ENTITY unrelated; END_ENTITY;
                TYPE selected = SELECT ({alternatives}); END_TYPE;
                ENTITY collection; items : SET [1:?] OF item; END_ENTITY;
                ENTITY narrowed SUBTYPE OF (collection);
                    SELF\collection.items : SET [1:?] OF selected;
                END_ENTITY;
                END_SCHEMA;"
            );
            let tree = SyntaxTree::parse(&source).unwrap();
            assert_eq!(
                IR::from_syntax_tree(&tree).is_ok(),
                valid,
                "{alternatives}"
            );
        }
    }

    #[test]
    fn inherited_derived_attribute_cannot_become_explicit_again() {
        let source = r"SCHEMA s;
          ENTITY root; cap : INTEGER; END_ENTITY;
          ENTITY child SUBTYPE OF (root); DERIVE SELF\root.cap : INTEGER := 2; END_ENTITY;
          ENTITY leaf SUBTYPE OF (child); SELF\root.cap : INTEGER; END_ENTITY;
          END_SCHEMA;";
        let tree = SyntaxTree::parse(source).unwrap();
        assert!(matches!(
            IR::from_syntax_tree(&tree),
            Err(SemanticError::InvalidAttributeRedeclaration { .. })
        ));
    }
}
