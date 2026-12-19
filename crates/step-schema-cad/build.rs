//! Generate CAD wire metadata from the authoritative EXPRESS build inputs.
use std::{error::Error, fs, io, path::PathBuf};
use step_p11::{ast::SyntaxTree, codegen::rust::CratePrefix, ir::WireIR};

fn main() -> Result<(), Box<dyn Error>> {
    let out = PathBuf::from(
        std::env::var_os("OUT_DIR")
            .ok_or_else(|| io::Error::other("Cargo OUT_DIR missing"))?,
    );
    println!("cargo:rerun-if-changed=build.rs");
    for (source, module) in [
        ("10303-203-aim-long.exp", "ap203"),
        ("10303-214-aim-long.exp", "ap214"),
        ("10303-214e3-aim-long.exp", "ap214e3"),
        ("10303-242e4-mim-lf.exp", "ap242e4"),
    ] {
        let source = PathBuf::from("../../schemas/APs").join(source);
        println!("cargo:rerun-if-changed={}", source.display());
        let text = fs::read_to_string(&source)?;
        let syntax = SyntaxTree::parse(&text).map_err(|error| {
            // Diagnostics retain the originating schema and a bounded prefix
            // of each parser location instead of dumping megabytes of input.
            let locations = error
                .errors
                .iter()
                .map(|(input, kind)| {
                    let near = input.chars().take(240).collect::<String>();
                    format!("{kind:?} near {near:?}")
                })
                .collect::<Vec<_>>()
                .join("\n");
            io::Error::other(format!("{}: {locations}", source.display()))
        })?;
        let ir = WireIR::from_syntax_tree(&syntax)?;
        fs::write(
            out.join(format!("{module}.rs")),
            ir.to_token_stream(CratePrefix::External).to_string(),
        )?;
    }
    Ok(())
}
