//! Structural specialization of explicit attribute domains. WHERE rules and
//! instance-dependent bound implication are deliberately not inferred here.
use super::{
    AggregateKind, Bound, BoundValue, Constraints, Legalize, Named, Namespace,
    Path, SemanticError, SimpleType, TypeDecl, TypeRef, Width,
};
use std::collections::HashSet;

enum Shape {
    Type(TypeRef),
    Enumeration(Path),
    Select(Vec<TypeRef>),
}

pub(super) fn compatible(
    ns: &Namespace,
    ss: &Constraints,
    original: &TypeRef,
    narrowed: &TypeRef,
) -> Result<bool, SemanticError> {
    Specialization {
        ns,
        ss,
        visited: HashSet::new(),
    }
    .compatible(original, narrowed)
}

struct Specialization<'a, 'st> {
    ns: &'a Namespace<'st>,
    ss: &'a Constraints,
    visited: HashSet<(TypeRef, TypeRef)>,
}

impl Specialization<'_, '_> {
    fn shape(&self, mut ty: TypeRef) -> Result<Shape, SemanticError> {
        let mut visited = HashSet::new();
        loop {
            let TypeRef::Named { scope, name, .. } = &ty else {
                return Ok(Shape::Type(ty));
            };
            let (path, index) = self.ns.resolve(scope, name)?;
            if !visited.insert(index) {
                return Err(SemanticError::CyclicTypeAlias(path));
            }
            let Named::Type(declaration) = self.ns.at(index)?.1 else {
                return Err(SemanticError::InvalidPath(path));
            };
            ty = match TypeDecl::legalize(self.ns, self.ss, scope, declaration)?
            {
                TypeDecl::Simple(simple) => TypeRef::SimpleType(simple.ty),
                TypeDecl::Rename(rename) => rename.ty,
                TypeDecl::Enumeration(_) => {
                    return Ok(Shape::Enumeration(path));
                }
                TypeDecl::Select(select) => {
                    return Ok(Shape::Select(select.types));
                }
            };
        }
    }

    fn compatible(
        &mut self,
        original: &TypeRef,
        narrowed: &TypeRef,
    ) -> Result<bool, SemanticError> {
        // Recursive aggregate definitions can revisit the same pair.
        // Every enclosing structural condition has already been checked
        // before descending to its element type.
        if original == narrowed
            || !self.visited.insert((original.clone(), narrowed.clone()))
        {
            return Ok(true);
        }
        let original_shape = self.shape(original.clone())?;
        if let Shape::Select(alternatives) = &original_shape {
            // A named alias may be a terminal alternative even when its
            // underlying type is another SELECT. Preserve that identity.
            if self.in_select(alternatives, narrowed)? {
                return Ok(true);
            }
            if let Shape::Select(narrowed) = self.shape(narrowed.clone())? {
                for candidate in &narrowed {
                    if !self.in_select(alternatives, candidate)? {
                        return Ok(false);
                    }
                }
                return Ok(true);
            }
            return Ok(false);
        }
        match (original_shape, self.shape(narrowed.clone())?) {
            (Shape::Enumeration(original), Shape::Enumeration(narrowed)) => {
                Ok(original == narrowed)
            }
            (Shape::Type(original), Shape::Type(narrowed)) => {
                self.type_compatible(&original, &narrowed)
            }
            (
                Shape::Type(original @ TypeRef::Entity { .. }),
                Shape::Select(alternatives),
            ) => {
                for candidate in &alternatives {
                    if !matches!(candidate, TypeRef::Entity { .. })
                        || !self.type_compatible(&original, candidate)?
                    {
                        return Ok(false);
                    }
                }
                Ok(true)
            }
            _ => Ok(false),
        }
    }

