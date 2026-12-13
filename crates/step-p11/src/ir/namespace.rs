use super::{
    SemanticError,
    attribute_mapping::{self, Origin, Visible},
    scope::{Path, Scope, ScopeType},
};
use crate::ast::{self, SyntaxTree};

use std::{collections::HashMap, sync::OnceLock};

/// Named AST portion of corresponding [Path]
#[derive(Debug, Clone, Copy)] // Copy since this is actually immutable reference
pub enum Named<'st> {
    Type(&'st ast::TypeDecl),
    Entity(&'st ast::Entity),
}

/// Namespace of loaded EXPRESS schema
///
/// This struct will be constructed at the first time of IR creation,
/// and is responsible for
///
/// - Resolving name in each [Scope] into [Path]
/// - Get a reference to AST portion corresponding to [Path]
#[derive(Debug, Clone)]
pub struct Namespace<'st> {
    names: HashMap<Scope, HashMap<&'st str, usize>>,
    ast: Vec<(Path, Named<'st>)>,
    schemas: HashMap<Scope, SchemaContext<'st>>,
}

#[derive(Debug, Clone)]
struct SchemaContext<'st> {
    schema: &'st ast::Schema,
    constants: HashMap<&'st str, &'st ast::Constant>,
    attributes: OnceLock<Result<HashMap<String, Visible>, SemanticError>>,
    entity_components: OnceLock<HashMap<String, usize>>,
}

fn entity_components(schema: &ast::Schema) -> HashMap<String, usize> {
    let mut edges = HashMap::<&str, Vec<&str>>::new();
    for entity in &schema.entities {
        let name = entity.name.as_str();
        edges.entry(name).or_default();
        if let Some(subtype) = &entity.subtype_of {
            for parent in &subtype.entity_references {
                edges.entry(name).or_default().push(parent);
                edges.entry(parent).or_default().push(name);
            }
        }
    }
    let mut components = HashMap::with_capacity(edges.len());
    for &root in edges.keys() {
        if components.contains_key(root) {
            continue;
        }
        let component = components.len();
        let mut pending = vec![root];
        while let Some(node) = pending.pop() {
            if !components.contains_key(node) {
                components.insert(node.to_owned(), component);
                pending.extend(edges.get(node).into_iter().flatten().copied());
            }
        }
    }
    components
}

impl<'st> Namespace<'st> {
    /// Index declarations and reject ambiguous names before semantic analysis.
    ///
    /// # Errors
    /// Returns an error if a schema or declaration name is duplicated.
    pub fn new(st: &'st SyntaxTree) -> Result<Self, SemanticError> {
        use std::collections::hash_map::Entry;
        let mut names = HashMap::with_capacity(st.schemas.len());
        let mut ast = Vec::new();
        let mut schemas = HashMap::new();
        let root = Scope::root();

        for schema in &st.schemas {
            let here = root.schema(&schema.name);
            let Entry::Vacant(slot) = names.entry(here.clone()) else {
                return Err(SemanticError::DuplicatedDeclaration(
                    Path::schema(&root, &schema.name),
                ));
            };
            let mut current_names = HashMap::with_capacity(
                schema.types.len() + schema.entities.len(),
            );
            let declarations = schema
                .types
                .iter()
                .map(|ty| {
                    (ty.type_id.as_str(), ScopeType::Type, Named::Type(ty))
                })
                .chain(schema.entities.iter().map(|entity| {
                    (
                        entity.name.as_str(),
                        ScopeType::Entity,
                        Named::Entity(entity),
                    )
                }));
            for (name, kind, declaration) in declarations {
                let path = Path::new(&here, kind, name);
                let Entry::Vacant(name_slot) = current_names.entry(name) else {
                    return Err(SemanticError::DuplicatedDeclaration(path));
                };
                name_slot.insert(ast.len());
                ast.push((path, declaration));
            }
            let mut schema_constants = HashMap::new();
            for constant in &schema.constants {
                if current_names.contains_key(constant.name.as_str())
                    || schema_constants
                        .insert(constant.name.as_str(), constant)
                        .is_some()
                {
                    return Err(SemanticError::DuplicatedDeclaration(
                        Path::new(&here, ScopeType::Constant, &constant.name),
                    ));
                }
            }
            schemas.insert(
                here,
                SchemaContext {
                    schema,
                    constants: schema_constants,
                    attributes: OnceLock::new(),
                    entity_components: OnceLock::new(),
                },
            );
            slot.insert(current_names);
        }

        Ok(Self {
            names,
            ast,
            schemas,
        })
    }

