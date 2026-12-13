//! Narrowing a referenced value constrains its payload, not its record name.
use step_p21::{
    error::Error,
    tables::{EntityTable, TableInit},
};

step_p11_derive::inline_express!(
    r"
SCHEMA referenced_values;
    TYPE broad_text = STRING;
    END_TYPE;
    TYPE text_alias = broad_text;
    END_TYPE;
    TYPE text_list = LIST [0:?] OF broad_text;
    END_TYPE;
    TYPE broad_number = NUMBER;
    END_TYPE;
    TYPE selection = SELECT (broad_text,broad_number);
    END_TYPE;
    TYPE text_selection = SELECT (text_alias);
    END_TYPE;
    TYPE recursive_choice = SELECT (recursive_list,broad_text);
    END_TYPE;
    TYPE recursive_list = LIST [0:?] OF recursive_choice;
    END_TYPE;
    ENTITY root;
        label : broad_text;
    END_ENTITY;
    ENTITY narrow_text SUBTYPE OF (root);
        SELF\root.label : STRING(max_width) FIXED;
        max_width : INTEGER;
    END_ENTITY;
    ENTITY alias_root;
        label : text_alias;
    END_ENTITY;
    ENTITY narrow_alias SUBTYPE OF (alias_root);
        SELF\alias_root.label : STRING(3);
    END_ENTITY;
    ENTITY list_root;
        labels : text_list;
    END_ENTITY;
    ENTITY narrow_list SUBTYPE OF (list_root);
        SELF\list_root.labels : LIST [1:max_count] OF STRING(2);
        max_count : INTEGER;
    END_ENTITY;
    ENTITY number_root;
        payload : broad_number;
    END_ENTITY;
    ENTITY narrow_number SUBTYPE OF (number_root);
        SELF\number_root.payload : INTEGER;
    END_ENTITY;
    ENTITY selected_root;
        payload : selection;
    END_ENTITY;
    ENTITY selected_child SUBTYPE OF (selected_root);
        SELF\selected_root.payload : text_selection;
    END_ENTITY;
    ENTITY fixed_other SUBTYPE OF (root);
        SELF\root.label : STRING(3);
    END_ENTITY;
END_SCHEMA;
"
);
use referenced_values::*;

#[test]
fn dynamic_width_is_captured_from_the_referring_instance() {
    for source in [
        "DATA; #1=NARROW_TEXT(#2,3); #2=BROAD_TEXT('abc'); ENDSEC;",
        "DATA; #2=BROAD_TEXT('abc'); #1=NARROW_TEXT(#2,3); ENDSEC;",
        "DATA; #1=(ROOT(#2) NARROW_TEXT(3)); #2=BROAD_TEXT('abc'); ENDSEC;",
    ] {
        let table: Tables = source.parse().unwrap();
        table.validate_references().unwrap();
        let value =
            EntityTable::<NarrowTextHolder>::get_owned(&table, 1).unwrap();
        assert_eq!(value.root.label, BroadText("abc".to_owned()));
    }
    for source in [
        "DATA; #1=NARROW_TEXT(#2,3); #2=BROAD_TEXT('abcd'); ENDSEC;",
        "DATA; #2=BROAD_TEXT('ab'); #1=NARROW_TEXT(#2,3); ENDSEC;",
        "DATA; #1=(ROOT(#2) NARROW_TEXT(3)); #2=BROAD_TEXT('a'); ENDSEC;",
    ] {
        assert!(
            matches!(
                source.parse::<Tables>(),
                Err(Error::ReferencedValueDomain {
                    source_id: 1,
                    target: 2,
                    ..
                })
            ),
            "{source}"
        );
    }
}

#[test]
fn forward_values_and_chained_aliases_preserve_atomicity() {
    let mut table: Tables =
        "DATA; #1=NARROW_ALIAS(#2); ENDSEC;".parse().unwrap();
    table
        .append_data_section(
            &"DATA; #2=TEXT_ALIAS(#3); ENDSEC;".parse().unwrap(),
        )
        .unwrap();
    assert!(matches!(
        table.validate_references(),
        Err(Error::DanglingReference { target: 3, .. })
    ));
    let before = table.clone();
    assert!(matches!(
        table.append_data_section(
            &"DATA; #3=BROAD_TEXT('long'); ENDSEC;".parse().unwrap()
        ),
        Err(Error::ReferencedValueDomain {
            source_id: 1,
            target: 3,
            ..
        })
    ));
    assert_eq!(table, before);
    table
        .append_data_section(
            &"DATA; #3=BROAD_TEXT('ok'); ENDSEC;".parse().unwrap(),
        )
        .unwrap();
    table.validate_references().unwrap();
    assert_eq!(
        EntityTable::<NarrowAliasHolder>::get_owned(&table, 1)
            .unwrap()
            .alias_root
            .label,
        TextAlias(BroadText("ok".to_owned()))
    );
}

