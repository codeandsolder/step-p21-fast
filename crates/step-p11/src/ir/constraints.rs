//! Partial complex entities described in ISO-10303-11 Annex B

use super::{Instantiables, Namespace, Path, Scope, SemanticError, SyntaxTree};
use crate::ast;
use std::collections::{BTreeSet, HashMap, HashSet, hash_map::Entry};

/// Expression appears in `SUBTYPE_CONSTRAINT` with resolved [Path]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConstraintExpr {
    Reference(Path),
    AndOr(Vec<Self>),
    And(Vec<Self>),
    OneOf(Vec<Self>),
}

impl ConstraintExpr {
    /// Check if `path` occurs in this expression
    #[must_use = "the returned predicate determines whether the constraint contains the path"]
    pub fn is_in(&self, path: &Path) -> bool {
        use ConstraintExpr::{And, AndOr, OneOf, Reference};
        match self {
            Reference(p) => p == path,
            AndOr(exprs) | And(exprs) | OneOf(exprs) => {
                exprs.iter().any(|expr| expr.is_in(path))
            }
        }
    }

    #[must_use = "the returned constraint contains the combined alternatives"]
    pub fn andor(mut self, rhs: Self) -> Self {
        self.andor_mut(rhs);
        self
    }

    pub fn andor_mut(&mut self, rhs: Self) {
        use ConstraintExpr::AndOr;
        match (self, rhs) {
            (AndOr(a), AndOr(mut b)) => {
                a.append(&mut b);
            }
            (AndOr(a), b) => {
                a.push(b);
            }
            (a, b @ AndOr(_)) => {
                let s = std::mem::replace(a, b);
                match a {
                    AndOr(factors) => factors.insert(0, s),
                    _ => unreachable!(),
                }
            }
            (a, b) => {
                let s = std::mem::replace(a, AndOr(vec![b]));
                match a {
                    AndOr(factors) => factors.insert(0, s),
                    _ => unreachable!(),
                }
            }
        }
    }

    ///
    /// # Errors
    /// Returns a semantic analysis error if types, entities, or constraints
    /// cannot be resolved.
    pub fn from_ast_expr(
        ns: &Namespace,
        scope: &Scope,
        expr: &ast::SuperTypeExpression,
    ) -> Result<Self, SemanticError> {
        use ast::SuperTypeExpression::{And, AndOr, OneOf, Reference};
        Ok(match expr {
            Reference(name) => {
                Self::Reference(ns.resolve_entity(scope, name)?.0)
            }
            AndOr { factors } => Self::AndOr(
                factors
                    .iter()
                    .map(|f| Self::from_ast_expr(ns, scope, f))
                    .collect::<Result<Vec<Self>, SemanticError>>()?,
            ),
            And { terms } => Self::And(
                terms
                    .iter()
                    .map(|f| Self::from_ast_expr(ns, scope, f))
                    .collect::<Result<Vec<Self>, SemanticError>>()?,
            ),
            OneOf { exprs } => Self::OneOf(
                exprs
                    .iter()
                    .map(|f| Self::from_ast_expr(ns, scope, f))
                    .collect::<Result<Vec<Self>, SemanticError>>()?,
            ),
        })
    }

    fn validate_references(
        &self,
        supertype: &Path,
        direct_subtypes: &[Path],
    ) -> Result<(), SemanticError> {
        match self {
            Self::Reference(path) if !direct_subtypes.contains(path) => {
                Err(SemanticError::InvalidConstraintSubtype {
                    supertype: supertype.clone(),
                    subtype: path.clone(),
                })
            }
            Self::Reference(_) => Ok(()),
            Self::And(children)
            | Self::AndOr(children)
            | Self::OneOf(children) => {
                for child in children {
                    child.validate_references(supertype, direct_subtypes)?;
                }
                Ok(())
            }
        }
    }

    // A singleton can arise from a union only if one operand is a
    // singleton, and from a product only if all operands admit that same
    // singleton. Avoid expanding the exponentially many larger sets.
    fn singleton_indices(
        &self,
        ns: &Namespace,
    ) -> Result<BTreeSet<usize>, SemanticError> {
        match self {
            Self::Reference(path) => Ok(BTreeSet::from([ns.get(path)?.1])),
            Self::AndOr(factors) | Self::OneOf(factors) => {
                let mut result = BTreeSet::new();
                for factor in factors {
                    result.extend(factor.singleton_indices(ns)?);
                }
                Ok(result)
            }
            Self::And(factors) => {
                let mut factors = factors.iter();
                let Some(first) = factors.next() else {
                    return Ok(BTreeSet::new());
                };
                let mut result = first.singleton_indices(ns)?;
                for factor in factors {
                    let allowed = factor.singleton_indices(ns)?;
                    result.retain(|index| allowed.contains(index));
                }
                Ok(result)
            }
        }
    }