    fn in_select(
        &mut self,
        original: &[TypeRef],
        narrowed: &TypeRef,
    ) -> Result<bool, SemanticError> {
        for candidate in original {
            if self.alternative_compatible(candidate, narrowed)? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn alternative_compatible(
        &mut self,
        original: &TypeRef,
        narrowed: &TypeRef,
    ) -> Result<bool, SemanticError> {
        let mut narrowed = narrowed.clone();
        let mut visited = HashSet::new();
        loop {
            if *original == narrowed {
                return Ok(true);
            }
            match (original, &narrowed) {
                (TypeRef::Entity { .. }, TypeRef::Entity { .. }) => {
                    return self.type_compatible(original, &narrowed);
                }
                (_, TypeRef::Named { scope, name, .. }) => {
                    let (path, index) = self.ns.resolve(scope, name)?;
                    if !visited.insert(index) {
                        return Err(SemanticError::CyclicTypeAlias(path));
                    }
                    let Named::Type(declaration) = self.ns.at(index)?.1 else {
                        return Ok(false);
                    };
                    let TypeDecl::Rename(rename) = TypeDecl::legalize(
                        self.ns,
                        self.ss,
                        scope,
                        declaration,
                    )?
                    else {
                        return Ok(false);
                    };
                    narrowed = rename.ty;
                }
                _ => return Ok(false),
            }
        }
    }

    fn type_compatible(
        &mut self,
        original: &TypeRef,
        narrowed: &TypeRef,
    ) -> Result<bool, SemanticError> {
        match (original, narrowed) {
            (TypeRef::SimpleType(original), TypeRef::SimpleType(narrowed)) => {
                Ok(simple_compatible(original, narrowed))
            }
            (
                TypeRef::Entity {
                    scope: original_scope,
                    name: original,
                    ..
                },
                TypeRef::Entity {
                    scope: narrowed_scope,
                    name: narrowed,
                    ..
                },
            ) => {
                let target = Path::entity(narrowed_scope, narrowed);
                let mut pending = vec![Path::entity(original_scope, original)];
                let mut visited = HashSet::new();
                while let Some(path) = pending.pop() {
                    if path == target {
                        return Ok(true);
                    }
                    if visited.insert(path.clone()) {
                        pending.extend(
                            self.ss.direct_subtypes(&path).iter().cloned(),
                        );
                    }
                }
                Ok(false)
            }
            (
                TypeRef::Aggregate {
                    kind: original_kind,
                    bound: original_bound,
                    base: original_base,
                    unique: original_unique,
                    optional: original_optional,
                },
                TypeRef::Aggregate {
                    kind: narrowed_kind,
                    bound: narrowed_bound,
                    base: narrowed_base,
                    unique: narrowed_unique,
                    optional: narrowed_optional,
                },
            ) => {
                if !(*original_kind == *narrowed_kind
                    || (*original_kind == AggregateKind::Bag
                        && *narrowed_kind == AggregateKind::Set))
                    || (*original_unique && !*narrowed_unique)
                    || (!*original_optional && *narrowed_optional)
                    || !bounds_compatible(
                        *original_kind,
                        original_bound.as_ref(),
                        narrowed_bound.as_ref(),
                    )
                {
                    return Ok(false);
                }
                self.compatible(original_base, narrowed_base)
            }
            _ => Ok(false),
        }
    }
}

const fn simple_compatible(
    original: &SimpleType,
    narrowed: &SimpleType,
) -> bool {
    use SimpleType::{Binary, Boolean, Integer, Logical, Number, Real, String};
    match (original, narrowed) {
        (Number, Number | Real { .. } | Integer)
        | (Real { .. } | Integer, Integer)
        | (Logical, Logical)
        | (Logical | Boolean, Boolean) => true,
        (
            Real {
                precision: original,
            },
            Real {
                precision: narrowed,
            },
        ) => match (original, narrowed) {
            (None, _) => true,
            (Some(_), None) => false,
            (Some(original), Some(narrowed)) => {
                lower_compatible(original, narrowed)
            }
        },
        (String { width: original }, String { width: narrowed })
        | (Binary { width: original }, Binary { width: narrowed }) => {
            width_compatible(original.as_ref(), narrowed.as_ref())
        }
        _ => false,
    }
}

const fn width_compatible(
    original: Option<&Width>,
    narrowed: Option<&Width>,
) -> bool {
    match (original, narrowed) {
        (None, _) => true,
        (Some(_), None) => false,
        (Some(original), Some(narrowed)) => {
            if original.fixed && !narrowed.fixed {
                return false;
            }
            if original.fixed {
                equal_bound(&original.count, &narrowed.count)
            } else {
                upper_compatible(&original.count, &narrowed.count)
            }
        }
    }
}

fn bounds_compatible(
    kind: AggregateKind,
    original: Option<&Bound>,
    narrowed: Option<&Bound>,
) -> bool {
    match (original, narrowed) {
        (None, _) => true,
        (Some(original), None) => {
            matches!(original.lower, BoundValue::Integer(0))
                && matches!(original.upper, BoundValue::Unbounded)
        }
        (Some(original), Some(narrowed)) => {
            if kind == AggregateKind::Array {
                equal_bound(&original.lower, &narrowed.lower)
                    && equal_bound(&original.upper, &narrowed.upper)
            } else {
                lower_compatible(&original.lower, &narrowed.lower)
                    && upper_compatible(&original.upper, &narrowed.upper)
            }
        }
    }
}

const fn lower_compatible(
    original: &BoundValue,
    narrowed: &BoundValue,
) -> bool {
    match (original, narrowed) {
        (BoundValue::Integer(original), BoundValue::Integer(narrowed)) => {
            *narrowed >= *original
        }
        _ => true,
    }
}

const fn upper_compatible(
    original: &BoundValue,
    narrowed: &BoundValue,
) -> bool {
    match (original, narrowed) {
        (BoundValue::Integer(original), BoundValue::Integer(narrowed)) => {
            *narrowed <= *original
        }
        (BoundValue::Integer(_), BoundValue::Unbounded) => false,
        _ => true,
    }
}

const fn equal_bound(original: &BoundValue, narrowed: &BoundValue) -> bool {
    match (original, narrowed) {
        (BoundValue::Integer(original), BoundValue::Integer(narrowed)) => {
            *original == *narrowed
        }
        _ => true,
    }
}
