//! Wire identities must not depend on Rust identifier casing or inflection.

use serde::Deserialize;
use step_p21::{
    ast::Record,
    tables::{EntityTable, Holder},
};

step_p11_derive::inline_express!(
    r"
    SCHEMA Mixed_Case 'edition ''2''';
      TYPE wrapped__value = INTEGER;
      END_TYPE;
      ENTITY Axis2_Placement_3D;
        coordinate : WRAPPED__VALUE;
      END_ENTITY;
      TYPE pick = SELECT (axis2_placement_3d, wrapped__value);
      END_TYPE;
      ENTITY base SUPERTYPE OF (left AND right);
      END_ENTITY;
      ENTITY left SUBTYPE OF (base);
      END_ENTITY;
      ENTITY right SUBTYPE OF (base);
      END_ENTITY;
      ENTITY consumer;
        item : base;
      END_ENTITY;
    END_SCHEMA;
    "
);

use mixed_case::*;

#[test]
fn generated_types_keep_the_original_express_keyword() {
    assert_eq!(SCHEMA_VERSION, "edition '2'");
    assert_eq!(Axis2Placement3DHolder::name(), "AXIS2_PLACEMENT_3D");
    assert_eq!(WrappedValueHolder::name(), "WRAPPED__VALUE");
    let table: Tables =
        "DATA; #1=WRAPPED__VALUE(7); #2=AXIS2_PLACEMENT_3D(#1); ENDSEC;"
            .parse()
            .unwrap();
    let value =
        EntityTable::<Axis2Placement3DHolder>::get_owned(&table, 2).unwrap();
    assert_eq!(value.coordinate, WrappedValue(7));
    let choice = EntityTable::<PickHolder>::get_owned(&table, 2).unwrap();
    assert_eq!(choice, Pick::Axis2Placement3D(Box::new(value)));
    let record: Record = "WRAPPED__VALUE(9)".parse().unwrap();
    assert_eq!(
        PickHolder::deserialize(&record).unwrap(),
        PickHolder::WrappedValue(Box::new(WrappedValueHolder(9)))
    );
}

#[test]
fn conjunction_only_supertypes_still_have_a_generated_reference_type() {
    let table: Tables =
        "DATA; #1=BASE(); #2=CONSUMER(#1); ENDSEC;".parse().unwrap();
    let value = EntityTable::<ConsumerHolder>::get_owned(&table, 2).unwrap();
    assert_eq!(value.item, BaseAny::Base(Box::new(Base {})));
}
