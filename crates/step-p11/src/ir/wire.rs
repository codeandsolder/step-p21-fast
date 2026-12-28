//! Legalized structural EXPRESS wire layouts, independent of domain checking.
use super::{Namespace, Scope, SemanticError, constraints::inheritance_edges};
use crate::ast::{AttributeDecl, Schema, SyntaxTree};
use std::collections::{HashMap, HashSet};

/// Structural schema projection. Only original explicit slots and inherited
/// wire order are needed for borrowed source inspection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WireIR {
    pub schemas: Vec<WireSchemaIR>,
}

/// One schema's independently compiled entity layouts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WireSchemaIR {
    pub name: String,
    pub entities: Vec<WireEntityIR>,
}

/// One entity declaration and its inherited explicit wire offsets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WireEntityIR {
    pub name: String,
    pub attributes: Vec<String>,
    pub attribute_count: usize,
    pub components: Vec<WireComponentIR>,
}

/// One component's location in a flat record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WireComponentIR {
    pub entity: String,
    pub offset: usize,
}

impl WireIR {
    /// Resolve entity names, inheritance and original explicit attributes.
    ///
    /// Derived expressions, attribute domains and subtype constraints do not
    /// change the authored wire slots. Full semantic compilation is a
    /// separate operation; this projection does not certify conformance.
    ///
    /// # Errors
    /// Rejects ambiguous declarations, invalid inheritance or unresolved
    /// redeclarations.
    pub fn from_syntax_tree(
        syntax: &SyntaxTree,
    ) -> Result<Self, SemanticError> {
        let namespace = Namespace::new(syntax)?;
        let _ = inheritance_edges(&namespace, syntax)?;
        let schemas = syntax
            .schemas
            .iter()
            .map(|schema| {
                let scope = Scope::root().schema(&schema.name);
                namespace.require_local_layout(&scope)?;
                let _ = namespace.attribute_layouts(&scope)?;
                WireSchemaIR::from_schema(schema)
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Self { schemas })
    }
}

impl WireSchemaIR {
    fn from_schema(schema: &Schema) -> Result<Self, SemanticError> {
        let declarations: HashMap<_, _> = schema
            .entities
            .iter()
            .map(|entity| (entity.name.as_str(), entity))
            .collect();
        let parents = schema
            .entities
            .iter()
            .map(|entity| {
                let parents = entity
                    .subtype_of
                    .iter()
                    .flat_map(|decl| &decl.entity_references)
                    .map(|name| {
                        declarations.get(name.as_str()).copied().ok_or_else(
                            || SemanticError::UnsupportedConstruct {
                                context: "wire layout",
                                detail: format!(
                                    "missing parent {name} of {}",
                                    entity.name
                                ),
                            },
                        )
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                Ok((entity.name.as_str(), parents))
            })
            .collect::<Result<HashMap<_, _>, SemanticError>>()?;
        let mut attributes = HashMap::with_capacity(schema.entities.len());
        for entity in &schema.entities {
            let mut seen = HashSet::new();
            let mut names = Vec::new();
            for attribute in entity.explicit_attributes() {
                let AttributeDecl::Reference(name) = &attribute.name else {
                    continue;
                };
                if !seen.insert(name.as_str()) {
                    return Err(SemanticError::UnsupportedConstruct {
                        context: "wire layout",
                        detail: format!(
                            "duplicate explicit attribute {}.{name}",
                            entity.name
                        ),
                    });
                }
                names.push(name.clone());
            }
            attributes.insert(entity.name.as_str(), names);
        }
        let mut entities = Vec::with_capacity(schema.entities.len());
        for entity in &schema.entities {
            let mut offset = 0;
            let components = step_p21::schema::ancestor_first(
                entity,
                |entity| entity.name.as_str(),
                |entity| {
                    parents
                        .get(entity.name.as_str())
                        .into_iter()
                        .flatten()
                        .copied()
                },
            )
            .map(|component| {
                let count = component.explicit_attributes().count();
                let start = offset;
                offset += count;
                WireComponentIR {
                    entity: component.name.to_ascii_uppercase(),
                    offset: start,
                }
            })
            .collect();
            let local =
                attributes.remove(entity.name.as_str()).ok_or_else(|| {
                    SemanticError::UnsupportedConstruct {
                        context: "wire layout",
                        detail: format!(
                            "missing explicit attributes for {}",
                            entity.name
                        ),
                    }
                })?;
            entities.push(WireEntityIR {
                name: entity.name.clone(),
                attributes: local,
                attribute_count: offset,
                components,
            });
        }
        entities
            .sort_unstable_by_key(|entity| entity.name.to_ascii_uppercase());
        Ok(Self {
            name: schema.name.clone(),
            entities,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wire_generation_rejects_an_incomplete_used_population() {
        let syntax = SyntaxTree::parse(
            "SCHEMA origin; ENTITY item; id : INTEGER; END_ENTITY; END_SCHEMA;
             SCHEMA consumer; USE FROM origin (item); END_SCHEMA;",
        )
        .unwrap();
        assert!(matches!(
            WireIR::from_syntax_tree(&syntax),
            Err(SemanticError::UnsupportedInterfacedLayout(_))
        ));
    }
}
