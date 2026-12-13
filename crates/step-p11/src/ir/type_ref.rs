use super::{
    BoundValue, Constraints, Legalize, SemanticError,
    namespace::{Named, Namespace},
    scope::{Path, Scope, ScopeType},
};
use crate::ast;

/// Resolved primitive domain, separate from the expression-bearing syntax.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum SimpleType {
    Number,
    Real { precision: Option<BoundValue> },
    Integer,
    Logical,
    Boolean,
    String { width: Option<Width> },
    Binary { width: Option<Width> },
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Width {
    pub count: BoundValue,
    pub fixed: bool,
}

impl Legalize for SimpleType {
    type Input = ast::SimpleType;

    fn legalize(
        ns: &Namespace,
        _ss: &Constraints,
        scope: &Scope,
        input: &Self::Input,
    ) -> Result<Self, SemanticError> {
        let width = |spec: &ast::WidthSpec| -> Result<Width, SemanticError> {
            Ok(Width {
                count: positive_spec(ns, scope, &spec.width)?,
                fixed: spec.fixed,
            })
        };
        Ok(match input {
            ast::SimpleType::Number => Self::Number,
            ast::SimpleType::Real { precision } => Self::Real {
                precision: precision
                    .as_ref()
                    .map(|expr| positive_spec(ns, scope, expr))
                    .transpose()?,
            },
            ast::SimpleType::Integer => Self::Integer,
            ast::SimpleType::Logical => Self::Logical,
            ast::SimpleType::Boolen => Self::Boolean,
            ast::SimpleType::String_ { width_spec } => Self::String {
                width: width_spec.as_ref().map(width).transpose()?,
            },
            ast::SimpleType::Binary { width_spec } => Self::Binary {
                width: width_spec.as_ref().map(width).transpose()?,
            },
        })
    }
}