    /// Evaluate the expresion into a list of instantiables
    ///
    /// # Errors
    /// Returns a semantic analysis error if types, entities, or constraints
    /// cannot be resolved.
    pub fn as_instantiables(
        &self,
        ns: &Namespace,
    ) -> Result<Vec<Vec<Path>>, SemanticError> {
        let is = Instantiables::from_constraint_expr(ns, self)?;
        is.as_path(ns)
    }
}

/// Global constraints in EXPRESS components, kept in symbolic form.
///
/// Code generation retains all direct subtypes for projections and the
/// symbolic rule for validating combinations. Full enumeration is opt-in.
#[derive(Debug, PartialEq, Eq)]
pub struct Constraints {
    expressions: HashMap<Path, ConstraintExpr>,
    direct_subtypes: HashMap<Path, Vec<Path>>,
    abstract_entities: HashSet<Path>,
    total_over: HashMap<Path, Vec<Vec<Path>>>,
}

// Execute b), c), and d) steps of the algorithm described in the section B.3
//
// - Step a) has been done while namespace creation.
//
///
/// # Errors
/// Returns a semantic analysis error if types, entities, or constraints cannot
/// be resolved.
pub fn gather_constraint_expr(
    ns: &Namespace,
    st: &SyntaxTree,
) -> Result<HashMap<Path, ConstraintExpr>, SemanticError> {
    gather_with_edges(ns, st, &inheritance_edges(ns, st)?)
}

fn gather_with_edges(
    ns: &Namespace,
    st: &SyntaxTree,
    super_to_sub: &HashMap<Path, Vec<Path>>,
) -> Result<HashMap<Path, ConstraintExpr>, SemanticError> {
    let root = Scope::root();
    let mut exprs: HashMap<Path, ConstraintExpr> = HashMap::new();

    // b) Convert `SUPERTYPE OF` into `SUBTYPE_CONSTRAINT`
    //
    // Be sure that `SUPERTYPE OF` declaration with complex constraint
    // using `ONEOF`, `AND` and `ANDOR` are deprecated:
    //
    // ISO-10303-11 (2004, en) Page 56, Note 1
    // > In order that existing schemas remain valid,
    // > the declaration of subtype/supertype constraints
    // > that use the keywords ONEOF, ANDOR, or AND within
    // > the declaration of an entity, as described in this sub-clause,
    // > remains valid under this edition 2 of EXPRESS.
    // > However, its use is deprecated, and its removal is planned
    // > in future editions. The use of the subtype constraint (see 9.7)
    // > is encouraged instead.
    //
    for schema in &st.schemas {
        let scope = root.schema(&schema.name);
        for entity in &schema.entities {
            if let Some(
                ast::Constraint::SuperTypeRule(expr)
                | ast::Constraint::AbstractSuperType(Some(expr)),
            ) = &entity.constraint
            {
                let result = exprs.insert(
                    Path::entity(&scope, &entity.name),
                    ConstraintExpr::from_ast_expr(ns, &scope, expr)?,
                );
                // This insert must be first time unless same ENTITY
                // declaration exists
                if result.is_some() {
                    return Err(SemanticError::DuplicatedDeclaration(
                        Path::entity(&scope, &entity.name),
                    ));
                }
            }
        }
    }

    // d) Combine `SUBTYPE_CONSTRAINT` into single expression by `ANDOR`
    //
    // The step d) is done before c) because c) have to look up all
    // `SUBTYPE_CONSTRAINT`. New `SUBTYPE_CONSTRAINT` introduced in the step
    // c) will be merged while c).
    //
    for schema in &st.schemas {
        let scope = root.schema(&schema.name);
        for constraint in &schema.subtype_constraints {
            if let Some(expr) = &constraint.expr {
                let (path, _index) =
                    ns.resolve_entity(&scope, &constraint.entity)?;
                let expr = ConstraintExpr::from_ast_expr(ns, &scope, expr)?;
                match exprs.entry(path) {
                    Entry::Occupied(mut e) => {
                        e.get_mut().andor_mut(expr);
                    }
                    Entry::Vacant(e) => {
                        e.insert(expr);
                    }
                }
            }
        }
    }

    // c) Add default constraint (described in 9.2.5.6),
    //    i.e. convert `SUBTYPE OF` into `SUBTYPE_CONSTRAINT`
    //
    // We'd like to list up subtypes for each supertype,
    // but `SUBTYPE OF` description exists on subtype's `ENTITY` declaration.
    //
    // c-1) Thus, we first read every ENTITY to gather sub- to super-type
    // dependencies,
    // c-2) and reverse it.
    for (sup, expression) in &exprs {
        expression.validate_references(
            sup,
            super_to_sub.get(sup).map_or(&[], Vec::as_slice),
        )?;
    }
    for (sup, subs) in super_to_sub {
        match exprs.entry(sup.clone()) {
            Entry::Occupied(mut e) => {
                // Gather subtype does not occur in other `SUBTYPE_CONSTRAINT`
                let subs: Vec<ConstraintExpr> = subs
                    .iter()
                    .filter(|sub| !e.get().is_in(sub))
                    .cloned()
                    .map(ConstraintExpr::Reference)
                    .collect();
                if !subs.is_empty() {
                    e.get_mut().andor_mut(ConstraintExpr::AndOr(subs));
                }
            }
            Entry::Vacant(e) => {
                // No `SUBTYPE_CONSTRAINT` for this supertype
                let subs = subs
                    .iter()
                    .cloned()
                    .map(ConstraintExpr::Reference)
                    .collect();
                e.insert(ConstraintExpr::AndOr(subs));
            }
        }
    }

    Ok(exprs)
}

