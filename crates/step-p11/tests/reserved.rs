use step_p11::{ast::SyntaxTree, codegen::rust::*, ir::IR};

const EXPRESS: &str = r"
SCHEMA test_schema;
  ENTITY loop;
    a: REAL;
  END_ENTITY;

  ENTITY a;
    z: REAL;
    a_loop: loop;
  END_ENTITY;

  TYPE b = loop;
  END_TYPE;

  ENTITY c;
    loop: b;
  END_ENTITY;
END_SCHEMA;
";

#[test]
fn reserved_keyword() {
    let st = SyntaxTree::parse(EXPRESS).unwrap();
    let ir = IR::from_syntax_tree(&st).unwrap();
    let tt = ir.to_token_stream(CratePrefix::External).to_string();

    let tt = rustfmt(tt).expect("format generated Rust");

    insta::assert_snapshot!(tt);
}
