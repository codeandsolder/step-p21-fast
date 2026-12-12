use serde::Deserialize;
use std::str::FromStr;
use step_p21::{ast::*, tables::*};

step_p11_derive::inline_express!(
    r#"
    SCHEMA test_schema;
      ENTITY base SUPERTYPE OF (ONEOF (sub1, sub2));
        x: REAL;
      END_ENTITY;

      ENTITY sub1 SUBTYPE OF (base);
        y1: REAL;
      END_ENTITY;

      ENTITY sub2 SUBTYPE OF (base);
        y2: REAL;
      END_ENTITY;
    END_SCHEMA;
    "#
);

use test_schema::*;

const EXAMPLE: &str = r"
DATA;
  #1 = BASE(1.0);
  #2 = SUB1(1.0,2.0);
  #3 = SUB2(1.0,4.0);
ENDSEC;
";

#[test]
fn deserialize_base_and_concrete_subtype_records() {
    let record: Record = "BASE(1.0)".parse().unwrap();
    assert_eq!(
        BaseHolder::decode_record(&record).unwrap(),
        BaseHolder { x: 1.0 }
    );
    let record: Record = "SUB1(1.0,2.0)".parse().unwrap();
    assert_eq!(
        Sub1Holder::decode_record(&record).unwrap(),
        Sub1Holder {
            base: BaseHolder { x: 1.0 },
            y1: 2.0,
        }
    );
}

#[test]
fn look_up_polymorphic_references() {
    let table = Tables::from_str(EXAMPLE).unwrap();
    let base = Base { x: 1.0 };
    let sub1 = Sub1 {
        base: base.clone(),
        y1: 2.0,
    };
    let sub2 = Sub2 {
        base: base.clone(),
        y2: 4.0,
    };
    for (id, expected) in [
        (1, BaseAny::Base(Box::new(base.clone()))),
        (2, BaseAny::Sub1(Box::new(sub1.clone()))),
        (3, BaseAny::Sub2(Box::new(sub2.clone()))),
    ] {
        let holder = PlaceHolder::<BaseAnyHolder>::deserialize(
            &Parameter::Ref(Name::Entity(id)),
        )
        .unwrap();
        let owned = holder.into_owned(&table).unwrap();
        assert_eq!(owned, expected);
        assert_eq!(owned.as_ref(), &base);
        assert_eq!(
            EntityTable::<BaseAnyHolder>::get_owned(&table, id).unwrap(),
            expected
        );
    }
    assert_eq!(
        EntityTable::<BaseHolder>::get_owned(&table, 1).unwrap(),
        base
    );
    assert_eq!(
        EntityTable::<Sub1Holder>::get_owned(&table, 2).unwrap(),
        sub1
    );
    assert_eq!(
        EntityTable::<Sub2Holder>::get_owned(&table, 3).unwrap(),
        sub2
    );
}

#[test]
fn empty_map_is_an_error_for_generated_select_visitor() {
    use serde::de::{Visitor, value::MapDeserializer};
    let empty = std::iter::empty::<(String, i64)>();
    let map = MapDeserializer::<_, step_p21::error::Error>::new(empty);
    assert!(BaseAnyHolderVisitor.visit_map(map).is_err());
}