/// Build the inheritance graph and validate it without recursive traversal.
/// The namespace supplies stable declaration indices; type indices simply have
/// no inheritance edges. Return the reversed graph used by default ANDOR.
pub(super) fn inheritance_edges(
    ns: &Namespace,
    st: &SyntaxTree,
) -> Result<HashMap<Path, Vec<Path>>, SemanticError> {
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Visit {
        New,
        Active,
        Done,
    }

    let mut edges = vec![Vec::new(); ns.len()];
    let mut reverse = HashMap::<Path, Vec<Path>>::new();
    let root = Scope::root();
    for schema in &st.schemas {
        let scope = root.schema(&schema.name);
        for entity in &schema.entities {
            let (path, index) = ns.resolve_entity(&scope, &entity.name)?;
            if let Some(supertypes) = &entity.subtype_of {
                for name in &supertypes.entity_references {
                    let (supertype, parent) =
                        ns.resolve_entity(&scope, name)?;
                    if edges[index].contains(&parent) {
                        return Err(SemanticError::DuplicateSupertype {
                            entity: path,
                            supertype,
                        });
                    }
                    edges[index].push(parent);
                    reverse.entry(supertype).or_default().push(path.clone());
                }
            }
        }
    }

    let mut visits = vec![Visit::New; edges.len()];
    let mut stack = Vec::new();
    for start in 0..edges.len() {
        if visits[start] != Visit::New {
            continue;
        }
        visits[start] = Visit::Active;
        stack.push((start, edges[start].iter()));
        while let Some((node, parents)) = stack.last_mut() {
            if let Some(&parent) = parents.next() {
                match visits[parent] {
                    Visit::New => {
                        visits[parent] = Visit::Active;
                        stack.push((parent, edges[parent].iter()));
                    }
                    Visit::Active => {
                        return Err(SemanticError::CyclicInheritance(
                            ns.at(parent)?.0.clone(),
                        ));
                    }
                    Visit::Done => {}
                }
            } else {
                visits[*node] = Visit::Done;
                stack.pop();
            }
        }
    }
    Ok(reverse)
}

impl Constraints {
    ///
    /// # Errors
    /// Returns a semantic analysis error if types, entities, or constraints
    /// cannot be resolved.
    pub fn new(ns: &Namespace, st: &SyntaxTree) -> Result<Self, SemanticError> {
        let direct_subtypes = inheritance_edges(ns, st)?;
        let expressions = gather_with_edges(ns, st, &direct_subtypes)?;
        let mut abstract_entities = HashSet::new();
        let mut total_over = HashMap::<_, Vec<Vec<Path>>>::new();
        let root = Scope::root();
        for schema in &st.schemas {
            let scope = root.schema(&schema.name);
            for entity in &schema.entities {
                if matches!(
                    entity.constraint,
                    Some(
                        ast::Constraint::AbstractEntity
                            | ast::Constraint::AbstractSuperType(_)
                    )
                ) {
                    abstract_entities
                        .insert(Path::entity(&scope, &entity.name));
                }
            }
            for constraint in &schema.subtype_constraints {
                let (path, _) =
                    ns.resolve_entity(&scope, &constraint.entity)?;
                if constraint.is_abstract {
                    abstract_entities.insert(path.clone());
                }
                if let Some(names) = &constraint.total_over {
                    let group = names
                        .iter()
                        .map(|name| {
                            ns.resolve_entity(&scope, name)
                                .map(|(path, _)| path)
                        })
                        .collect::<Result<Vec<_>, _>>()?;
                    for subtype in &group {
                        if !direct_subtypes
                            .get(&path)
                            .is_some_and(|children| children.contains(subtype))
                        {
                            return Err(
                                SemanticError::InvalidConstraintSubtype {
                                    supertype: path,
                                    subtype: subtype.clone(),
                                },
                            );
                        }
                    }
                    total_over.entry(path).or_default().push(group);
                }
            }
        }
        Ok(Self {
            expressions,
            direct_subtypes,
            abstract_entities,
            total_over,
        })
    }