    pub(super) fn attribute_layouts(
        &self,
        scope: &Scope,
    ) -> Result<&HashMap<String, Visible>, SemanticError> {
        let context = self.schemas.get(scope).ok_or_else(|| {
            SemanticError::UnsupportedConstruct {
                context: "attribute scope",
                detail: scope.to_string(),
            }
        })?;
        context
            .attributes
            .get_or_init(|| attribute_mapping::resolve_all(context.schema))
            .as_ref()
            .map_err(Clone::clone)
    }

    pub(super) fn constant(
        &self,
        scope: &Scope,
        name: &str,
    ) -> Result<Option<(Scope, &'st ast::Constant)>, SemanticError> {
        if let Some(context) = self.schemas.get(scope) {
            return Ok(context
                .constants
                .get(name)
                .map(|constant| (scope.clone(), *constant)));
        }
        let Some((ScopeType::Entity, entity)) = scope.last() else {
            return Ok(None);
        };
        let Some(parent) = scope.popped() else {
            return Ok(None);
        };
        let Some(context) = self.schemas.get(&parent) else {
            return Ok(None);
        };
        let Some(constant) = context.constants.get(name) else {
            return Ok(None);
        };
        if self
            .attribute_layouts(&parent)?
            .get(entity)
            .is_some_and(|visible| visible.contains(name))
        {
            return Ok(None);
        }
        Ok(Some((parent, *constant)))
    }

    /// Entity declarations in the same undirected inheritance component.
    /// Construct the index lazily: ordinary attribute reads never need it.
    fn related_component(
        &self,
        scope: &Scope,
    ) -> Option<(Scope, &HashMap<String, usize>, usize)> {
        let (ScopeType::Entity, name) = scope.last()? else {
            return None;
        };
        let schema = scope.popped()?;
        let context = self.schemas.get(&schema)?;
        let components = context
            .entity_components
            .get_or_init(|| entity_components(context.schema));
        Some((schema, components, *components.get(name)?))
    }

    pub(super) fn related_group(
        &self,
        scope: &Scope,
        group: &str,
    ) -> Option<Scope> {
        let (schema, components, component) = self.related_component(scope)?;
        (components.get(group) == Some(&component))
            .then(|| schema.entity(group))
    }

    /// Entity and its ancestors/descendants, rather than all siblings
    /// in the undirected inheritance component.
    pub(super) fn hierarchical_entities(
        &self,
        scope: &Scope,
    ) -> Result<Vec<Scope>, SemanticError> {
        let Some((ScopeType::Entity, name)) = scope.last() else {
            return Ok(Vec::new());
        };
        let Some(schema) = scope.popped() else {
            return Ok(Vec::new());
        };
        let layouts = self.attribute_layouts(&schema)?;
        let Some(visible) = layouts.get(name) else {
            return Ok(Vec::new());
        };
        let mut names: Vec<_> = layouts
            .iter()
            .filter_map(|(candidate, layout)| {
                (candidate == name
                    || visible.has_group(candidate)
                    || layout.has_group(name))
                .then_some(candidate)
            })
            .collect();
        names.sort_unstable();
        Ok(names.into_iter().map(|name| schema.entity(name)).collect())
    }

    pub(super) fn declared_attribute_origin(
        &self,
        scope: &Scope,
        name: &str,
    ) -> Result<Option<Origin>, SemanticError> {
        let Some((ScopeType::Entity, entity)) = scope.last() else {
            return Ok(None);
        };
        let Some(schema) = scope.popped() else {
            return Ok(None);
        };
        Ok(self
            .attribute_layouts(&schema)?
            .get(entity)
            .and_then(|visible| visible.declared_origin(name)))
    }

