use std::str::FromStr;
use step_p21::{ast::*, tables::*};

step_p11_derive::inline_express!(
    r#"
    SCHEMA test_schema;
      ENTITY base SUPERTYPE OF (ONEOF (sub));
        x: REAL;
      END_ENTITY;

      ENTITY sub
        SUPERTYPE OF (subsub)
        SUBTYPE OF (base);
        y: REAL;
      END_ENTITY;

      ENTITY subsub SUBTYPE OF (sub);
        z: REAL;
      END_ENTITY;
    END_SCHEMA;
    "#
);

use test_schema::*;

#[test]
fn decode_internal_mapping_with_inherited_attributes() {
    let record: Record = "BASE(1.0)".parse().unwrap();
    assert_eq!(
        BaseHolder::decode_record(&record).unwrap(),
        BaseHolder { x: 1.0 }
    );
    let record: Record = "SUB(1.0,2.0)".parse().unwrap();
    assert_eq!(
        SubHolder::decode_record(&record).unwrap(),
        SubHolder {
            base: BaseHolder { x: 1.0 },
            y: 2.0,
        }
    );
    let record: Record = "SUBSUB(1.0,2.0,3.0)".parse().unwrap();
    assert_eq!(
        SubsubHolder::decode_record(&record).unwrap(),
        SubsubHolder {
            sub: SubHolder {
                base: BaseHolder { x: 1.0 },
                y: 2.0
            },
            z: 3.0,
        }
    );
}

const EXAMPLE: &str = r"
DATA;
  #1 = BASE(1.0);
  #2 = SUB(1.0,2.0);
  #3 = SUBSUB(1.0,2.0,4.0);
ENDSEC;
";

#[test]
fn resolve_a_three_level_hierarchy() {
    let table = Tables::from_str(EXAMPLE).unwrap();
    assert_eq!(
        EntityTable::<BaseHolder>::get_owned(&table, 1).unwrap(),
        Base { x: 1.0 }
    );
    let sub = Sub {
        base: Base { x: 1.0 },
        y: 2.0,
    };
    assert_eq!(EntityTable::<SubHolder>::get_owned(&table, 2).unwrap(), sub);
    let leaf = Subsub {
        sub: sub.clone(),
        z: 4.0,
    };
    assert_eq!(
        EntityTable::<SubsubHolder>::get_owned(&table, 3).unwrap(),
        leaf
    );
    assert_eq!(
        EntityTable::<BaseAnyHolder>::get_owned(&table, 1).unwrap(),
        BaseAny::Base(Box::new(Base { x: 1.0 }))
    );
    assert_eq!(
        EntityTable::<BaseAnyHolder>::get_owned(&table, 2).unwrap(),
        BaseAny::Sub(Box::new(SubAny::Sub(Box::new(sub))))
    );
    assert_eq!(
        EntityTable::<SubAnyHolder>::get_owned(&table, 3).unwrap(),
        SubAny::Subsub(Box::new(leaf.clone()))
    );
    assert_eq!(
        EntityTable::<BaseAnyHolder>::get_owned(&table, 3).unwrap(),
        BaseAny::Sub(Box::new(SubAny::Subsub(Box::new(leaf))))
    );
}

#[test]
fn malformed_internal_records_cannot_replace_inherited_values_with_references()
{
    for source in [
        "SUB(1.0)",
        "SUB(1.0,2.0,3.0)",
        "SUB(#1,2.0)",
        "SUB(BASE((1.0)),2.0)",
    ] {
        let record: Record = source.parse().unwrap();
        assert!(SubHolder::decode_record(&record).is_err(), "{source}");
    }
}
