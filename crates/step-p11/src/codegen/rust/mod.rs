//! Generate Rust code using proc-macro utility crates

mod domain;
mod entity;
mod equality;
mod format;
mod indirection;
mod observations;
mod schema;
mod simple_type;
mod type_decl;
mod type_ref;
mod wire;

pub use format::rustfmt;
pub use schema::*;