    pub(super) fn attribute_origin(
        &self,
        scope: &Scope,
        group: Option<&str>,
        name: &str,
    ) -> Result<Option<Origin>, SemanticError> {
        let Some((ScopeType::Entity, entity)) = scope.last() else {
            return Ok(None);
        };
        let Some(parent) = scope.popped() else {
            return Ok(None);
        };
        let layouts = self.attribute_layouts(&parent)?;
        let Some(visible) = layouts.get(entity) else {
            return Ok(None);
        };
        let target = match group {
            Some(group) if group == entity || visible.has_group(group) => {
                layouts.get(group)
            }
            Some(_) => None,
            None => Some(visible),
        };
        Ok(target.and_then(|visible| {
            if group.is_some() {
                visible.declared_origin(name)
            } else {
                visible.origin(name)
            }
        }))
    }

    pub(super) fn attribute_type(
        &self,
        scope: &Scope,
        origin: &Origin,
    ) -> Result<Option<(Scope, &'st ast::Type)>, SemanticError> {
        let Some(schema) = scope.popped() else {
            return Ok(None);
        };
        let entity_name = match origin {
            Origin::Explicit(slot) => &slot.entity,
            Origin::Derived { entity, .. } => entity,
            Origin::Inverse { .. } => return Ok(None),
        };
        let (_, index) = self.resolve_entity(&schema, entity_name)?;
        let Named::Entity(entity) = self.at(index)?.1 else {
            return Ok(None);
        };
        let ty = match origin {
            Origin::Explicit(slot) => entity.attributes.iter()
                .filter(|attribute| matches!(attribute.name, ast::AttributeDecl::Reference(_)))
                .nth(slot.index).map(|attribute| &attribute.ty),
            Origin::Derived { name, .. } => entity.derive_clause.as_ref().and_then(|clause|
                clause.attributes.iter().find(|attribute| matches!(&attribute.attr, ast::AttributeDecl::Reference(attribute_name) if attribute_name == name))
            ).map(|attribute| &attribute.ty),
            Origin::Inverse { .. } => None,
        };
        Ok(ty.map(|ty| (schema, ty)))
    }

    /// Access an indexed declaration.
    ///
    /// # Errors
    /// Returns an error if the index does not belong to this namespace.
    pub fn at(
        &self,
        index: usize,
    ) -> Result<&(Path, Named<'st>), SemanticError> {
        self.ast
            .get(index)
            .ok_or(SemanticError::InvalidNamespaceIndex { index })
    }

    #[must_use = "the returned predicate describes namespace emptiness"]
    pub const fn is_empty(&self) -> bool {
        self.ast.is_empty()
    }

    /// Size of indexed AST
    #[must_use = "the returned count describes namespace size"]
    pub const fn len(&self) -> usize {
        self.ast.len()
    }

    /// Resolve a `name` referred in a `scope` into the full path.
    ///
    /// Error
    /// ------
    /// - If no corresponding definition found.
    ///
    /// # Errors
    /// Returns a semantic analysis error if types, entities, or constraints
    /// cannot be resolved.
    pub fn resolve(
        &self,
        scope: &Scope,
        name: &str,
    ) -> Result<(Path, usize), SemanticError> {
        let mut scope = scope.clone();
        loop {
            if let Some(&index) =
                self.names.get(&scope).and_then(|names| names.get(name))
            {
                return Ok((self.at(index)?.0.clone(), index));
            }
            scope =
                scope.popped().ok_or_else(|| SemanticError::TypeNotFound {
                    scope: scope.clone(),
                    name: name.to_string(),
                })?;
        }
    }

    /// Resolve a reference that is required to name an ENTITY declaration.
    ///
    /// # Errors
    /// Returns an error if the reference is absent or names another kind.
    pub fn resolve_entity(
        &self,
        scope: &Scope,
        name: &str,
    ) -> Result<(Path, usize), SemanticError> {
        let (path, index) = self.resolve(scope, name)?;
        if path.ty != ScopeType::Entity {
            return Err(SemanticError::ExpectedEntity(path));
        }
        Ok((path, index))
    }