    #[must_use = "the returned declarations define all possible subtype projections"]
    pub fn direct_subtypes(&self, path: &Path) -> &[Path] {
        self.direct_subtypes.get(path).map_or(&[], Vec::as_slice)
    }

    #[must_use = "abstract declarations cannot be instantiated alone"]
    pub fn is_abstract(&self, path: &Path) -> bool {
        self.abstract_entities.contains(path)
    }

    #[must_use = "the returned groups constrain subtype coverage"]
    pub fn total_over(&self, path: &Path) -> &[Vec<Path>] {
        self.total_over.get(path).map_or(&[], Vec::as_slice)
    }

    /// The symbolic subtype expression, including multi-component alternatives.
    #[must_use = "the returned expression describes the subtype combinations"]
    pub fn expression(&self, path: &Path) -> Option<&ConstraintExpr> {
        self.expressions.get(path)
    }

    /// Enumerate every legal nonempty subtype combination on demand.
    ///
    /// # Errors
    /// Returns an error if a declaration in the expression cannot be resolved.
    pub fn instantiables(
        &self,
        ns: &Namespace,
        path: &Path,
    ) -> Result<Option<Vec<Vec<Path>>>, SemanticError> {
        self.expression(path)
            .map(|expr| expr.as_instantiables(ns))
            .transpose()
    }

    /// Individually instantiable subtypes in namespace order, without
    /// enumerating multi-component alternatives.
    ///
    /// # Errors
    /// Returns an error if a declaration in the expression cannot be resolved.
    pub fn singletons(
        &self,
        ns: &Namespace,
        path: &Path,
    ) -> Result<Vec<Path>, SemanticError> {
        let Some(expr) = self.expression(path) else {
            return Ok(Vec::new());
        };
        expr.singleton_indices(ns)?
            .into_iter()
            .map(|index| Ok(ns.at(index)?.0.clone()))
            .collect()
    }