#[test]
fn nested_value_references_enforce_cardinality_and_element_domains() {
    let first = "DATA; #1=NARROW_LIST(#2,2); #2=TEXT_LIST((#3,#4)); ENDSEC;"
        .parse()
        .unwrap();
    let mut table = Tables::from_data_section(&first).unwrap();
    let invalid = "DATA; #3=BROAD_TEXT('ab'); #4=BROAD_TEXT('abc'); ENDSEC;"
        .parse()
        .unwrap();
    assert!(matches!(
        table.append_data_section(&invalid),
        Err(Error::ReferencedValueDomain { target: 4, .. })
    ));
    assert!(table.broad_text_holders().is_empty());
    let valid = "DATA; #3=BROAD_TEXT('ab'); #4=BROAD_TEXT('c'); ENDSEC;"
        .parse()
        .unwrap();
    table.append_data_section(&valid).unwrap();
    table.validate_references().unwrap();
    for record in [
        "TEXT_LIST(())",
        "TEXT_LIST(('a','b','c'))",
        "TEXT_LIST(('abc'))",
    ] {
        let source =
            format!("DATA; #1=NARROW_LIST(#2,2); #2={record}; ENDSEC;");
        assert!(
            matches!(
                source.parse::<Tables>(),
                Err(Error::ReferencedValueDomain { .. })
            ),
            "{source}"
        );
    }
}

#[test]
fn scalar_select_and_multiple_facet_restrictions_use_original_encoding() {
    let table: Tables = "DATA; #1=NARROW_NUMBER(#2); #2=BROAD_NUMBER(3.0); #3=SELECTED_CHILD(#4); #4=BROAD_TEXT('hello'); #5=(ROOT(#6) NARROW_TEXT(3) FIXED_OTHER()); #6=BROAD_TEXT('abc'); ENDSEC;".parse().unwrap();
    table.validate_references().unwrap();
    for source in [
        "DATA; #1=NARROW_NUMBER(#2); #2=BROAD_NUMBER(3.5); ENDSEC;",
        "DATA; #1=(ROOT(#2) NARROW_TEXT(4) FIXED_OTHER()); #2=BROAD_TEXT('abcd'); ENDSEC;",
    ] {
        assert!(
            matches!(
                source.parse::<Tables>(),
                Err(Error::ReferencedValueDomain { .. })
            ),
            "{source}"
        );
    }
    let source = "DATA; #1=SELECTED_CHILD(#2); #2=BROAD_NUMBER(3.0); ENDSEC;";
    assert!(matches!(
        source.parse::<Tables>(),
        Err(Error::ReferenceTargetMismatch { .. })
    ));
}

#[test]
fn defined_value_cycles_fail_even_without_a_narrowed_domain() {
    for source in [
        "DATA; #1=RECURSIVE_LIST((#1)); ENDSEC;",
        "DATA; #1=RECURSIVE_LIST((#2)); #2=RECURSIVE_LIST((#1)); ENDSEC;",
    ] {
        assert!(
            matches!(
                source.parse::<Tables>(),
                Err(Error::CyclicDefinedValue(_))
            ),
            "{source}"
        );
    }
    let mut table: Tables =
        "DATA; #1=RECURSIVE_LIST((#2)); ENDSEC;".parse().unwrap();
    let before = table.clone();
    assert!(matches!(
        table.append_data_section(
            &"DATA; #2=RECURSIVE_LIST((#1)); ENDSEC;".parse().unwrap()
        ),
        Err(Error::CyclicDefinedValue(_))
    ));
    assert_eq!(table, before);
    table
        .append_data_section(
            &"DATA; #2=RECURSIVE_LIST((#3,#3)); #3=BROAD_TEXT('leaf'); ENDSEC;"
                .parse()
                .unwrap(),
        )
        .unwrap();
    table.validate_references().unwrap();
}