    /// Get an AST portion and its index corresponding the [Path]
    ///
    /// Error
    /// ------
    /// - Input path is invalid, i.e. No item is specified by the path.
    ///
    /// # Errors
    /// Returns a semantic analysis error if types, entities, or constraints
    /// cannot be resolved.
    pub fn get(
        &self,
        path: &Path,
    ) -> Result<(Named<'_>, usize), SemanticError> {
        if let Some(&index) = self
            .names
            .get(&path.scope)
            .and_then(|names| names.get(path.name.as_str()))
        {
            let (stored_path, declaration) = self.at(index)?;
            if stored_path == path {
                return Ok((*declaration, index));
            }
        }
        Err(SemanticError::InvalidPath(path.clone()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ns_init() {
        let st = SyntaxTree::parse(
            r"
            SCHEMA one;
              ENTITY first;
                m_ref : second;
                fattr : STRING;
              END_ENTITY;
              ENTITY second;
                sattr : STRING;
              END_ENTITY;
            END_SCHEMA;

            SCHEMA geometry0;
              ENTITY point;
                x, y, z: REAL;
              END_ENTITY;
            END_SCHEMA;
            "
            .trim(),
        )
        .unwrap();
        let ns = Namespace::new(&st).unwrap();

        assert_eq!(ns.names.len(), 2);
        let root = Scope::root();
        for (scope, names) in &ns.names {
            if scope == &root.pushed(ScopeType::Schema, "one") {
                assert_eq!(names.len(), 2);
            }
            if scope == &root.pushed(ScopeType::Schema, "geometry0") {
                assert_eq!(names.len(), 1);
            }
        }
    }

    #[test]
    fn resolves_nearest_scope_and_rejects_wrong_declaration_kind() {
        let st = SyntaxTree::parse("SCHEMA one; TYPE count = INTEGER; END_TYPE; ENTITY item; n : count; END_ENTITY; END_SCHEMA; SCHEMA two; ENTITY count; END_ENTITY; END_SCHEMA;").unwrap();
        let ns = Namespace::new(&st).unwrap();
        let root = Scope::root();
        let one = root.schema("one");
        let two = root.schema("two");
        let (path, index) = ns.resolve(&one.entity("item"), "count").unwrap();
        assert_eq!(path, Path::r#type(&one, "count"));
        assert!(matches!(ns.get(&path), Ok((Named::Type(_), i)) if i == index));
        assert!(matches!(
            ns.get(&Path::entity(&one, "count")),
            Err(SemanticError::InvalidPath(_))
        ));
        let (path, index) = ns.resolve(&two, "count").unwrap();
        assert!(
            matches!(ns.get(&path), Ok((Named::Entity(_), i)) if i == index)
        );
        assert!(ns.resolve(&root, "count").is_err());
        assert!(ns.at(ns.len()).is_err());
    }

    #[test]
    fn express_identifiers_resolve_case_insensitively() {
        let source = "SCHEMA MiXeD; TYPE Count = INTEGER; END_TYPE; ENTITY Item; n : COUNT; END_ENTITY; END_SCHEMA;";
        let tree = SyntaxTree::parse(source).unwrap();
        let ir = crate::ir::IR::from_syntax_tree(&tree).unwrap();
        assert_eq!(ir.schemas[0].name, "mixed");
        assert_eq!(ir.schemas[0].entities[0].name, "item");
        let duplicate = SyntaxTree::parse("SCHEMA s; ENTITY Thing; END_ENTITY; ENTITY THING; END_ENTITY; END_SCHEMA;").unwrap();
        assert!(matches!(
            Namespace::new(&duplicate),
            Err(SemanticError::DuplicatedDeclaration(_))
        ));
    }

    #[test]
    fn duplicate_names_fail_before_resolution() {
        for source in [
            "SCHEMA s; ENTITY a; END_ENTITY; ENTITY a; END_ENTITY; END_SCHEMA;",
            "SCHEMA s; TYPE a = INTEGER; END_TYPE; TYPE a = REAL; END_TYPE; END_SCHEMA;",
            "SCHEMA s; TYPE a = INTEGER; END_TYPE; ENTITY a; END_ENTITY; END_SCHEMA;",
            "SCHEMA s; ENTITY a; END_ENTITY; END_SCHEMA; SCHEMA s; ENTITY b; END_ENTITY; END_SCHEMA;",
        ] {
            let st = SyntaxTree::parse(source).unwrap();
            assert!(
                matches!(
                    Namespace::new(&st),
                    Err(SemanticError::DuplicatedDeclaration(_))
                ),
                "{source}"
            );
        }
    }
}
