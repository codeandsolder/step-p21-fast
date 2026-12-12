//! Determine which generated types support reflexive equality.
use crate::{
    ast::SimpleType,
    ir::{Schema, Scope, TypeDecl, TypeRef},
};
use std::collections::{HashMap, HashSet, VecDeque};

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Declaration<'a> {
    Type(&'a str),
    Entity(&'a str),
    Any(&'a str),
}

/// Start with every declared type as a candidate, then propagate the inability
/// to implement `Eq` backwards along dependencies. Recursive references alone
/// do not prevent equality; only reaching a non-reflexive or unresolved field
/// does. The generated holders have the same capability as their owned types.
pub(super) struct Equality<'a> {
    declarations: HashSet<Declaration<'a>>,
}

impl<'a> Equality<'a> {
    pub(super) fn new(schema: &'a Schema) -> Self {
        let scope = Scope::root().schema(&schema.name);
        let mut declarations = HashSet::new();
        let mut dependencies = HashMap::new();
        let mut rejected = VecDeque::new();
        for ty in &schema.types {
            let declaration = Declaration::Type(ty.id());
            declarations.insert(declaration);
            let fields: &[TypeRef] = match ty {
                TypeDecl::Simple(simple) => {
                    if !simple_supports_eq(simple.ty.0) {
                        rejected.push_back(declaration);
                    }
                    &[]
                }
                TypeDecl::Rename(rename) => std::slice::from_ref(&rename.ty),
                TypeDecl::Enumeration(_) => &[],
                TypeDecl::Select(select) => &select.types,
            };
            for field in fields {
                record_dependency(
                    declaration,
                    field,
                    &scope,
                    false,
                    &mut dependencies,
                    &mut rejected,
                );
            }
        }
        for entity in &schema.entities {
            let declaration = Declaration::Entity(&entity.name);
            declarations.insert(declaration);
            for field in &entity.attributes {
                record_dependency(
                    declaration,
                    &field.ty,
                    &scope,
                    false,
                    &mut dependencies,
                    &mut rejected,
                );
            }
            for supertype in &entity.supertypes {
                record_dependency(
                    declaration,
                    supertype,
                    &scope,
                    true,
                    &mut dependencies,
                    &mut rejected,
                );
            }
            if entity.subtype_constraint.is_some() {
                let any = Declaration::Any(&entity.name);
                declarations.insert(any);
                dependencies.entry(declaration).or_default().push(any);
                for constraint in &entity.constraints {
                    record_dependency(
                        any,
                        constraint,
                        &scope,
                        false,
                        &mut dependencies,
                        &mut rejected,
                    );
                }
            }
        }
        for (dependency, dependents) in &dependencies {
            if !declarations.contains(dependency) {
                rejected.extend(dependents);
            }
        }
        while let Some(declaration) = rejected.pop_front() {
            if declarations.remove(&declaration)
                && let Some(dependents) = dependencies.remove(&declaration)
            {
                rejected.extend(dependents);
            }
        }
        Self { declarations }
    }

    pub(super) fn supports(&self, declaration: Declaration<'_>) -> bool {
        self.declarations.contains(&declaration)
    }
}

const fn simple_supports_eq(ty: SimpleType) -> bool {
    !matches!(ty, SimpleType::Real | SimpleType::Number)
}

fn record_dependency<'a>(
    declaration: Declaration<'a>,
    mut field: &'a TypeRef,
    scope: &Scope,
    concrete_entity: bool,
    dependencies: &mut HashMap<Declaration<'a>, Vec<Declaration<'a>>>,
    rejected: &mut VecDeque<Declaration<'a>>,
) {
    while let TypeRef::Set { base, .. } | TypeRef::List { base, .. } = field {
        field = base;
    }
    let dependency = match field {
        TypeRef::SimpleType(simple) if simple_supports_eq(simple.0) => return,
        TypeRef::Named {
            name,
            scope: target,
            ..
        } if target == scope => Declaration::Type(name),
        TypeRef::Entity {
            name,
            scope: target,
            is_supertype,
        } if target == scope => {
            if *is_supertype && !concrete_entity {
                Declaration::Any(name)
            } else {
                Declaration::Entity(name)
            }
        }
        _ => {
            rejected.push_back(declaration);
            return;
        }
    };
    dependencies
        .entry(dependency)
        .or_default()
        .push(declaration);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ast::SyntaxTree, ir::IR};

    #[test]
    fn propagates_non_reflexive_fields_through_recursive_types_and_inheritance()
    {
        let source = r"
SCHEMA example;
  TYPE count = INTEGER; END_TYPE;
  TYPE measured = REAL; END_TYPE;
  TYPE measured_alias = measured; END_TYPE;
  TYPE measurements = LIST [0:?] OF measured_alias; END_TYPE;
  ENTITY node;
    children : LIST [0:?] OF node;
    n : count;
  END_ENTITY;
  ENTITY mixed_node;
    children : LIST [0:?] OF mixed_node;
    values : measurements;
  END_ENTITY;
  ENTITY base;
    n : INTEGER;
  END_ENTITY;
  ENTITY child SUBTYPE OF (base);
    x : REAL;
  END_ENTITY;
  ENTITY owner;
    item : base;
  END_ENTITY;
  TYPE choice = SELECT (node, mixed_node); END_TYPE;
END_SCHEMA;
";
        let tree = SyntaxTree::parse(source).unwrap();
        let ir = IR::from_syntax_tree(&tree).unwrap();
        let equality = Equality::new(&ir.schemas[0]);
        assert!(equality.supports(Declaration::Type("count")));
        assert!(equality.supports(Declaration::Entity("node")));
        assert!(equality.supports(Declaration::Entity("base")));
        for declaration in [
            Declaration::Type("measured"),
            Declaration::Type("measured_alias"),
            Declaration::Type("measurements"),
            Declaration::Type("choice"),
            Declaration::Entity("mixed_node"),
            Declaration::Entity("child"),
            Declaration::Any("base"),
            Declaration::Entity("owner"),
        ] {
            assert!(!equality.supports(declaration));
        }
    }
}
