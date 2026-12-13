//! Explicit schema interfaces (ISO 10303-11, clause 11).
//!
//! A binding names a canonical declaration, not a copy of it. USE exports
//! named types transitively; REFERENCE is visible but is never re-exported.
//! Implicit dependencies of imported declarations are resolved in their
//! defining scope, not inserted as visible names into the importing scope.

use super::{Named, Path, Scope, ScopeType, SemanticError};
use crate::ast::{InterfaceSpec, SyntaxTree};
use std::collections::{HashMap, VecDeque, hash_map::Entry};

/// How an authored name became visible in a schema.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Visibility {
    Referenced,
    Used,
    Local,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Binding {
    pub index: usize,
    pub visibility: Visibility,
}

pub(super) type Names<'st> = HashMap<Scope, HashMap<&'st str, Binding>>;

#[derive(Default)]
struct UsePlan<'st> {
    wildcard: Vec<Scope>,
    explicit: HashMap<&'st str, Vec<(Scope, &'st str)>>,
}

const fn named_type(kind: ScopeType) -> bool {
    matches!(kind, ScopeType::Type | ScopeType::Entity)
}

const fn resource(kind: ScopeType) -> bool {
    named_type(kind)
        || matches!(
            kind,
            ScopeType::Constant | ScopeType::Function | ScopeType::Procedure
        )
}