fn positive_spec(
    ns: &Namespace,
    scope: &Scope,
    expr: &ast::Expression,
) -> Result<BoundValue, SemanticError> {
    let value = BoundValue::from_expression(ns, scope, expr)?;
    if matches!(value, BoundValue::Unbounded | BoundValue::Integer(..=0)) {
        return Err(SemanticError::UnsupportedConstruct {
            context: "positive integer type specification",
            detail: format!("{expr:?}"),
        });
    }
    Ok(value)
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Bound {
    pub lower: BoundValue,
    pub upper: BoundValue,
}

impl Bound {
    fn legalize(
        ns: &Namespace,
        scope: &Scope,
        bound: &ast::Bound,
    ) -> Result<Self, SemanticError> {
        Ok(Self {
            lower: BoundValue::from_expression(ns, scope, &bound.lower)?,
            upper: BoundValue::from_expression(ns, scope, &bound.upper)?,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AggregateKind {
    List,
    Set,
    Bag,
    Array,
}

impl Bound {
    fn validate(&self, kind: AggregateKind) -> Result<(), SemanticError> {
        use BoundValue::{Integer, Unbounded};
        let invalid = matches!(self.lower, Unbounded)
            || (kind == AggregateKind::Array
                && matches!(self.upper, Unbounded))
            || (kind != AggregateKind::Array
                && (matches!(self.lower, Integer(n) if n < 0)
                    || matches!(self.upper, Integer(n) if n < 0)))
            || matches!((&self.lower, &self.upper), (Integer(lower), Integer(upper)) if upper < lower);
        if invalid {
            return Err(SemanticError::UnsupportedConstruct {
                context: "aggregate bounds",
                detail: format!("{kind:?} {self:?}"),
            });
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum TypeRef {
    SimpleType(SimpleType),
    Named {
        name: String,

        /// Scope where the named type is declared
        scope: Scope,

        /// True if the underlying type of named type is a simple type:
        ///
        /// ```text
        /// TYPE a = INTEGER; ENDTYPE;
        /// TYPE b = a; ENDTYPE;
        /// ```
        ///
        /// Then both `a` and `b` are simple.
        is_simple: bool,
        /// Enumeration, declared by `TYPE a = ENUMERATION OF (..); END_TYPE;`.
        is_enumerate: bool,
    },

    /* Declared as `ENTITY` */
    Entity {
        name: String,
        scope: Scope,
        is_supertype: bool,
    },

    Aggregate {
        kind: AggregateKind,
        base: Box<Self>,
        bound: Option<Bound>,
        unique: bool,
        optional: bool,
    },
}

impl TypeRef {
    /// Returns `true` iff `self` is:
    /// - a simple type,
    /// - a named type whose underlying type is simple, or,
    /// - a set or list of a type `x` such that `x.is_simple() == true`.
    #[must_use = "the predicate distinguishes simple type references"]
    pub fn is_simple(&self) -> bool {
        match self {
            Self::SimpleType(..) => true,
            Self::Named { is_simple, .. } => *is_simple,
            Self::Aggregate { base, .. } => base.is_simple(),
            Self::Entity { .. } => false,
        }
    }

    ///
    /// # Errors
    /// Returns a semantic analysis error if types, entities, or constraints
    /// cannot be resolved.
    pub fn from_path(
        ns: &Namespace,
        ss: &Constraints,
        path: &Path,
    ) -> Result<Self, SemanticError> {
        match path.ty {
            ScopeType::Entity => {
                let is_supertype = ss.is_supertype(path);
                Ok(Self::Entity {
                    name: path.name.clone(),
                    scope: path.scope.clone(),
                    is_supertype,
                })
            }
            ScopeType::Type => {
                let mut p = path.clone();
                let mut visited = std::collections::HashSet::new();
                let is_simple = loop {
                    let (declaration, index) = ns.get(&p)?;
                    match declaration {
                        Named::Type(ast::TypeDecl {
                            underlying_type, ..
                        }) => match underlying_type {
                            // Enumeration e.g.
                            //
                            // ```
                            // TYPE null_style = ENUMERATION OF (null); END_TYPE;
                            // ```
                            //
                            // should be simple because it will be expressed as
                            // single integer.
                            ast::Type::Simple(_)
                            | ast::Type::Enumeration { .. } => break true,
                            ast::Type::Named(name) => {
                                if !visited.insert(index) {
                                    return Err(
                                        SemanticError::CyclicTypeAlias(p),
                                    );
                                }
                                p = ns.resolve(&p.scope, name)?.0;
                            }
                            _ => break false,
                        },
                        Named::Entity(_) => break false,
                        _ => return Err(SemanticError::ExpectedNamedType(p)),
                    }
                };
                let is_enumerate = match ns.get(path)?.0 {
                    Named::Type(ast::TypeDecl {
                        underlying_type, ..
                    }) => match underlying_type {
                        // Enumeration e.g.
                        //
                        // ```
                        // TYPE null_style = ENUMERATION OF (null); END_TYPE;
                        // ```
                        //
                        // should be simple because it will be expressed as
                        // single integer.
                        ast::Type::Enumeration { .. } => true,
                        _ => false,
                    },
                    Named::Entity(_) => false,
                    _ => {
                        return Err(SemanticError::ExpectedNamedType(
                            path.clone(),
                        ));
                    }
                };
                Ok(Self::Named {
                    scope: path.scope.clone(),
                    name: path.name.clone(),
                    is_simple,
                    is_enumerate,
                })
            }
            other => Err(SemanticError::UnsupportedConstruct {
                context: "scope kind in type reference",
                detail: format!("{other:?}"),
            }),
        }
    }
}

impl Legalize for TypeRef {
    type Input = ast::Type;

    fn legalize(
        ns: &Namespace,
        ss: &Constraints,
        scope: &Scope,
        ty: &ast::Type,
    ) -> Result<Self, SemanticError> {
        use ast::Type::{Array, Bag, List, Named, Set, Simple};
        Ok(match ty {
            Simple(ty) => {
                Self::SimpleType(SimpleType::legalize(ns, ss, scope, ty)?)
            }
            Named(name) => {
                let (path, _index) = ns.resolve(scope, name)?;
                Self::from_path(ns, ss, &path)?
            }
            Set { base, bound }
            | Bag { base, bound }
            | List { base, bound, .. }
            | Array { base, bound, .. } => {
                let (kind, unique, optional) = match ty {
                    Set { .. } => (AggregateKind::Set, true, false),
                    Bag { .. } => (AggregateKind::Bag, false, false),
                    List { unique, .. } => {
                        (AggregateKind::List, *unique, false)
                    }
                    Array {
                        unique, optional, ..
                    } => (AggregateKind::Array, *unique, *optional),
                    _ => unreachable!(),
                };
                let bound = bound
                    .as_ref()
                    .map(|bound| Bound::legalize(ns, scope, bound))
                    .transpose()?;
                if let Some(bound) = &bound {
                    bound.validate(kind)?;
                }
                Self::Aggregate {
                    kind,
                    unique,
                    optional,
                    bound,
                    base: Box::new(Self::legalize(ns, ss, scope, base)?),
                }
            }
            unsupported => {
                return Err(SemanticError::UnsupportedConstruct {
                    context: "attribute type",
                    detail: format!("{unsupported:?}"),
                });
            }
        })
    }
}

#[cfg(test)]
mod alias_cycle_tests {
    use crate::{
        ast::SyntaxTree,
        ir::{IR, SemanticError},
    };

    #[test]
    fn aggregate_bounds_retain_kind_and_signed_indices() {
        use super::{AggregateKind, Bound, BoundValue, TypeRef};
        use crate::ir::TypeDecl;
        let tree = SyntaxTree::parse("SCHEMA(*header*) s; TYPE numbers = LIST [1+1:2**3] OF INTEGER; END_TYPE; TYPE alias_numbers = numbers; END_TYPE; ENTITY item; indexed : ARRAY [-2:1] OF OPTIONAL UNIQUE INTEGER; END_ENTITY; END_SCHEMA;").unwrap();
        let ir = IR::from_syntax_tree(&tree).unwrap();
        let TypeDecl::Rename(numbers) = &ir.schemas[0].types[0] else {
            panic!("expected aggregate type")
        };
        assert!(matches!(
            &numbers.ty,
            TypeRef::Aggregate {
                kind: AggregateKind::List,
                bound: Some(Bound {
                    lower: BoundValue::Integer(2),
                    upper: BoundValue::Integer(8)
                }),
                ..
            }
        ));
        assert!(matches!(
            &ir.schemas[0].entities[0].attributes[0].ty,
            TypeRef::Aggregate {
                kind: AggregateKind::Array,
                bound: Some(Bound {
                    lower: BoundValue::Integer(-2),
                    upper: BoundValue::Integer(1)
                }),
                optional: true,
                unique: true,
                ..
            }
        ));
    }

    #[test]
    fn static_bounds_keep_large_integers_and_signed_minimum_exact() {
        use super::{AggregateKind, Bound, BoundValue, TypeRef};
        let source = "SCHEMA s; ENTITY item; a : LIST [9007199254740993:9007199254740994] OF INTEGER; b : ARRAY [-9223372036854775808:-9223372036854775807] OF INTEGER; END_ENTITY; END_SCHEMA;";
        let tree = SyntaxTree::parse(source).unwrap();
        let ir = IR::from_syntax_tree(&tree).unwrap();
        let attributes = &ir.schemas[0].entities[0].attributes;
        assert!(matches!(
            &attributes[0].ty,
            TypeRef::Aggregate {
                kind: AggregateKind::List,
                bound: Some(Bound {
                    lower: BoundValue::Integer(9_007_199_254_740_993),
                    upper: BoundValue::Integer(9_007_199_254_740_994)
                }),
                ..
            }
        ));
        assert!(matches!(
            &attributes[1].ty,
            TypeRef::Aggregate {
                kind: AggregateKind::Array,
                bound: Some(Bound {
                    lower: BoundValue::Integer(i64::MIN),
                    upper: BoundValue::Integer(-9_223_372_036_854_775_807)
                }),
                ..
            }
        ));
    }

    #[test]
    fn width_and_precision_expressions_reject_invalid_constants() {
        for ty in [
            "REAL(0)",
            "REAL(-1)",
            "REAL(?)",
            "STRING(1.5)",
            "BINARY(0)",
            "STRING(2**128)",
            "BINARY(4 DIV 0)",
        ] {
            let source = format!(
                "SCHEMA s; ENTITY item; attr : {ty}; END_ENTITY; END_SCHEMA;"
            );
            let tree = SyntaxTree::parse(&source).unwrap();
            assert!(IR::from_syntax_tree(&tree).is_err(), "{ty}");
        }
        let source = "SCHEMA s; CONSTANT a : INTEGER := b; b : INTEGER := a; END_CONSTANT; TYPE text = STRING(a); END_TYPE; END_SCHEMA;";
        let tree = SyntaxTree::parse(source).unwrap();
        assert!(matches!(
            IR::from_syntax_tree(&tree),
            Err(crate::ir::SemanticError::CyclicConstant(_))
        ));
    }

    #[test]
    fn constant_indeterminate_and_divisor_signed_remainders() {
        use super::{Bound, BoundValue, TypeRef};
        let source = "SCHEMA s; CONSTANT limit : INTEGER := ?; END_CONSTANT; ENTITY item; a : LIST [(-7 DIV 3)+3:limit] OF INTEGER; b : LIST [(-7 MOD 3):7 MOD -3 + 5] OF INTEGER; END_ENTITY; END_SCHEMA;";
        let tree = SyntaxTree::parse(source).unwrap();
        let ir = IR::from_syntax_tree(&tree).unwrap();
        let attributes = &ir.schemas[0].entities[0].attributes;
        assert!(matches!(
            &attributes[0].ty,
            TypeRef::Aggregate {
                bound: Some(Bound {
                    lower: BoundValue::Integer(0),
                    upper: BoundValue::Unbounded
                }),
                ..
            }
        ));
        assert!(matches!(
            &attributes[1].ty,
            TypeRef::Aggregate {
                bound: Some(Bound {
                    lower: BoundValue::Integer(2),
                    upper: BoundValue::Integer(3)
                }),
                ..
            }
        ));
    }

    #[test]
    fn attribute_aliases_keep_original_visibility_and_wire_identity() {
        use super::{BoundValue, SimpleType, TypeRef, Width};
        let source = r"SCHEMA s;
          CONSTANT n : INTEGER := 3; END_CONSTANT;
          ENTITY base; n : INTEGER; END_ENTITY;
          ENTITY shadow SUBTYPE OF (base); text : STRING(n); END_ENTITY;
          ENTITY renamed_branch SUBTYPE OF (base);
            SELF\base.n RENAMED length_hint : INTEGER;
            text : STRING(n);
            alias_text : STRING(length_hint);
          END_ENTITY;
        END_SCHEMA;";
        let tree = SyntaxTree::parse(source).unwrap();
        let ir = IR::from_syntax_tree(&tree).unwrap();
        let shadow = &ir.schemas[0].entities[1].attributes[0].ty;
        let original = &ir.schemas[0].entities[2].attributes[0].ty;
        let alias = &ir.schemas[0].entities[2].attributes[1].ty;
        assert!(matches!(
            shadow,
            TypeRef::SimpleType(SimpleType::String {
                width: Some(Width {
                    count: BoundValue::Dynamic(_),
                    ..
                })
            })
        ));
        assert_eq!(original, shadow);
        assert_eq!(alias, original);
    }

    #[test]
    fn invalid_static_bounds_are_semantic_errors() {
        for ty in [
            "LIST [-1:3] OF INTEGER",
            "SET [4:3] OF INTEGER",
            "BAG [?:4] OF INTEGER",
            "ARRAY [0:?] OF INTEGER",
            "LIST [0:9223372036854775808] OF INTEGER",
            "LIST [0:2**128] OF INTEGER",
            "LIST [0:1.5] OF INTEGER",
        ] {
            let input = format!(
                "SCHEMA s; ENTITY item; values : {ty}; END_ENTITY; END_SCHEMA;"
            );
            let tree = SyntaxTree::parse(&input).unwrap();
            assert!(IR::from_syntax_tree(&tree).is_err(), "{ty}");
        }
    }

    #[test]
    fn alias_cycles_fail_instead_of_looping() {
        for input in [
            "SCHEMA s; TYPE a = a; END_TYPE; END_SCHEMA;",
            "SCHEMA s; TYPE a = b; END_TYPE; TYPE b = a; END_TYPE; END_SCHEMA;",
        ] {
            let tree = SyntaxTree::parse(input).unwrap();
            assert!(matches!(
                IR::from_syntax_tree(&tree),
                Err(SemanticError::CyclicTypeAlias(_))
            ));
        }
    }

    #[test]
    fn acyclic_alias_chains_are_valid() {
        let tree = SyntaxTree::parse("SCHEMA s; TYPE a = b; END_TYPE; TYPE b = c; END_TYPE; TYPE c = INTEGER; END_TYPE; END_SCHEMA;").unwrap();
        assert!(IR::from_syntax_tree(&tree).is_ok());
    }
}
