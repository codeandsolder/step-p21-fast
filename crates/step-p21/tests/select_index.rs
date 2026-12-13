//! SELECT qualifiers use the selected declaration's index domain.
use step_p21::{error::Error, tables::TableInit};

step_p11_derive::inline_express!(
    r"
SCHEMA select_index;
    TYPE values_list = LIST [0:?] OF INTEGER;
    END_TYPE;
    TYPE values_array = ARRAY [-1:1] OF INTEGER;
    END_TYPE;
    TYPE values_choice = SELECT (values_list, values_array);
    END_TYPE;
    TYPE choice_alias = values_choice;
    END_TYPE;
    TYPE nested_choice = SELECT (values_choice, choice_alias);
    END_TYPE;
    TYPE rows = LIST [0:?] OF nested_choice;
    END_TYPE;
    TYPE recursive_choice = SELECT (values_list,values_array,recursive_alias);
    END_TYPE;
    TYPE recursive_alias = recursive_choice;
    END_TYPE;
    ENTITY recursive_sample;
        items : LIST [0:limits[pick]] OF INTEGER;
        limits : recursive_choice;
        pick : INTEGER;
    END_ENTITY;
    ENTITY sample;
        items : LIST [0:limits[pick]] OF INTEGER;
        limits : nested_choice;
        pick : INTEGER;
    END_ENTITY;
    ENTITY alias_sample;
        items : LIST [0:limits[pick]] OF INTEGER;
        limits : choice_alias;
        pick : INTEGER;
    END_ENTITY;
    ENTITY matrix_sample;
        items : LIST [0:limits[1][pick]] OF INTEGER;
        limits : rows;
        pick : INTEGER;
    END_ENTITY;
    ENTITY target;
        limits : nested_choice;
    END_ENTITY;
    ENTITY remote_sample;
        items : LIST [0:destination.limits[pick]] OF INTEGER;
        destination : target;
        pick : INTEGER;
    END_ENTITY;
    ENTITY count_node;
        cap : INTEGER;
    END_ENTITY;
    TYPE list_nodes = LIST [0:?] OF count_node;
    END_TYPE;
    TYPE array_nodes = ARRAY [0:1] OF count_node;
    END_TYPE;
    TYPE node_choice = SELECT (list_nodes,array_nodes);
    END_TYPE;
    ENTITY path_sample;
        items : LIST [0:members[pick].cap] OF INTEGER;
        members : node_choice;
        pick : INTEGER;
    END_ENTITY;
END_SCHEMA;
"
);
use select_index::*;

#[test]
fn actual_alternative_controls_the_index_lower_bound() {
    for value in [
        "VALUES_LIST((2,1,1))",
        "VALUES_ARRAY((1,1,2))",
        "CHOICE_ALIAS(VALUES_ARRAY((1,1,2)))",
    ] {
        let source = format!("DATA; #1=SAMPLE((1,2),{value},1); ENDSEC;");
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
    let table: Tables =
        "DATA; #1=SAMPLE((1,2,3),VALUES_LIST((1,2)),0); ENDSEC;"
            .parse()
            .unwrap();
    table.validate_references().unwrap();
}

#[test]
fn select_inside_an_aggregate_preserves_nested_index_rules() {
    for value in ["VALUES_LIST((2,1,1))", "VALUES_ARRAY((1,1,2))"] {
        let source =
            format!("DATA; #1=MATRIX_SAMPLE((1,2),({value}),1); ENDSEC;");
        let table: Tables = source.parse().unwrap();
        table.validate_references().unwrap();
        assert!(
            source
                .replace("((1,2),", "((1,2,3),")
                .parse::<Tables>()
                .is_err()
        );
    }
}

#[test]
fn remote_selected_values_resolve_across_sections() {
    let mut table: Tables = "DATA; #1=REMOTE_SAMPLE((1,2),#2,1); ENDSEC;"
        .parse()
        .unwrap();
    table
        .append_data_section(&"DATA; #2=TARGET(#3); ENDSEC;".parse().unwrap())
        .unwrap();
    let before = table.clone();
    assert!(matches!(
        table.append_data_section(
            &"DATA; #3=VALUES_ARRAY((2,2,1)); ENDSEC;".parse().unwrap()
        ),
        Err(Error::ReferencedNumericDomain { source_id: 1, .. })
    ));
    assert_eq!(table, before);
    table
        .append_data_section(
            &"DATA; #3=VALUES_ARRAY((1,1,2)); ENDSEC;".parse().unwrap(),
        )
        .unwrap();
    table.validate_references().unwrap();
}

#[test]
fn select_index_can_continue_with_entity_navigation() {
    for value in ["LIST_NODES((#2,#3))", "ARRAY_NODES((#3,#2))"] {
        let source = format!(
            "DATA; #1=PATH_SAMPLE((1,2),{value},1); #2=COUNT_NODE(2); #3=COUNT_NODE(1); ENDSEC;"
        );
        let table: Tables = source.parse().unwrap();
        table.validate_references().unwrap();
        assert!(matches!(
            source
                .replace("COUNT_NODE(2)", "COUNT_NODE(1)")
                .parse::<Tables>(),
            Err(Error::ReferencedNumericDomain { source_id: 1, .. })
        ));
    }
}

#[test]
fn defined_alias_references_resolve_before_select_dispatch() {
    let source = "DATA; #1=ALIAS_SAMPLE((1,2),#2,1); #2=CHOICE_ALIAS(VALUES_ARRAY((1,1,2))); ENDSEC;";
    let table: Tables = source.parse().unwrap();
    table.validate_references().unwrap();
    assert!(matches!(
        source.replace("((1,2),", "((1,2,3),").parse::<Tables>(),
        Err(Error::ReferencedNumericDomain { source_id: 1, .. })
    ));
    let source =
        "DATA; #1=ALIAS_SAMPLE((1,2),VALUES_ARRAY((1,1,2)),1); ENDSEC;";
    let table: Tables = source.parse().unwrap();
    table.validate_references().unwrap();
}

#[test]
fn recursive_select_aliases_can_repeat_without_a_fixed_compilation_depth() {
    for depth in [0, 1, 8, 32] {
        let value = format!(
            "{}VALUES_ARRAY((1,1,2)){}",
            "RECURSIVE_ALIAS(".repeat(depth),
            ")".repeat(depth)
        );
        let source =
            format!("DATA; #1=RECURSIVE_SAMPLE((1,2),{value},1); ENDSEC;");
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
}

#[test]
fn recursive_alias_reference_chain_resolves_its_terminal_selection_atomically()
{
    let mut table: Tables = "DATA; #1=RECURSIVE_SAMPLE((1,2),#2,1); ENDSEC;"
        .parse()
        .unwrap();
    table
        .append_data_section(
            &"DATA; #2=RECURSIVE_ALIAS(#3); #3=RECURSIVE_ALIAS(#4); ENDSEC;"
                .parse()
                .unwrap(),
        )
        .unwrap();
    let before = table.clone();
    assert!(matches!(
        table.append_data_section(
            &"DATA; #4=VALUES_ARRAY((2,2,1)); ENDSEC;".parse().unwrap()
        ),
        Err(Error::ReferencedNumericDomain { source_id: 1, .. })
    ));
    assert_eq!(table, before);
    table
        .append_data_section(
            &"DATA; #4=VALUES_ARRAY((1,1,2)); ENDSEC;".parse().unwrap(),
        )
        .unwrap();
    table.validate_references().unwrap();
}
