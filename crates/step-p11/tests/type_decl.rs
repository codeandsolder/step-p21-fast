use step_p11::{ast::SyntaxTree, codegen::rust::*, ir::IR};

const EXPRESS: &str = r"
SCHEMA test_schema;
  TYPE a = STRING;
  END_TYPE;

  TYPE b = ENUMERATION OF (
      are,
      sore,
      dore
    );
  END_TYPE;

  TYPE c = a;
  END_TYPE;

  TYPE d = b;
  END_TYPE;

  ENTITY e;
    a: a;
    b: b;
    c: c;
    d: d;
  END_ENTITY;
END_SCHEMA;
";

#[test]
fn type_decl() {
    let st = SyntaxTree::parse(EXPRESS).unwrap();
    let ir = IR::from_syntax_tree(&st).unwrap();
    let tt = ir.to_token_stream(CratePrefix::External).to_string();

    let tt = rustfmt(tt).expect("format generated Rust");

    insta::assert_snapshot!(tt);
}
