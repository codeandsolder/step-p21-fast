use super::{
    Constraints, Legalize, Namespace, Scope, SemanticError, SimpleType,
    TypeRef, namespace::Named,
};
use crate::ast;

/// Rename of primitive type,
/// e.g. `TYPE label = STRING; ENDTYPE;`
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Simple {
    pub id: String,
    pub ty: SimpleType,
}

/// Rename of user defined type,
/// e.g. `TYPE box_height = positive_ratio_measure; END_TYPE;`
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rename {
    pub id: String,
    pub ty: TypeRef,
}

/// Enumeration of values,
/// e.g. `TYPE text_path = ENUMERATION OF (up, right, down, left); END_TYPE;`
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Enumeration {
    pub id: String,
    pub items: Vec<String>,
}

/// Select of user defined types,
/// e.g. `TYPE geometric_set_select = SELECT (point, curve); END_TYPE;`
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Select {
    pub id: String,
    /// Concrete wire alternatives, with direct nested SELECT branches and
    /// entity subtype projections flattened and deduplicated.
    pub types: Vec<TypeRef>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TypeDecl {
    Simple(Simple),
    Rename(Rename),
    Enumeration(Enumeration),
    Select(Select),
}

impl TypeDecl {
    #[must_use = "the returned identifier names the type declaration"]
    pub fn id(&self) -> &str {
        match self {
            Self::Simple(e) => &e.id,
            Self::Rename(e) => &e.id,
            Self::Enumeration(e) => &e.id,
            Self::Select(e) => &e.id,
        }
    }
}

impl Select {
    /// Walk direct SELECT declarations, not aliases of SELECT declarations.
    /// An alias is a simple defined type with its own wire identity, even when
    /// its underlying parameter is itself a typed SELECT value.
    fn alternatives(
        ns: &Namespace,
        ss: &Constraints,
        scope: &Scope,
        names: &[String],
        id: &str,
    ) -> Result<Vec<TypeRef>, SemanticError> {
        let mut pending = names
            .iter()
            .rev()
            .map(|name| ns.resolve(scope, name).map(|(path, _)| path))
            .collect::<Result<Vec<_>, _>>()?;
        let mut visited = std::collections::HashSet::new();
        let mut alternatives = Vec::new();
        while let Some(path) = pending.pop() {
            if !visited.insert(path.clone()) {
                continue;
            }
            match ns.get(&path)?.0 {
                Named::Type(ast::TypeDecl {
                    underlying_type: ast::Type::Select { types, .. },
                    ..
                }) => {
                    for name in types.iter().rev() {
                        pending.push(ns.resolve(&path.scope, name)?.0);
                    }
                }
                Named::Entity(_) => {
                    // A reference to a subtype is also a member of its
                    // supertype's SELECT domain. Emit the concrete
                    // alternatives once, not one wrapper per inheritance path.
                    pending.extend(
                        ss.direct_subtypes(&path).iter().rev().cloned(),
                    );
                    alternatives.push(TypeRef::from_path(ns, ss, &path)?);
                }
                Named::Type(_) => {
                    alternatives.push(TypeRef::from_path(ns, ss, &path)?);
                }
                _ => return Err(SemanticError::ExpectedNamedType(path)),
            }
        }
        if alternatives.is_empty() {
            return Err(SemanticError::EmptySelect(id.to_owned()));
        }
        Ok(alternatives)
    }
}

impl Legalize for TypeDecl {
    type Input = ast::TypeDecl;

    fn legalize(
        ns: &Namespace,
        ss: &Constraints,
        scope: &Scope,
        type_decl: &Self::Input,
    ) -> Result<Self, SemanticError> {
        use ast::Type;
        let id = type_decl.type_id.clone();
        Ok(match &type_decl.underlying_type {
            Type::Simple(ty) => Self::Simple(Simple {
                id,
                ty: SimpleType::legalize(ns, ss, scope, ty)?,
            }),
            Type::Named(name) => {
                let (path, _index) = ns.resolve(scope, name)?;
                Self::Rename(Rename {
                    id,
                    ty: TypeRef::from_path(ns, ss, &path)?,
                })
            }
            Type::Enumeration {
                items,
                extensibility: _,
            } => {
                let mut unique = std::collections::HashSet::new();
                for item in items {
                    if !unique.insert(item) {
                        return Err(SemanticError::DuplicateEnumerationItem {
                            enumeration: id,
                            item: item.clone(),
                        });
                    }
                }
                Self::Enumeration(Enumeration {
                    id,
                    items: items.clone(),
                })
            }
            Type::Select {
                types,
                extensibility: _,
            } => {
                let types = Select::alternatives(ns, ss, scope, types, &id)?;
                Self::Select(Select { id, types })
            }
            Type::Set { .. }
            | Type::List { .. }
            | Type::Bag { .. }
            | Type::Array { .. } => Self::Rename(Rename {
                id,
                ty: TypeRef::legalize(
                    ns,
                    ss,
                    scope,
                    &type_decl.underlying_type,
                )?,
            }),
            unsupported => {
                return Err(SemanticError::UnsupportedConstruct {
                    context: "type declaration",
                    detail: format!("{unsupported:?}"),
                });
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use crate::{
        ast::SyntaxTree,
        ir::{IR, SemanticError},
    };

    #[test]
    fn select_closure_visits_each_declaration_once_and_rejects_empty_cycles() {
        let source = "SCHEMA s; TYPE top = SELECT (left, right); END_TYPE; TYPE left = SELECT (leaf, top); END_TYPE; TYPE right = SELECT (leaf, wrapper); END_TYPE; TYPE wrapper = left; END_TYPE; TYPE leaf = INTEGER; END_TYPE; END_SCHEMA;";
        let tree = SyntaxTree::parse(source).unwrap();
        let ir = IR::from_syntax_tree(&tree).unwrap();
        let super::TypeDecl::Select(top) = &ir.schemas[0].types[0] else {
            panic!("expected SELECT")
        };
        assert_eq!(top.types.len(), 2);
        for (ty, expected) in top.types.iter().zip(["leaf", "wrapper"]) {
            assert!(
                matches!(ty, super::TypeRef::Named { name, .. } if name == expected)
            );
        }
        let tree = SyntaxTree::parse("SCHEMA s; TYPE a = SELECT (b); END_TYPE; TYPE b = SELECT (a); END_TYPE; END_SCHEMA;").unwrap();
        assert!(matches!(
            IR::from_syntax_tree(&tree),
            Err(SemanticError::EmptySelect(_))
        ));
    }

    #[test]
    fn duplicate_enumeration_labels_are_rejected_case_insensitively() {
        let tree = SyntaxTree::parse("SCHEMA s; TYPE values = ENUMERATION OF (a_1, A_1); END_TYPE; END_SCHEMA;").unwrap();
        assert!(matches!(
            IR::from_syntax_tree(&tree),
            Err(SemanticError::DuplicateEnumerationItem { .. })
        ));
    }
}
