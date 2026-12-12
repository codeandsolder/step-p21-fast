use super::{
    ConstraintExpr, Constraints, Legalize, SemanticError,
    namespace::Namespace,
    scope::{Path, Scope},
    type_ref::TypeRef,
};
use crate::ast;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entity {
    /// Name of entity in `snake_case`
    pub name: String,
    pub attributes: Vec<EntityAttribute>,
    pub derived_slots: Vec<AttributeSlot>,
    pub derivations: Vec<super::Derivation>,
    pub redeclarations: Vec<AttributeRestriction>,

    /// List of constraints corresponding to `SUBTYPE_CONSTRAINTS`
    /// and `SUPERTYPE OF` declaration in EXPRESS schema
    pub constraints: Vec<TypeRef>,
    pub subtypes: Vec<TypeRef>,
    pub is_abstract: bool,
    pub total_over: Vec<Vec<Path>>,

    /// Full symbolic constraint; unlike the singleton projection above this
    /// retains simultaneous subtypes for external mapping.
    pub subtype_constraint: Option<ConstraintExpr>,

    /// List of types to be inherited by this entity
    ///
    /// When this entity is `sub` defined like:
    ///
    /// ```text
    /// ENTITY sub SUBTYPE OF (base);
    /// END_ENTITY;
    /// ```
    ///
    /// then this `supertypes` is `[base]`.
    pub supertypes: Vec<TypeRef>,
}

/// Identity of an explicit attribute in the original declaration's wire layout.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct AttributeSlot {
    pub entity: String,
    pub index: usize,
}

/// A narrowed domain applied to an original explicit wire slot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttributeRestriction {
    pub slot: AttributeSlot,
    pub original: TypeRef,
    pub narrowed: TypeRef,
    pub optional: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntityAttribute {
    pub name: String,
    pub ty: TypeRef,
    pub optional: bool,
    pub may_be_derived: bool,
}

impl Legalize for EntityAttribute {
    type Input = ast::EntityAttribute;

    fn legalize(
        ns: &Namespace,
        ss: &Constraints,
        scope: &Scope,
        attr: &Self::Input,
    ) -> Result<Self, SemanticError> {
        let ty = TypeRef::legalize(ns, ss, scope, &attr.ty)?;
        let name = match &attr.name {
            ast::AttributeDecl::Reference(name) => name.clone(),
            ast::AttributeDecl::Qualified {
                attribute, rename, ..
            } => rename.as_ref().unwrap_or(attribute).clone(),
        };
        Ok(Self {
            name,
            ty,
            optional: attr.optional,
            may_be_derived: false,
        })
    }
}

impl Legalize for Entity {
    type Input = ast::Entity;

    fn legalize(
        ns: &Namespace,
        ss: &Constraints,
        scope: &Scope,
        entity: &ast::Entity,
    ) -> Result<Self, SemanticError> {
        let name = entity.name.clone();
        let entity_scope = scope.entity(&name);
        let attributes = entity
            .attributes
            .iter()
            .filter(|attr| {
                matches!(attr.name, ast::AttributeDecl::Reference(_))
            })
            .map(|attr| EntityAttribute::legalize(ns, ss, &entity_scope, attr))
            .collect::<Result<Vec<_>, _>>()?;

        let supertypes = if let Some(supertypes) = &entity.subtype_of {
            supertypes
                .entity_references
                .iter()
                .map(|sup| {
                    TypeRef::from_path(
                        ns,
                        ss,
                        &ns.resolve_entity(scope, sup)?.0,
                    )
                })
                .collect::<Result<Vec<TypeRef>, _>>()?
        } else {
            Vec::new()
        };

        let path = Path::entity(scope, &entity.name);
        let constraints = ss
            .singletons(ns, &path)?
            .iter()
            .map(|path| TypeRef::from_path(ns, ss, path))
            .collect::<Result<Vec<_>, _>>()?;
        let subtypes = ss
            .direct_subtypes(&path)
            .iter()
            .map(|subtype| TypeRef::from_path(ns, ss, subtype))
            .collect::<Result<Vec<_>, _>>()?;
        let subtype_constraint = ss.expression(&path).cloned();

        Ok(Self {
            name,
            attributes,
            derived_slots: Vec::new(),
            derivations: super::numeric_spec::derivations(
                ns,
                &entity_scope,
                entity,
            )?,
            redeclarations: super::attribute_mapping::restrictions(
                ns,
                ss,
                &entity_scope,
                entity,
            )?,
            constraints,
            subtypes,
            is_abstract: ss.is_abstract(&path),
            total_over: ss.total_over(&path).to_vec(),
            subtype_constraint,
            supertypes,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ast::SyntaxTree, ir::ScopeType};

    #[test]
    fn legalize() {
        let example = SyntaxTree::example();
        let ns = Namespace::new(&example).unwrap();
        let ss = Constraints::new(&ns, &example).unwrap();
        let entity = &example.schemas[0].entities[0];
        let scope =
            Scope::root().pushed(ScopeType::Schema, &example.schemas[0].name);
        let _entity = Entity::legalize(&ns, &ss, &scope, entity).unwrap();
    }
}
