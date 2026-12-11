use step_p11::{ast::SyntaxTree, codegen::rust::*, ir::IR};

const EXPRESS: &str = r"
SCHEMA test_schema;
  ENTITY a;
    x: REAL;
    y: REAL;
  END_ENTITY;

  ENTITY b;
    z: REAL;
    a: a;
  END_ENTITY;
END_SCHEMA;
";

#[test]
fn entity() {
    let st = SyntaxTree::parse(EXPRESS).unwrap();
    let ir = IR::from_syntax_tree(&st).unwrap();
    let tt = ir.to_token_stream(CratePrefix::External).to_string();

    let tt = rustfmt(tt).expect("format generated Rust");

    insta::assert_snapshot!(tt);
}
