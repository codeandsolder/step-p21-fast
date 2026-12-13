//! Aggregate uniqueness compares values, not the IDs of defined-type records.
use step_p21::{error::Error, tables::TableInit};

step_p11_derive::inline_express!(
    r"
SCHEMA reference_uniqueness;
    TYPE text_item = STRING;
    END_TYPE;
    TYPE text_alias = text_item;
    END_TYPE;
    TYPE numeric_item = NUMBER;
    END_TYPE;
    TYPE text_bag = BAG [0:?] OF text_item;
    END_TYPE;
    TYPE recursive_choice = SELECT (recursive_list,text_item);
    END_TYPE;
    TYPE recursive_list = LIST [0:?] OF recursive_choice;
    END_TYPE;
    ENTITY node;
        n : INTEGER;
    END_ENTITY;
    TYPE choice = SELECT (node,text_item,numeric_item);
    END_TYPE;
    ENTITY texts;
        items : LIST [0:?] OF UNIQUE text_item;
    END_ENTITY;
    ENTITY aliases;
        items : SET [0:?] OF text_alias;
    END_ENTITY;
    ENTITY bags;
        items : LIST [0:?] OF UNIQUE text_bag;
    END_ENTITY;
    ENTITY choices;
        items : SET [0:?] OF choice;
    END_ENTITY;
    ENTITY trees;
        items : LIST [0:?] OF UNIQUE recursive_list;
    END_ENTITY;
    ENTITY original;
        items : LIST [0:?] OF text_item;
    END_ENTITY;
    ENTITY narrowed SUBTYPE OF (original);
        SELF\original.items : LIST [0:?] OF UNIQUE text_item;
    END_ENTITY;
END_SCHEMA;
"
);
use reference_uniqueness::*;

#[test]
fn different_record_ids_and_inline_values_compare_equally() {
    for source in [
        "DATA; #1=TEXTS((#2,#3)); #2=TEXT_ITEM('abc'); #3=TEXT_ITEM('abc'); ENDSEC;",
        "DATA; #2=TEXT_ITEM('abc'); #1=TEXTS(('abc',#2)); ENDSEC;",
        "DATA; #1=TEXTS((#2,'abc')); #2=TEXT_ITEM('abc'); ENDSEC;",
        "DATA; #1=ALIASES((#2,#3)); #2=TEXT_ALIAS(#4); #3=TEXT_ALIAS('abc'); #4=TEXT_ITEM('abc'); ENDSEC;",
        "DATA; #1=NARROWED((#2,#3)); #2=TEXT_ITEM('abc'); #3=TEXT_ITEM('abc'); ENDSEC;",
    ] {
        assert!(
            matches!(
                source.parse::<Tables>(),
                Err(Error::ReferencedAggregateDuplicate {
                    source_id: 1,
                    index: 1,
                    ..
                })
            ),
            "{source}"
        );
    }
    let table: Tables =
        "DATA; #1=TEXTS((#2,'abd')); #2=TEXT_ITEM('abc'); ENDSEC;"
            .parse()
            .unwrap();
    table.validate_references().unwrap();
}

#[test]
fn numeric_values_and_entity_identities_remain_distinct_semantics() {
    let source =
        "DATA; #1=CHOICES((#2,NUMERIC_ITEM(2.0))); #2=NUMERIC_ITEM(2); ENDSEC;";
    assert!(matches!(
        source.parse::<Tables>(),
        Err(Error::ReferencedAggregateDuplicate { .. })
    ));
    let table: Tables = "DATA; #1=CHOICES((#2,#3,#4)); #2=NODE(1); #3=NODE(1); #4=NUMERIC_ITEM(1); ENDSEC;".parse().unwrap();
    table.validate_references().unwrap();
    let source = "DATA; #1=CHOICES((#2,#2)); #2=NODE(1); ENDSEC;";
    assert!(matches!(
        source.parse::<Tables>(),
        Err(Error::ReferencedAggregateDuplicate { .. })
    ));
}

#[test]
fn unordered_nested_values_are_compared_after_resolution() {
    let source = "DATA; #1=BAGS((#2,#3)); #2=TEXT_BAG((#4,'b','b')); #3=TEXT_BAG(('b','b','a')); #4=TEXT_ITEM('a'); ENDSEC;";
    assert!(matches!(
        source.parse::<Tables>(),
        Err(Error::ReferencedAggregateDuplicate { .. })
    ));
    let source = "DATA; #1=BAGS((#2,#3)); #2=TEXT_BAG((#4,'b','b')); #3=TEXT_BAG(('b','a','a')); #4=TEXT_ITEM('a'); ENDSEC;";
    let table: Tables = source.parse().unwrap();
    table.validate_references().unwrap();
}

#[test]
fn cross_section_equality_resolves_transitive_dependencies_atomically() {
    let mut table: Tables =
        "DATA; #1=ALIASES((#2,#3)); ENDSEC;".parse().unwrap();
    table
        .append_data_section(
            &"DATA; #2=TEXT_ALIAS(#4); #3=TEXT_ALIAS(#5); ENDSEC;"
                .parse()
                .unwrap(),
        )
        .unwrap();
    table
        .append_data_section(
            &"DATA; #4=TEXT_ITEM('a'); ENDSEC;".parse().unwrap(),
        )
        .unwrap();
    let before = table.clone();
    assert!(matches!(
        table.append_data_section(
            &"DATA; #5=TEXT_ITEM('a'); ENDSEC;".parse().unwrap()
        ),
        Err(Error::ReferencedAggregateDuplicate { source_id: 1, .. })
    ));
    assert_eq!(table, before);
    table
        .append_data_section(
            &"DATA; #5=TEXT_ITEM('b'); ENDSEC;".parse().unwrap(),
        )
        .unwrap();
    table.validate_references().unwrap();
}

#[test]
fn shared_recursive_values_do_not_require_expanding_their_tree() {
    // Each level doubles the logical tree size. The graph itself has 60
    // levels and equality must compare canonical child identities.
    let mut source = String::from(
        "DATA; #1=TREES((#2,#3)); #2=RECURSIVE_LIST((#4,#4)); #3=RECURSIVE_LIST((#5,#5)); ",
    );
    use std::fmt::Write as _;
    for id in (4..124).step_by(2) {
        write!(source, "#{id}=RECURSIVE_LIST((#{next},#{next})); #{}=RECURSIVE_LIST((#{other},#{other})); ", id+1, next=id+2, other=id+3).unwrap();
    }
    source.push_str("#124=RECURSIVE_LIST((TEXT_ITEM('leaf'))); #125=RECURSIVE_LIST((TEXT_ITEM('leaf'))); ENDSEC;");
    assert!(matches!(
        source.parse::<Tables>(),
        Err(Error::ReferencedAggregateDuplicate { .. })
    ));
}
