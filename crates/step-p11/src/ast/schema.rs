//! AST of schema declarations

use crate::ast::{
    algorithm::{Constant, Function, InterfaceSpec, Procedure, Rule},
    entity::{Entity, SubTypeConstraint},
    types::TypeDecl,
};

/// Parsed result of EXPRESS's SCHEMA
#[derive(Debug, Clone, PartialEq)]
pub struct Schema {
    pub name: String,
    /// Authored optional schema version identifier (EXPRESS edition 2).
    pub version: Option<String>,
    pub entities: Vec<Entity>,
    pub types: Vec<TypeDecl>,
    pub functions: Vec<Function>,
    pub procedures: Vec<Procedure>,
    pub rules: Vec<Rule>,
    pub constants: Vec<Constant>,
    pub interfaces: Vec<InterfaceSpec>,
    pub subtype_constraints: Vec<SubTypeConstraint>,
}
