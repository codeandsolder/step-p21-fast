//! Borrowed CAD application schema layouts generated at build time.
//!
//! The generic Part 21 runtime remains schema-neutral. This crate owns CAD
//! schema selection, while callers own units, geometry and repair policy.

use step_p21::schema::WireSchemaSet;

/// AP203 edition 1 (configuration-controlled design).
pub mod ap203 {
    include!(concat!(env!("OUT_DIR"), "/ap203.rs"));
}
/// AP214 edition 1 (automotive design).
pub mod ap214 {
    include!(concat!(env!("OUT_DIR"), "/ap214.rs"));
}
/// AP214 edition 3.
pub mod ap214e3 {
    include!(concat!(env!("OUT_DIR"), "/ap214e3.rs"));
}
/// AP242 edition 4 (managed model-based engineering).
pub mod ap242e4 {
    include!(concat!(env!("OUT_DIR"), "/ap242e4.rs"));
}

/// Cross-edition structural access when a caller has only a DATA record,
/// without an explicitly selected schema. Matching layouts must agree.
pub static CAD_WIRE: WireSchemaSet = WireSchemaSet::new(&[
    &ap203::config_control_design::SCHEMA,
    &ap214::automotive_design::SCHEMA,
    &ap214e3::automotive_design::SCHEMA,
    &ap242e4::ap242_managed_model_based_3d_engineering_mim_lf::SCHEMA,
]);
