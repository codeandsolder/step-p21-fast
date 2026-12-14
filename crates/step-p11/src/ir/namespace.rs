use super::{
    SemanticError,
    attribute_mapping::{self, Origin, Visible},
    interfaces::{self, Binding, Names, Visibility},
    scope::{Path, Scope, ScopeType},
    wire_graph::{self, WireEdge, WirePlan, WireRoot},
};
use crate::ast::{self, SyntaxTree};

use std::{collections::HashMap, sync::OnceLock};

/// Named AST portion of corresponding [Path]
#[derive(Debug, Clone, Copy)] // Copy since this is actually immutable reference
pub enum Named<'st> {
    Type(&'st ast::TypeDecl),
    Entity(&'st ast::Entity),
    Constant(&'st ast::Constant),
    Function(&'st ast::Function),
    Procedure(&'st ast::Procedure),
    Rule(&'st ast::Rule),
    SubtypeConstraint(&'st ast::SubTypeConstraint),
}

/// Canonical declaration identity and its visibility at the lookup site.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedSymbol {
    pub path: Path,
    pub index: usize,
    pub visibility: Visibility,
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
    names: Names<'st>,
    ast: Vec<(Path, Named<'st>)>,
    wire_edges: Vec<CachedWireEdges>,
    schemas: HashMap<Scope, SchemaContext<'st>>,
}

type CachedWireEdges = OnceLock<Result<Box<[WireEdge]>, Box<SemanticError>>>;

#[derive(Debug, Clone)]
struct SchemaContext<'st> {
    schema: &'st ast::Schema,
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
                schema.types.len()
                    + schema.entities.len()
                    + schema.constants.len()
                    + schema.functions.len()
                    + schema.procedures.len()
                    + schema.rules.len()
                    + schema.subtype_constraints.len(),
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
                }))
                .chain(schema.constants.iter().map(|value| {
                    (
                        value.name.as_str(),
                        ScopeType::Constant,
                        Named::Constant(value),
                    )
                }))
                .chain(schema.functions.iter().map(|value| {
                    (
                        value.name.as_str(),
                        ScopeType::Function,
                        Named::Function(value),
                    )
                }))
                .chain(schema.procedures.iter().map(|value| {
                    (
                        value.name.as_str(),
                        ScopeType::Procedure,
                        Named::Procedure(value),
                    )
                }))
                .chain(schema.rules.iter().map(|value| {
                    (value.name.as_str(), ScopeType::Rule, Named::Rule(value))
                }))
                .chain(schema.subtype_constraints.iter().map(|value| {
                    (
                        value.name.as_str(),
                        ScopeType::SubType,
                        Named::SubtypeConstraint(value),
                    )
                }));
            for (name, kind, declaration) in declarations {
                let path = Path::new(&here, kind, name);
                let Entry::Vacant(name_slot) = current_names.entry(name) else {
                    return Err(SemanticError::DuplicatedDeclaration(path));
                };
                name_slot.insert(Binding {
                    index: ast.len(),
                    visibility: Visibility::Local,
                });
                ast.push((path, declaration));
            }
            schemas.insert(
                here,
                SchemaContext {
                    schema,
                    attributes: OnceLock::new(),
                    entity_components: OnceLock::new(),
                },
            );
            slot.insert(current_names);
        }

        interfaces::link(st, &mut names, &ast)?;
        let wire_edges = (0..ast.len()).map(|_| OnceLock::new()).collect();
        Ok(Self {
            names,
            ast,
            wire_edges,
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
    ) -> Result<Option<(Path, &'st ast::Constant)>, SemanticError> {
        let Some(binding) = self.visible_binding(scope, name) else {
            return Ok(None);
        };
        let (path, Named::Constant(constant)) = self.at(binding.index)? else {
            return Ok(None);
        };
        if let Some((ScopeType::Entity, entity)) = scope.last()
            && let Some(parent) = scope.popped()
            && self
                .attribute_layouts(&parent)?
                .get(entity)
                .is_some_and(|visible| visible.contains(name))
        {
            return Ok(None);
        }
        Ok(Some((path.clone(), *constant)))
    }

    /// The current Rust table generator represents a single schema's wire
    /// layout, not a population extended by USE. Reject an incomplete layout
    /// instead of silently omitting independently instantiable imports.
    pub(super) fn require_local_layout(
        &self,
        scope: &Scope,
    ) -> Result<(), SemanticError> {
        if let Some(names) = self.names.get(scope)
            && let Some((_, binding)) = names
                .iter()
                .filter(|(_, binding)| binding.visibility == Visibility::Used)
                .min_by_key(|(name, _)| **name)
        {
            return Err(SemanticError::UnsupportedInterfacedLayout(
                self.at(binding.index)?.0.clone(),
            ));
        }
        Ok(())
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

    /// Structural layout closure of the explicit data declarations in a schema.
    ///
    /// The plan preserves authored aliases and canonical indices separately,
    /// and exposes conditional SELECT edges without following them.
    ///
    /// # Errors
    /// Returns an error for an unknown schema or unresolved required
    /// dependency.
    pub fn wire_plan(
        &self,
        scope: &Scope,
    ) -> Result<WirePlan<'st>, SemanticError> {
        let names = self.names.get(scope).ok_or_else(|| {
            SemanticError::UnsupportedConstruct {
                context: "wire layout scope",
                detail: scope.to_string(),
            }
        })?;
        let mut roots = names
            .iter()
            .filter_map(|(&name, binding)| {
                self.ast[binding.index].0.ty.is_named_type().then_some(
                    WireRoot {
                        name,
                        target: binding.index,
                        visibility: binding.visibility,
                    },
                )
            })
            .collect::<Vec<_>>();
        roots.sort_unstable_by_key(|root| root.name);
        wire_graph::plan(self, roots)
    }

    /// Direct named dependencies of an authored wire layout.
    ///
    /// These are canonical declaration indices in lexical scope; SELECT
    /// alternatives do not imply population membership. Derived/inverse
    /// expressions and subtype constraints are not wire-layout edges.
    ///
    /// # Errors
    /// Returns an error for an invalid index, non-data declaration, or
    /// unresolved dependency.
    pub fn wire_dependencies(
        &self,
        index: usize,
    ) -> Result<&[WireEdge], SemanticError> {
        self.wire_edges
            .get(index)
            .ok_or(SemanticError::InvalidNamespaceIndex { index })?
            .get_or_init(|| {
                wire_graph::declaration_edges(self, index)
                    .map(Vec::into_boxed_slice)
                    .map_err(Box::new)
            })
            .as_deref()
            .map_err(|error| error.as_ref().clone())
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

    /// Resolve a local named data type for the current wire-layout compiler.
    ///
    /// For general schema-level symbol resolution, use
    /// [`Self::resolve_symbol`].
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
        let symbol = self.resolve_named_symbol(scope, name)?;
        if symbol.visibility != Visibility::Local {
            return Err(SemanticError::UnsupportedInterfacedLayout(
                symbol.path,
            ));
        }
        Ok((symbol.path, symbol.index))
    }

    pub(super) fn resolve_named_symbol(
        &self,
        scope: &Scope,
        name: &str,
    ) -> Result<ResolvedSymbol, SemanticError> {
        let symbol = self.resolve_symbol(scope, name)?;
        if !symbol.path.ty.is_named_type() {
            return Err(SemanticError::ExpectedNamedType(symbol.path));
        }
        Ok(symbol)
    }

    fn visible_binding(&self, scope: &Scope, name: &str) -> Option<Binding> {
        let normalized;
        let name = if name.bytes().any(|byte| byte.is_ascii_uppercase()) {
            normalized = name.to_ascii_lowercase();
            &normalized
        } else {
            name
        };
        let mut scope = scope.clone();
        loop {
            if let Some(binding) =
                self.names.get(&scope).and_then(|names| names.get(name))
            {
                return Some(*binding);
            }
            scope = scope.popped()?;
        }
    }

    /// Resolve a schema-level declaration through its explicit local or
    /// interfaced name, preserving canonical identity and import visibility.
    ///
    /// # Errors
    /// Returns an error when the name is not explicitly visible.
    pub fn resolve_symbol(
        &self,
        scope: &Scope,
        name: &str,
    ) -> Result<ResolvedSymbol, SemanticError> {
        let binding = self.visible_binding(scope, name).ok_or_else(|| {
            SemanticError::TypeNotFound {
                scope: scope.clone(),
                name: name.to_owned(),
            }
        })?;
        Ok(ResolvedSymbol {
            path: self.at(binding.index)?.0.clone(),
            index: binding.index,
            visibility: binding.visibility,
        })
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
    ) -> Result<(Named<'st>, usize), SemanticError> {
        if let Some(binding) = self
            .names
            .get(&path.scope)
            .and_then(|names| names.get(path.name.as_str()))
        {
            let (stored_path, declaration) = self.at(binding.index)?;
            if stored_path == path {
                return Ok((*declaration, binding.index));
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