    #[must_use = "the returned predicate determines whether the path declares a supertype"]
    pub fn is_supertype(&self, path: &Path) -> bool {
        !self.direct_subtypes(path).is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constraint_expr_is_in() {
        let root = Scope::root();
        let a = ConstraintExpr::Reference(Path::entity(&root, "a"));
        assert!(a.is_in(&Path::entity(&root, "a")));
        assert!(!a.is_in(&Path::entity(&root, "b")));
    }

    #[test]
    fn rejects_invalid_inheritance_before_codegen() {
        use crate::ir::IR;
        for source in [
            "SCHEMA s; ENTITY a SUBTYPE OF (a); END_ENTITY; END_SCHEMA;",
            "SCHEMA s; ENTITY a SUBTYPE OF (b); END_ENTITY; ENTITY b SUBTYPE OF (a); END_ENTITY; END_SCHEMA;",
        ] {
            let tree = SyntaxTree::parse(source).unwrap();
            assert!(matches!(
                IR::from_syntax_tree(&tree),
                Err(SemanticError::CyclicInheritance(_))
            ));
        }
        let tree = SyntaxTree::parse("SCHEMA s; ENTITY a; END_ENTITY; ENTITY b SUBTYPE OF (a,a); END_ENTITY; END_SCHEMA;").unwrap();
        assert!(matches!(
            IR::from_syntax_tree(&tree),
            Err(SemanticError::DuplicateSupertype { .. })
        ));
        for source in [
            "SCHEMA s; TYPE a = INTEGER; END_TYPE; ENTITY b SUBTYPE OF (a); END_ENTITY; END_SCHEMA;",
            "SCHEMA s; TYPE a = INTEGER; END_TYPE; ENTITY b SUPERTYPE OF (a); END_ENTITY; END_SCHEMA;",
            "SCHEMA s; TYPE a = INTEGER; END_TYPE; ENTITY b; END_ENTITY; SUBTYPE_CONSTRAINT c FOR a; b; END_SUBTYPE_CONSTRAINT; END_SCHEMA;",
        ] {
            let tree = SyntaxTree::parse(source).unwrap();
            assert!(matches!(
                IR::from_syntax_tree(&tree),
                Err(SemanticError::ExpectedEntity(_))
            ));
        }
    }

    #[test]
    fn constraints_may_only_reference_direct_subtypes() {
        for source in [
            "SCHEMA s; ENTITY a SUPERTYPE OF (b); END_ENTITY; ENTITY b; END_ENTITY; END_SCHEMA;",
            "SCHEMA s; ENTITY a SUPERTYPE OF (c); END_ENTITY; ENTITY b SUBTYPE OF (a); END_ENTITY; ENTITY c SUBTYPE OF (b); END_ENTITY; END_SCHEMA;",
            "SCHEMA s; ENTITY a; END_ENTITY; ENTITY b; END_ENTITY; SUBTYPE_CONSTRAINT coverage FOR a; TOTAL_OVER(b); END_SUBTYPE_CONSTRAINT; END_SCHEMA;",
        ] {
            let tree = SyntaxTree::parse(source).unwrap();
            assert!(matches!(
                crate::ir::IR::from_syntax_tree(&tree),
                Err(SemanticError::InvalidConstraintSubtype { .. })
            ));
        }
    }

    #[test]
    fn singleton_projection_matches_full_combinations_for_nested_expressions() {
        let tree = SyntaxTree::parse("SCHEMA s; ENTITY a; END_ENTITY; ENTITY b; END_ENTITY; ENTITY c; END_ENTITY; END_SCHEMA;").unwrap();
        let ns = Namespace::new(&tree).unwrap();
        let scope = Scope::root().schema("s");
        let a = ConstraintExpr::Reference(Path::entity(&scope, "a"));
        let b = ConstraintExpr::Reference(Path::entity(&scope, "b"));
        let c = ConstraintExpr::Reference(Path::entity(&scope, "c"));
        let expressions = [
            a.clone(),
            ConstraintExpr::And(vec![a.clone(), b.clone()]),
            ConstraintExpr::AndOr(vec![a.clone(), b.clone()]),
            ConstraintExpr::OneOf(vec![a.clone(), c.clone()]),
            ConstraintExpr::And(vec![a.clone(), a]),
            ConstraintExpr::AndOr(vec![b, c]),
        ];
        for left in &expressions {
            for right in &expressions {
                for expr in [
                    ConstraintExpr::And(vec![left.clone(), right.clone()]),
                    ConstraintExpr::AndOr(vec![left.clone(), right.clone()]),
                    ConstraintExpr::OneOf(vec![left.clone(), right.clone()]),
                ] {
                    let expected: BTreeSet<_> = expr
                        .as_instantiables(&ns)
                        .unwrap()
                        .into_iter()
                        .filter(|paths| paths.len() == 1)
                        .flatten()
                        .map(|path| ns.get(&path).unwrap().1)
                        .collect();
                    assert_eq!(expr.singleton_indices(&ns).unwrap(), expected);
                }
            }
        }
    }

    #[test]
    fn wide_subtype_hierarchy_does_not_expand_all_combinations() {
        use std::fmt::Write as _;
        let mut source = String::from("SCHEMA s; ENTITY base; END_ENTITY;");
        for index in 0..80 {
            write!(
                source,
                "ENTITY child{index} SUBTYPE OF (base); END_ENTITY;"
            )
            .unwrap();
        }
        source.push_str("END_SCHEMA;");
        let tree = SyntaxTree::parse(&source).unwrap();
        let ns = Namespace::new(&tree).unwrap();
        let constraints = Constraints::new(&ns, &tree).unwrap();
        let path = Path::entity(&Scope::root().schema("s"), "base");
        assert_eq!(constraints.singletons(&ns, &path).unwrap().len(), 80);
        let ir = crate::ir::IR::from_syntax_tree(&tree).unwrap();
        let base = &ir.schemas[0].entities[0];
        assert_eq!(base.constraints.len(), 80);
        assert!(
            matches!(&base.subtype_constraint, Some(ConstraintExpr::AndOr(parts)) if parts.len() == 80)
        );
    }

    #[test]
    fn constraint_expr_andor() {
        let root = Scope::root();
        // a ANDOR b
        let a = ConstraintExpr::Reference(Path::entity(&root, "a"));
        let b = ConstraintExpr::Reference(Path::entity(&root, "b"));
        assert_eq!(
            a.clone().andor(b.clone()),
            ConstraintExpr::AndOr(vec![a, b])
        );

        // (a ANDOR b) ANDOR c
        let a = ConstraintExpr::Reference(Path::entity(&root, "a"));
        let b = ConstraintExpr::Reference(Path::entity(&root, "b"));
        let c = ConstraintExpr::Reference(Path::entity(&root, "c"));
        let ab = a.clone().andor(b.clone());
        assert_eq!(ab.andor(c.clone()), ConstraintExpr::AndOr(vec![a, b, c]));
    }

    /// Based on `ONEOF` example in ISO-10303-11
    const PET: &str = r"
    SCHEMA test_schema;
      ENTITY pet;
        name : pet_name;
      END_ENTITY;

      SUBTYPE_CONSTRAINT separate_species FOR pet;
        ABSTRACT SUPERTYPE;
        ONEOF(cat, rabbit, dog);
      END_SUBTYPE_CONSTRAINT;

      ENTITY cat SUBTYPE OF (pet);
      END_ENTITY;

      ENTITY rabbit SUBTYPE OF (pet);
      END_ENTITY;

      ENTITY dog SUBTYPE OF (pet);
      END_ENTITY;
    END_SCHEMA;
    ";

    /// Based on `ANDOR` example in ISO-10303-11
    const PERSON_ANDOR: &str = r"
    SCHEMA test_schema;
      ENTITY person SUPERTYPE OF (employee ANDOR student);
      END_ENTITY;

      ENTITY employee SUBTYPE OF (person);
      END_ENTITY;

      ENTITY student SUBTYPE OF (person);
      END_ENTITY;
    END_SCHEMA;
    ";

    /// Based on `AND` example in ISO-10303-11
    const PERSON_AND: &str = r"
    SCHEMA test_schema;
      ENTITY person
        SUPERTYPE OF (
          ONEOF(male,female) AND ONEOF(citizen,alien)
        );
      END_ENTITY;

      ENTITY male SUBTYPE OF (person);
      END_ENTITY;

      ENTITY female SUBTYPE OF (person);
      END_ENTITY;

      ENTITY citizen SUBTYPE OF (person);
      END_ENTITY;

      ENTITY alien SUBTYPE OF (person);
      END_ENTITY;
    END_SCHEMA;
    ";

    /// Based on `AND` example in ISO-10303-11
    const PERSON_AND_SEPARATE: &str = r"
    SCHEMA test_schema;
      ENTITY person;
      END_ENTITY;

      ENTITY male SUBTYPE OF (person);
      END_ENTITY;

      ENTITY female SUBTYPE OF (person);
      END_ENTITY;

      ENTITY citizen SUBTYPE OF (person);
      END_ENTITY;

      ENTITY alien SUBTYPE OF (person);
      END_ENTITY;

      SUBTYPE_CONSTRAINT person_prop FOR person;
        ONEOF(male, female) AND ONEOF(citizen, alien);
      END_SUBTYPE_CONSTRAINT;
    END_SCHEMA;
    ";

    /// Based on default constraint example in ISO-10303-11
    const PERSON_DEFAULT: &str = r"
    SCHEMA test_schema;
      ENTITY person;
      END_ENTITY;

      ENTITY employee SUBTYPE OF (person);
      END_ENTITY;

      ENTITY student SUBTYPE OF (person);
      END_ENTITY;
    END_SCHEMA;
    ";

    /// Based on default constraint example in ISO-10303-11
    const PERSON_ANDOR_SEPARATE: &str = r"
    SCHEMA test_schema;
      ENTITY person;
      END_ENTITY;

      ENTITY employee SUBTYPE OF (person);
      END_ENTITY;

      ENTITY student SUBTYPE OF (person);
      END_ENTITY;

      SUBTYPE_CONSTRAINT person_prop FOR person;
        employee ANDOR student;
      END_SUBTYPE_CONSTRAINT;
    END_SCHEMA;
    ";

    /// Example for using `SUPERTYPE OF` declaration
    const SUPERTYPE_OF: &str = r"
    SCHEMA test_schema;
      ENTITY base SUPERTYPE OF (ONEOF (sub1, sub2));
        x: REAL;
      END_ENTITY;

      ENTITY sub1 SUBTYPE OF (base);
        y1: REAL;
      END_ENTITY;

      ENTITY sub2 SUBTYPE OF (base);
        y2: REAL;
      END_ENTITY;
    END_SCHEMA;
    ";

    #[test]
    fn gather_constraint_expr_pet() {
        let st = ast::SyntaxTree::parse(PET).unwrap();
        let ns = Namespace::new(&st).unwrap();
        let exprs = gather_constraint_expr(&ns, &st).unwrap();
        let scope = Scope::root().schema("test_schema");
        let pet = Path::entity(&scope, "pet");
        assert_eq!(
            exprs,
            maplit::hashmap! {
                pet => ConstraintExpr::OneOf(vec![
                    ConstraintExpr::Reference(Path::entity(&scope, "cat")),
                    ConstraintExpr::Reference(Path::entity(&scope, "rabbit")),
                    ConstraintExpr::Reference(Path::entity(&scope, "dog")),
                ])
            }
        );
    }

    #[test]
    fn gather_constraint_expr_person_andor() {
        let st = ast::SyntaxTree::parse(PERSON_ANDOR).unwrap();
        let ns = Namespace::new(&st).unwrap();
        let exprs = gather_constraint_expr(&ns, &st).unwrap();
        let scope = Scope::root().schema("test_schema");
        let person = Path::entity(&scope, "person");
        assert_eq!(
            exprs,
            maplit::hashmap! {
                person => ConstraintExpr::AndOr(vec![
                    ConstraintExpr::Reference(Path::entity(&scope, "employee")),
                    ConstraintExpr::Reference(Path::entity(&scope, "student")),
                ])
            }
        );
    }

    #[test]
    fn gather_constraint_expr_person_explicit() {
        let st = ast::SyntaxTree::parse(PERSON_ANDOR_SEPARATE).unwrap();
        let ns = Namespace::new(&st).unwrap();
        let exprs = gather_constraint_expr(&ns, &st).unwrap();
        let scope = Scope::root().schema("test_schema");
        let person = Path::entity(&scope, "person");
        assert_eq!(
            exprs,
            maplit::hashmap! {
                person => ConstraintExpr::AndOr(vec![
                    ConstraintExpr::Reference(Path::entity(&scope, "employee")),
                    ConstraintExpr::Reference(Path::entity(&scope, "student")),
                ])
            }
        );
    }

    #[test]
    fn gather_constraint_expr_person_default() {
        let st = ast::SyntaxTree::parse(PERSON_DEFAULT).unwrap();
        let ns = Namespace::new(&st).unwrap();
        let exprs = gather_constraint_expr(&ns, &st).unwrap();
        let scope = Scope::root().schema("test_schema");
        let person = Path::entity(&scope, "person");
        assert_eq!(
            exprs,
            maplit::hashmap! {
                person => ConstraintExpr::AndOr(vec![
                    ConstraintExpr::Reference(Path::entity(&scope, "employee")),
                    ConstraintExpr::Reference(Path::entity(&scope, "student")),
                ])
            }
        );
    }

    #[test]
    fn gather_constraint_expr_person_and() {
        let st = ast::SyntaxTree::parse(PERSON_AND).unwrap();
        let ns = Namespace::new(&st).unwrap();
        let exprs = gather_constraint_expr(&ns, &st).unwrap();
        let scope = Scope::root().schema("test_schema");
        let person = Path::entity(&scope, "person");
        assert_eq!(
            exprs,
            maplit::hashmap! {
                person => ConstraintExpr::And(vec![
                    ConstraintExpr::OneOf(vec![
                        ConstraintExpr::Reference(Path::entity(&scope, "male")),
                        ConstraintExpr::Reference(Path::entity(&scope, "female")),
                    ]),
                    ConstraintExpr::OneOf(vec![
                        ConstraintExpr::Reference(Path::entity(&scope, "citizen")),
                        ConstraintExpr::Reference(Path::entity(&scope, "alien")),
                    ]),
                ])
            }
        );
    }

    #[test]
    fn gather_constraint_expr_person_and_separate() {
        let st = ast::SyntaxTree::parse(PERSON_AND_SEPARATE).unwrap();
        let ns = Namespace::new(&st).unwrap();
        let exprs = gather_constraint_expr(&ns, &st).unwrap();
        let scope = Scope::root().schema("test_schema");
        let person = Path::entity(&scope, "person");
        assert_eq!(
            exprs,
            maplit::hashmap! {
                person => ConstraintExpr::And(vec![
                    ConstraintExpr::OneOf(vec![
                        ConstraintExpr::Reference(Path::entity(&scope, "male")),
                        ConstraintExpr::Reference(Path::entity(&scope, "female")),
                    ]),
                    ConstraintExpr::OneOf(vec![
                        ConstraintExpr::Reference(Path::entity(&scope, "citizen")),
                        ConstraintExpr::Reference(Path::entity(&scope, "alien")),
                    ]),
                ])
            }
        );
    }

    #[test]
    fn constraint_oneof() {
        let st = ast::SyntaxTree::parse(PET).unwrap();
        let ns = Namespace::new(&st).unwrap();
        let c = Constraints::new(&ns, &st).unwrap();
        let scope = Scope::root().schema("test_schema");
        let path = Path::entity(&scope, "pet");
        let expected = vec![
            vec![Path::entity(&scope, "cat")],
            vec![Path::entity(&scope, "rabbit")],
            vec![Path::entity(&scope, "dog")],
        ];
        assert_eq!(
            c.instantiables(&ns, &path).unwrap(),
            Some(expected.clone())
        );
        let singletons: Vec<_> = expected
            .into_iter()
            .filter(|part| part.len() == 1)
            .flatten()
            .collect();
        assert_eq!(c.singletons(&ns, &path).unwrap(), singletons);
    }

    #[test]
    fn supertype_of_oneof() {
        let st = ast::SyntaxTree::parse(SUPERTYPE_OF).unwrap();
        let ns = Namespace::new(&st).unwrap();
        let c = Constraints::new(&ns, &st).unwrap();
        let scope = Scope::root().schema("test_schema");
        let path = Path::entity(&scope, "base");
        let expected = vec![
            vec![Path::entity(&scope, "sub1")],
            vec![Path::entity(&scope, "sub2")],
        ];
        assert_eq!(
            c.instantiables(&ns, &path).unwrap(),
            Some(expected.clone())
        );
        let singletons: Vec<_> = expected
            .into_iter()
            .filter(|part| part.len() == 1)
            .flatten()
            .collect();
        assert_eq!(c.singletons(&ns, &path).unwrap(), singletons);
    }

    #[test]
    fn supertype_of_andor() {
        let st = ast::SyntaxTree::parse(PERSON_ANDOR).unwrap();
        let ns = Namespace::new(&st).unwrap();
        let c = Constraints::new(&ns, &st).unwrap();
        let scope = Scope::root().schema("test_schema");
        let path = Path::entity(&scope, "person");
        let expected = vec![
            vec![Path::entity(&scope, "employee")],
            vec![Path::entity(&scope, "student")],
            vec![
                Path::entity(&scope, "employee"),
                Path::entity(&scope, "student"),
            ],
        ];
        assert_eq!(
            c.instantiables(&ns, &path).unwrap(),
            Some(expected.clone())
        );
        let singletons: Vec<_> = expected
            .into_iter()
            .filter(|part| part.len() == 1)
            .flatten()
            .collect();
        assert_eq!(c.singletons(&ns, &path).unwrap(), singletons);
    }

    #[test]
    fn supertype_of_and() {
        let st = ast::SyntaxTree::parse(PERSON_AND).unwrap();
        let ns = Namespace::new(&st).unwrap();
        let c = Constraints::new(&ns, &st).unwrap();
        let scope = Scope::root().schema("test_schema");
        let path = Path::entity(&scope, "person");
        let expected = vec![
            vec![
                Path::entity(&scope, "male"),
                Path::entity(&scope, "citizen"),
            ],
            vec![Path::entity(&scope, "male"), Path::entity(&scope, "alien")],
            vec![
                Path::entity(&scope, "female"),
                Path::entity(&scope, "citizen"),
            ],
            vec![
                Path::entity(&scope, "female"),
                Path::entity(&scope, "alien"),
            ],
        ];
        assert_eq!(
            c.instantiables(&ns, &path).unwrap(),
            Some(expected.clone())
        );
        let singletons: Vec<_> = expected
            .into_iter()
            .filter(|part| part.len() == 1)
            .flatten()
            .collect();
        assert_eq!(c.singletons(&ns, &path).unwrap(), singletons);
    }

    #[test]
    fn default_constraint() {
        let st = ast::SyntaxTree::parse(PERSON_DEFAULT).unwrap();
        let ns = Namespace::new(&st).unwrap();
        let c = Constraints::new(&ns, &st).unwrap();
        let scope = Scope::root().schema("test_schema");
        let path = Path::entity(&scope, "person");
        let expected = vec![
            vec![Path::entity(&scope, "employee")],
            vec![Path::entity(&scope, "student")],
            vec![
                Path::entity(&scope, "employee"),
                Path::entity(&scope, "student"),
            ],
        ];
        assert_eq!(
            c.instantiables(&ns, &path).unwrap(),
            Some(expected.clone())
        );
        let singletons: Vec<_> = expected
            .into_iter()
            .filter(|part| part.len() == 1)
            .flatten()
            .collect();
        assert_eq!(c.singletons(&ns, &path).unwrap(), singletons);
    }
}
