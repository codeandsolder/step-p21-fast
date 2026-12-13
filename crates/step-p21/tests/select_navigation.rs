//! Numeric path qualification uses the actual selected entity facets.
use step_p21::{error::Error, tables::TableInit};

step_p11_derive::inline_express!(
    r"
SCHEMA select_navigation;
    ENTITY base_item;
        amount : INTEGER;
    END_ENTITY;
    ENTITY first_facet SUBTYPE OF (base_item);
        SELF\base_item.amount : INTEGER;
        bonus : INTEGER;
    END_ENTITY;
    ENTITY second_facet SUBTYPE OF (base_item);
    END_ENTITY;
    ENTITY unrelated;
        payload : INTEGER;
    END_ENTITY;
    TYPE label_text = STRING;
    END_TYPE;
    TYPE entity_choice = SELECT (first_facet,second_facet);
    END_TYPE;
    TYPE mixed_choice = SELECT (entity_choice,unrelated,label_text);
    END_TYPE;
    ENTITY common_check;
        items : LIST [0:destination.amount] OF INTEGER;
        destination : entity_choice;
    END_ENTITY;
    ENTITY qualified_check;
        items : LIST [0:destination\first_facet.amount] OF INTEGER;
        destination : mixed_choice;
    END_ENTITY;
    ENTITY downcast_check;
        items : LIST [0:destination\first_facet.bonus] OF INTEGER;
        destination : base_item;
    END_ENTITY;
    ENTITY implicit_check;
        items : LIST [0:destination.bonus] OF INTEGER;
        destination : base_item;
    END_ENTITY;
    ENTITY nested_target;
        destination : mixed_choice;
    END_ENTITY;
    TYPE nested_choice = SELECT (nested_target);
    END_TYPE;
    ENTITY nested_check;
        items : LIST [0:route.destination\first_facet.bonus] OF INTEGER;
        route : nested_choice;
    END_ENTITY;
END_SCHEMA;
"
);
use select_navigation::*;

#[test]
fn shared_inherited_attribute_is_resolved_across_select_alternatives() {
    for record in ["FIRST_FACET(2,7)", "SECOND_FACET(2)"] {
        let valid =
            format!("DATA; #1=COMMON_CHECK((1,2),#2); #2={record}; ENDSEC;");
        let table: Tables = valid.parse().unwrap();
        table.validate_references().unwrap();
        assert!(matches!(
            valid.replace("((1,2)", "((1,2,3)").parse::<Tables>(),
            Err(Error::ReferencedNumericDomain { source_id: 1, .. })
        ));
    }
}

#[test]
fn group_qualification_uses_actual_facet_not_just_inherited_slot() {
    // All these entity alternatives have different actual groups. In the
    // absent-group case the upper bound is indeterminate, not the value of
    // a same-spelled inherited field or another SELECT alternative.
    for record in ["SECOND_FACET(1)", "UNRELATED(1)"] {
        let source = format!(
            "DATA; #1=QUALIFIED_CHECK((1,2,3),#2); #2={record}; ENDSEC;"
        );
        let table: Tables = source.parse().unwrap();
        table.validate_references().unwrap();
    }
    // A scalar is not an entity with a missing group.
    assert!(matches!(
        "DATA; #1=QUALIFIED_CHECK((1,2,3),LABEL_TEXT('x')); ENDSEC;"
            .parse::<Tables>(),
        Err(Error::EntityAttribute { .. })
    ));
    assert!(matches!(
        "DATA; #1=QUALIFIED_CHECK((1,2,3),#2); #2=LABEL_TEXT('x'); ENDSEC;"
            .parse::<Tables>(),
        Err(Error::ReferencedNumericDomain { .. })
    ));
    for record in [
        "FIRST_FACET(1,7)",
        "(BASE_ITEM(1) FIRST_FACET(7) SECOND_FACET())",
    ] {
        let source = format!(
            "DATA; #1=QUALIFIED_CHECK((1,2,3),#2); #2={record}; ENDSEC;"
        );
        assert!(matches!(
            source.parse::<Tables>(),
            Err(Error::ReferencedNumericDomain { source_id: 1, .. })
        ));
    }
}

#[test]
fn downcasts_and_implicit_subtype_attributes_use_the_connected_graph() {
    for keyword in ["DOWNCAST_CHECK", "IMPLICIT_CHECK"] {
        let source = format!(
            "DATA; #1={keyword}((1,2),#2); #2=FIRST_FACET(1,2); ENDSEC;"
        );
        let table: Tables = source.parse().unwrap();
        table.validate_references().unwrap();
        assert!(matches!(
            source.replace("((1,2)", "((1,2,3)").parse::<Tables>(),
            Err(Error::ReferencedNumericDomain { .. })
        ));
        let absent = format!(
            "DATA; #1={keyword}((1,2,3),#2); #2=SECOND_FACET(1); ENDSEC;"
        );
        let table: Tables = absent.parse().unwrap();
        table.validate_references().unwrap();
    }
}

#[test]
fn nested_select_navigation_waits_for_forward_targets_atomically() {
    let mut table: Tables = "DATA; #1=NESTED_CHECK((1,2,3),#2); ENDSEC;"
        .parse()
        .unwrap();
    table
        .append_data_section(
            &"DATA; #2=NESTED_TARGET(#3); ENDSEC;".parse().unwrap(),
        )
        .unwrap();
    let before = table.clone();
    assert!(matches!(
        table.append_data_section(
            &"DATA; #3=FIRST_FACET(5,2); ENDSEC;".parse().unwrap()
        ),
        Err(Error::ReferencedNumericDomain { source_id: 1, .. })
    ));
    assert_eq!(table, before);
    table
        .append_data_section(
            &"DATA; #3=FIRST_FACET(5,3); ENDSEC;".parse().unwrap(),
        )
        .unwrap();
    table.validate_references().unwrap();
}
