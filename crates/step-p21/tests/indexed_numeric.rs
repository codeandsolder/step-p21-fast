//! EXPRESS indices are lexical, while ARRAY bounds describe their owner.
use step_p21::{error::Error, tables::TableInit};

step_p11_derive::inline_express!(
    r"
SCHEMA indexed_numeric;
    TYPE count_type = INTEGER;
    END_TYPE;
    TYPE counts = LIST [0:?] OF count_type;
    END_TYPE;
    TYPE counts_alias = counts;
    END_TYPE;
    TYPE offset_array = ARRAY [-2:0] OF OPTIONAL INTEGER;
    END_TYPE;
    ENTITY local_check;
        items : LIST [0:limits[pick]] OF INTEGER;
        limits : counts_alias;
        pick : INTEGER;
    END_ENTITY;
    ENTITY multidimensional;
        items : LIST [0:matrix[pick][column_hint]] OF INTEGER;
        matrix : LIST [1:?] OF offset_array;
        pick : INTEGER;
        column_hint : INTEGER;
    END_ENTITY;
    ENTITY target_entity;
        start_at : INTEGER;
        finish_at : INTEGER;
        limits : ARRAY [start_at:finish_at] OF INTEGER;
        pick : INTEGER;
    END_ENTITY;
    ENTITY remote_check;
        items : LIST [0:destination.limits[pick]] OF INTEGER;
        destination : target_entity;
        pick : INTEGER;
    END_ENTITY;
    ENTITY count_node;
        cap : INTEGER;
    END_ENTITY;
    ENTITY collection;
        members : LIST [1:?] OF count_node;
        pick : INTEGER;
    END_ENTITY;
    ENTITY path_check;
        items : LIST [0:destination.members[pick].cap] OF INTEGER;
        destination : collection;
        pick : INTEGER;
    END_ENTITY;
    ENTITY selector_entity;
        position_hint : INTEGER;
    END_ENTITY;
    ENTITY graph_index;
        items : LIST [0:limits[selector.position_hint]] OF INTEGER;
        limits : counts;
        selector : selector_entity;
    END_ENTITY;
    ENTITY derived_index;
        items : LIST [0:limits[chosen]] OF INTEGER;
        limits : LIST [1:?] OF INTEGER;
        pick : INTEGER;
    DERIVE
        chosen : INTEGER := pick + 1;
    END_ENTITY;
END_SCHEMA;
"
);
use indexed_numeric::*;

#[test]
fn list_indices_are_one_based_and_support_derived_expressions() {
    for source in [
        "DATA; #1=LOCAL_CHECK((1,2), (1,2,3),2); ENDSEC;",
        "DATA; #1=DERIVED_INDEX((1,2), (1,2,3),1); ENDSEC;",
    ] {
        let table: Tables = source.parse().unwrap();
        table.validate_references().unwrap();
        assert!(
            source
                .replace("((1,2),", "((1,2,3),")
                .parse::<Tables>()
                .is_err(),
            "{source}"
        );
    }
    // Outside the index range the expression is indeterminate.
    for index in [0, -1, 4] {
        let source = format!(
            "DATA; #1=LOCAL_CHECK((1,2,3,4), (1,2,3),{index}); ENDSEC;"
        );
        let table: Tables = source.parse().unwrap();
        table.validate_references().unwrap();
    }
}

#[test]
fn nested_arrays_use_their_declared_signed_lower_bounds() {
    for (column, count) in [(-2, 1), (-1, 2), (0, 3)] {
        let items = (0..count).map(|_| "1").collect::<Vec<_>>().join(",");
        let source = format!(
            "DATA; #1=MULTIDIMENSIONAL(({items}),((1,2,3)),1,{column}); ENDSEC;"
        );
        let table: Tables = source.parse().unwrap();
        table.validate_references().unwrap();
        assert!(
            source
                .replace(&format!("({items}),"), &format!("({items},1),"))
                .parse::<Tables>()
                .is_err(),
            "{source}"
        );
    }
    let table: Tables =
        "DATA; #1=MULTIDIMENSIONAL((1,2,3),((1,$,3)),1,-1); ENDSEC;"
            .parse()
            .unwrap();
    table.validate_references().unwrap();
}

#[test]
fn remote_index_uses_source_scope_and_array_bound_uses_target_scope() {
    let source = "DATA; #1=REMOTE_CHECK((1,2),#2,-1); #2=TARGET_ENTITY(-2,0,(1,2,3),0); ENDSEC;";
    let table: Tables = source.parse().unwrap();
    table.validate_references().unwrap();
    assert!(matches!(
        source.replace("((1,2)", "((1,2,3)").parse::<Tables>(),
        Err(Error::ReferencedNumericDomain { source_id: 1, .. })
    ));
    let reversed: Tables = "DATA; #2=TARGET_ENTITY(-2,0,(1,2,3),0); #1=REMOTE_CHECK((1,2),#2,-1); ENDSEC;".parse().unwrap();
    assert_eq!(table, reversed);
}

#[test]
fn referenced_lists_and_index_inputs_can_arrive_in_separate_sections() {
    let mut table: Tables = "DATA; #1=LOCAL_CHECK((1,2,3),#2,2); ENDSEC;"
        .parse()
        .unwrap();
    table
        .append_data_section(
            &"DATA; #2=COUNTS_ALIAS(#3); #3=COUNTS((1,#4,5)); ENDSEC;"
                .parse()
                .unwrap(),
        )
        .unwrap();
    let before = table.clone();
    assert!(matches!(
        table.append_data_section(
            &"DATA; #4=COUNT_TYPE(2); ENDSEC;".parse().unwrap()
        ),
        Err(Error::ReferencedNumericDomain { source_id: 1, .. })
    ));
    assert_eq!(table, before);
    table
        .append_data_section(
            &"DATA; #4=COUNT_TYPE(3); ENDSEC;".parse().unwrap(),
        )
        .unwrap();
    table.validate_references().unwrap();

    let mut table: Tables = "DATA; #1=GRAPH_INDEX((1,2,3),#2,#3); ENDSEC;"
        .parse()
        .unwrap();
    table
        .append_data_section(
            &"DATA; #2=COUNTS((1,3)); ENDSEC;".parse().unwrap(),
        )
        .unwrap();
    assert!(matches!(
        table.append_data_section(
            &"DATA; #3=SELECTOR_ENTITY(1); ENDSEC;".parse().unwrap()
        ),
        Err(Error::ReferencedNumericDomain { source_id: 1, .. })
    ));
    table
        .append_data_section(
            &"DATA; #3=SELECTOR_ENTITY(2); ENDSEC;".parse().unwrap(),
        )
        .unwrap();
    table.validate_references().unwrap();
}

#[test]
fn selected_aggregate_element_can_be_an_entity_path() {
    let mut table: Tables =
        "DATA; #1=PATH_CHECK((1,2),#2,2); ENDSEC;".parse().unwrap();
    table
        .append_data_section(
            &"DATA; #2=COLLECTION((#3,#4),1); #3=COUNT_NODE(1); ENDSEC;"
                .parse()
                .unwrap(),
        )
        .unwrap();
    let before = table.clone();
    assert!(matches!(
        table.append_data_section(
            &"DATA; #4=COUNT_NODE(1); ENDSEC;".parse().unwrap()
        ),
        Err(Error::ReferencedNumericDomain { source_id: 1, .. })
    ));
    assert_eq!(table, before);
    table
        .append_data_section(
            &"DATA; #4=COUNT_NODE(2); ENDSEC;".parse().unwrap(),
        )
        .unwrap();
    table.validate_references().unwrap();
}