fn bind<'st>(
    names: &mut Names<'st>,
    scope: &Scope,
    name: &'st str,
    binding: Binding,
    ast: &[(Path, Named<'st>)],
) -> Result<bool, SemanticError> {
    let bindings = names
        .get_mut(scope)
        .ok_or_else(|| SemanticError::UnknownInterfaceSchema(scope.clone()))?;
    match bindings.entry(name) {
        Entry::Vacant(slot) => {
            slot.insert(binding);
            Ok(true)
        }
        Entry::Occupied(mut slot) => {
            let previous = slot.get_mut();
            if previous.index != binding.index {
                return Err(SemanticError::AmbiguousInterface {
                    schema: scope.clone(),
                    name: name.to_owned(),
                    first: Box::new(ast[previous.index].0.clone()),
                    second: Box::new(ast[binding.index].0.clone()),
                });
            }
            if previous.visibility < binding.visibility {
                previous.visibility = binding.visibility;
                return Ok(true);
            }
            Ok(false)
        }
    }
}

fn lookup_export(
    names: &Names<'_>,
    ast: &[(Path, Named<'_>)],
    source: &Scope,
    name: &str,
    use_only: bool,
) -> Result<Binding, SemanticError> {
    let binding = names[source].get(name).copied().filter(|binding| {
        binding.visibility != Visibility::Referenced
            && if use_only {
                named_type(ast[binding.index].0.ty)
            } else {
                resource(ast[binding.index].0.ty)
            }
    });
    binding.ok_or_else(|| SemanticError::InvalidInterfaceResource {
        schema: source.clone(),
        name: name.to_owned(),
        use_only,
    })
}

fn use_plans<'st>(
    tree: &'st SyntaxTree,
    names: &Names<'st>,
) -> Result<HashMap<Scope, UsePlan<'st>>, SemanticError> {
    let root = Scope::root();
    let mut plans: HashMap<Scope, UsePlan<'st>> = HashMap::new();
    for schema in &tree.schemas {
        let target = root.schema(&schema.name);
        for interface in &schema.interfaces {
            let source = root.schema(match interface {
                InterfaceSpec::Use { name, .. }
                | InterfaceSpec::Reference { name, .. } => name,
            });
            if !names.contains_key(&source) {
                return Err(SemanticError::UnknownInterfaceSchema(source));
            }
            if source == target {
                return Err(SemanticError::SelfInterface(source));
            }
            if let InterfaceSpec::Use { types, .. } = interface {
                let plan = plans.entry(source).or_default();
                if types.is_empty() {
                    plan.wildcard.push(target.clone());
                } else {
                    for (name, alias) in types {
                        plan.explicit.entry(name.as_str()).or_default().push((
                            target.clone(),
                            alias.as_deref().unwrap_or(name),
                        ));
                    }
                }
            }
        }
    }

    Ok(plans)
}

fn propagate_uses<'st>(
    plans: &HashMap<Scope, UsePlan<'st>>,
    names: &mut Names<'st>,
    ast: &[(Path, Named<'st>)],
) -> Result<(), SemanticError> {
    // Propagate each newly visible USE binding once. Cyclic interfaces
    // converge even when aliases are introduced along the cycle.
    let mut queue = VecDeque::new();
    for (scope, plan) in plans {
        for (&name, binding) in &names[scope] {
            if named_type(ast[binding.index].0.ty)
                && (!plan.wildcard.is_empty()
                    || plan.explicit.contains_key(name))
            {
                queue.push_back((scope.clone(), name, binding.index));
            }
        }
    }
    while let Some((source, name, index)) = queue.pop_front() {
        let Some(plan) = plans.get(&source) else {
            continue;
        };
        let targets = plan.wildcard.iter().map(|target| (target, name)).chain(
            plan.explicit
                .get(name)
                .into_iter()
                .flatten()
                .map(|(target, alias)| (target, *alias)),
        );
        for (target, alias) in targets {
            if bind(
                names,
                target,
                alias,
                Binding {
                    index,
                    visibility: Visibility::Used,
                },
                ast,
            )? && plans.contains_key(target)
            {
                queue.push_back((target.clone(), alias, index));
            }
        }
    }

    Ok(())
}

fn complete_interfaces<'st>(
    tree: &'st SyntaxTree,
    names: &mut Names<'st>,
    ast: &[(Path, Named<'st>)],
) -> Result<(), SemanticError> {
    let root = Scope::root();
    // Explicit requests must resolve after the entire USE closure, rather
    // than failing because their exporting schema appeared later in the file.
    // REFERENCE sees the closed USE exports, never other REFERENCE bindings.
    for schema in &tree.schemas {
        let target = root.schema(&schema.name);
        for interface in &schema.interfaces {
            match interface {
                InterfaceSpec::Use { name, types } => {
                    let source = root.schema(name);
                    for (name, _) in types {
                        lookup_export(names, ast, &source, name, true)?;
                    }
                }
                InterfaceSpec::Reference { name, resources } => {
                    let source = root.schema(name);
                    let selected = if resources.is_empty() {
                        names[&source]
                            .iter()
                            .filter_map(|(&name, binding)| {
                                (binding.visibility != Visibility::Referenced
                                    && resource(ast[binding.index].0.ty))
                                .then_some((name, binding.index))
                            })
                            .collect::<Vec<_>>()
                    } else {
                        resources
                            .iter()
                            .map(|(name, alias)| {
                                let binding = lookup_export(
                                    names, ast, &source, name, false,
                                )?;
                                Ok((
                                    alias.as_deref().unwrap_or(name),
                                    binding.index,
                                ))
                            })
                            .collect::<Result<Vec<_>, SemanticError>>()?
                    };
                    for (name, index) in selected {
                        bind(
                            names,
                            &target,
                            name,
                            Binding {
                                index,
                                visibility: Visibility::Referenced,
                            },
                            ast,
                        )?;
                    }
                }
            }
        }
    }
    Ok(())
}

pub(super) fn link<'st>(
    tree: &'st SyntaxTree,
    names: &mut Names<'st>,
    ast: &[(Path, Named<'st>)],
) -> Result<(), SemanticError> {
    let plans = use_plans(tree, names)?;
    propagate_uses(&plans, names, ast)?;
    complete_interfaces(tree, names, ast)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ir::{IR, Namespace};

    #[test]
    fn use_closure_preserves_identity_across_renaming_diamonds_and_cycles() {
        let tree = SyntaxTree::parse(
            r"
            SCHEMA target;
                USE FROM left_side (alias_item AS final_name);
                USE FROM right_side (original AS final_name);
                REFERENCE FROM left_side (alias_item AS final_name);
            END_SCHEMA;
            SCHEMA left_side;
                USE FROM source (original AS alias_item);
                USE FROM right_side (original);
            END_SCHEMA;
            SCHEMA right_side;
                USE FROM source;
                USE FROM left_side (alias_item AS original);
            END_SCHEMA;
            SCHEMA source;
                CONSTANT hidden : INTEGER := 1; END_CONSTANT;
                TYPE original = INTEGER; END_TYPE;
            END_SCHEMA;
        ",
        )
        .unwrap();
        let ns = Namespace::new(&tree).unwrap();
        let root = Scope::root();
        let source = root.schema("source");
        let target = root.schema("target");
        let original = ns.resolve_symbol(&source, "original").unwrap();
        let imported = ns.resolve_symbol(&target, "FINAL_NAME").unwrap();
        assert_eq!(imported.path, original.path);
        assert_eq!(imported.index, original.index);
        assert_eq!(imported.visibility, Visibility::Used);
        assert!(ns.resolve_symbol(&target, "alias_item").is_err());
        assert!(ns.resolve_symbol(&target, "original").is_err());
        assert!(
            ns.resolve_symbol(&root.schema("right_side"), "hidden")
                .is_err()
        );
        assert!(
            matches!(ns.get(&original.path), Ok((Named::Type(_), index)) if index == imported.index)
        );
        assert!(matches!(
            IR::from_syntax_tree(&tree),
            Err(SemanticError::UnsupportedInterfacedLayout(_))
        ));
    }

    #[test]
    fn reference_imports_local_resources_and_used_types_but_never_reexports() {
        let tree = SyntaxTree::parse(
            r"
            SCHEMA source;
                CONSTANT limit : INTEGER := 2; END_CONSTANT;
                TYPE item_type = INTEGER; END_TYPE;
                FUNCTION calculate : INTEGER; RETURN (1); END_FUNCTION;
            END_SCHEMA;
            SCHEMA intermediate;
                USE FROM source (item_type AS alias_item);
                REFERENCE FROM source (limit AS secret);
            END_SCHEMA;
            SCHEMA target;
                REFERENCE FROM intermediate;
                REFERENCE FROM source (calculate AS f);
            END_SCHEMA;
        ",
        )
        .unwrap();
        let ns = Namespace::new(&tree).unwrap();
        let root = Scope::root();
        let target = root.schema("target");
        let renamed = ns.resolve_symbol(&target, "alias_item").unwrap();
        assert_eq!(
            renamed.path,
            Path::r#type(&root.schema("source"), "item_type")
        );
        assert_eq!(renamed.visibility, Visibility::Referenced);
        let function = ns.resolve_symbol(&target, "f").unwrap();
        assert_eq!(function.path.ty, ScopeType::Function);
        assert!(ns.resolve_symbol(&target, "secret").is_err());
        assert!(ns.resolve_symbol(&target, "limit").is_err());
        assert!(ns.resolve_symbol(&target, "item_type").is_err());
    }

    #[test]
    fn invalid_imports_fail_instead_of_silently_disappearing() {
        for source in [
            "SCHEMA a; USE FROM missing; END_SCHEMA;",
            "SCHEMA a; USE FROM a; END_SCHEMA;",
            "SCHEMA a; USE FROM b (missing); END_SCHEMA; SCHEMA b; END_SCHEMA;",
            "SCHEMA a; USE FROM b (k); END_SCHEMA; SCHEMA b; CONSTANT k : INTEGER := 1; END_CONSTANT; END_SCHEMA;",
            "SCHEMA a; USE FROM b (x); END_SCHEMA; SCHEMA b; REFERENCE FROM c (x); END_SCHEMA; SCHEMA c; TYPE x = INTEGER; END_TYPE; END_SCHEMA;",
            "SCHEMA a; REFERENCE FROM b (x); END_SCHEMA; SCHEMA b; REFERENCE FROM c (x); END_SCHEMA; SCHEMA c; TYPE x = INTEGER; END_TYPE; END_SCHEMA;",
            "SCHEMA a; USE FROM b (x AS same); USE FROM c (y AS same); END_SCHEMA; SCHEMA b; TYPE x = INTEGER; END_TYPE; END_SCHEMA; SCHEMA c; TYPE y = INTEGER; END_TYPE; END_SCHEMA;",
            "SCHEMA a; REFERENCE FROM b (x AS same); TYPE same = INTEGER; END_TYPE; END_SCHEMA; SCHEMA b; TYPE x = INTEGER; END_TYPE; END_SCHEMA;",
            "SCHEMA a; USE FROM b (x); END_SCHEMA; SCHEMA b; USE FROM a (x); END_SCHEMA;",
        ] {
            let tree = SyntaxTree::parse(source).unwrap();
            assert!(Namespace::new(&tree).is_err(), "{source}");
        }
    }

    #[test]
    fn all_schema_level_declarations_share_a_namespace() {
        for source in [
            "SCHEMA s; TYPE same = INTEGER; END_TYPE; FUNCTION same : INTEGER; RETURN (1); END_FUNCTION; END_SCHEMA;",
            "SCHEMA s; CONSTANT same : INTEGER := 1; END_CONSTANT; PROCEDURE same; SKIP; END_PROCEDURE; END_SCHEMA;",
            "SCHEMA s; FUNCTION same : INTEGER; RETURN (1); END_FUNCTION; FUNCTION SAME : INTEGER; RETURN (2); END_FUNCTION; END_SCHEMA;",
        ] {
            let tree = SyntaxTree::parse(source).unwrap();
            assert!(
                matches!(
                    Namespace::new(&tree),
                    Err(SemanticError::DuplicatedDeclaration(_))
                ),
                "{source}"
            );
        }
    }
}
