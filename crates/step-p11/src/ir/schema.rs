use super::{
    Constraints, Legalize, SemanticError,
    entity::Entity,
    namespace::Namespace,
    scope::{Scope, ScopeType},
    type_decl::TypeDecl,
};
use crate::ast;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Schema {
    pub name: String,
    pub version: Option<String>,
    pub entities: Vec<Entity>,
    pub types: Vec<TypeDecl>,
}

impl Legalize for Schema {
    type Input = ast::Schema;

    fn legalize(
        ns: &Namespace,
        ss: &Constraints,
        scope: &Scope,
        schema: &Self::Input,
    ) -> Result<Self, SemanticError> {
        let name = schema.name.clone();
        let here = scope.pushed(ScopeType::Schema, &name);
        ns.require_local_layout(&here)?;
        let mut entities = schema
            .entities
            .iter()
            .map(|entity| Entity::legalize(ns, ss, &here, entity))
            .collect::<Result<Vec<Entity>, _>>()?;
        super::attribute_mapping::apply(ns, ss, &here, schema, &mut entities)?;
        let types = schema
            .types
            .iter()
            .map(|entity| TypeDecl::legalize(ns, ss, &here, entity))
            .collect::<Result<Vec<TypeDecl>, _>>()?;
        Ok(Self {
            name,
            version: schema.version.clone(),
            entities,
            types,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ast::SyntaxTree;

    #[test]
    fn schema_versions_survive_parsing_and_legalization() {
        let tree = SyntaxTree::parse("SCHEMA MixedCase 'Version ''A'''; END_SCHEMA; SCHEMA unversioned; END_SCHEMA;").unwrap();
        assert_eq!(tree.schemas[0].name, "mixedcase");
        assert_eq!(tree.schemas[0].version.as_deref(), Some("Version 'A'"));
        assert_eq!(tree.schemas[1].version, None);
        let ir = crate::ir::IR::from_syntax_tree(&tree).unwrap();
        assert_eq!(ir.schemas[0].version, tree.schemas[0].version);
        assert_eq!(ir.schemas[1].version, None);
        assert!(
            SyntaxTree::parse("SCHEMA s 'unterminated; END_SCHEMA;").is_err()
        );
    }

    #[test]
    fn legalize() {
        let example = SyntaxTree::example();
        let ns = Namespace::new(&example).unwrap();
        let ss = Constraints::new(&ns, &example).unwrap();
        let schema = &example.schemas[0];
        let scope = Scope::root();
        let _schema = Schema::legalize(&ns, &ss, &scope, schema).unwrap();
    }
}
