//! Narrowed explicit domains are checked without altering the wire mapping.
use step_p21::{
    error::Error,
    tables::{EntityTable, TableInit},
};

step_p11_derive::inline_express!(
    r"
SCHEMA narrowing;
    TYPE amount = NUMBER;
    END_TYPE;
    TYPE caption = STRING;
    END_TYPE;
    TYPE caption_alias = caption;
    END_TYPE;
    TYPE choices = SELECT (amount, caption);
    END_TYPE;
    TYPE captions = SELECT (caption_alias);
    END_TYPE;
    TYPE logical_values = LIST [0:?] OF LOGICAL;
    END_TYPE;
    ENTITY root;
        score : NUMBER;
        text : OPTIONAL STRING;
        flags : logical_values;
        selected : choices;
    END_ENTITY;
    ENTITY restricted SUBTYPE OF (root);
        SELF\root.score : INTEGER;
        SELF\root.text : STRING(hint) FIXED;
        SELF\root.flags : LIST [1:hint] OF UNIQUE BOOLEAN;
        SELF\root.selected : captions;
        hint : INTEGER;
    END_ENTITY;
    ENTITY another SUBTYPE OF (root);
        SELF\root.text : STRING(3);
    END_ENTITY;
    ENTITY combined SUBTYPE OF (restricted,another);
    END_ENTITY;
    ENTITY nested_root;
        groups : LIST [0:?] OF LIST [0:?] OF choices;
    END_ENTITY;
    ENTITY nested_child SUBTYPE OF (nested_root);
        SELF\nested_root.groups : LIST [1:2] OF LIST [1:2] OF UNIQUE caption;
    END_ENTITY;
    ENTITY numeric_root;
        count_hint : NUMBER;
    END_ENTITY;
    ENTITY numeric_child SUBTYPE OF (numeric_root);
        SELF\numeric_root.count_hint : INTEGER;
        data : LIST [0:count_hint] OF INTEGER;
    END_ENTITY;
    ENTITY flag_root;
        flag : OPTIONAL LOGICAL;
    END_ENTITY;
    ENTITY flag_child SUBTYPE OF (flag_root);
        SELF\flag_root.flag : BOOLEAN;
    END_ENTITY;
    ENTITY item;
    END_ENTITY;
    ENTITY left SUBTYPE OF (item);
    END_ENTITY;
    ENTITY right SUBTYPE OF (item);
    END_ENTITY;
    ENTITY other SUBTYPE OF (item);
    END_ENTITY;
    TYPE allowed_items = SELECT (left, right);
    END_TYPE;
    ENTITY collection;
        items : SET [1:?] OF item;
    END_ENTITY;
    ENTITY narrowed_collection SUBTYPE OF (collection);
        SELF\collection.items : SET [1:?] OF allowed_items;
    END_ENTITY;
END_SCHEMA;
"
);
use narrowing::*;

const VALID: &str = "RESTRICTED(3.0,'abc',(.T.,.F.),CAPTION('x'),3)";

#[test]
fn original_supertype_encoding_is_preserved() {
    let source = format!(
        "DATA; #1={VALID}; #2=(RESTRICTED(3) ROOT(3.0,'abc',(.T.,.F.),CAPTION('x'))); ENDSEC;"
    );
    let table: Tables = source.parse().unwrap();
    let first = EntityTable::<RestrictedHolder>::get_owned(&table, 1).unwrap();
    let second = EntityTable::<RestrictedHolder>::get_owned(&table, 2).unwrap();
    assert_eq!(first, second);
    assert_eq!(first.root.score, 3.0);
    assert_eq!(first.root.text.as_deref(), Some("abc"));
    assert_eq!(
        first.root.selected,
        Choices::Caption(Box::new(Caption("x".to_owned())))
    );
}

#[test]
fn narrowed_scalar_width_cardinality_uniqueness_and_select_domains_are_checked()
{
    let mut table: Tables =
        format!("DATA; #1={VALID}; ENDSEC;").parse().unwrap();
    for invalid in [
        VALID.replace("3.0", "3.5"),
        VALID.replace("'abc'", "$"),
        VALID.replace("'abc'", "'abcd'"),
        VALID.replace("(.T.,.F.)", "()"),
        VALID.replace("(.T.,.F.)", "(.U.)"),
        VALID.replace("(.T.,.F.)", "(.T.,.T.)"),
        VALID.replace("CAPTION('x')", "AMOUNT(1.0)"),
        VALID.replace("CAPTION('x')", "CAPTION_ALIAS('x')"),
    ] {
        let section = format!("DATA; #2={VALID}; #3={invalid}; ENDSEC;")
            .parse()
            .unwrap();
        assert!(
            matches!(
                table.append_data_section(&section),
                Err(Error::EntityAttribute { .. })
            ),
            "{invalid}"
        );
        assert_eq!(table.restricted_holders().len(), 1);
    }
    // Base instances retain their original broader domain.
    let table: Tables = "DATA; #1=ROOT(1.5,$,(.U.,.U.),AMOUNT(2.5)); ENDSEC;"
        .parse()
        .unwrap();
    assert_eq!(
        EntityTable::<RootHolder>::get_owned(&table, 1)
            .unwrap()
            .score,
        1.5
    );
}

#[test]
fn all_facets_constrain_the_same_wire_slot() {
    let table: Tables = "DATA; #1=(ROOT(3.0,'abc',(.T.),CAPTION('x')) RESTRICTED(3) ANOTHER()); ENDSEC;".parse().unwrap();
    assert_eq!(
        EntityTable::<RootAnyHolder>::matching_holders(&table, 1)
            .unwrap()
            .len(),
        2
    );
    for invalid in [
        "COMBINED(3.0,'abcd',(.T.),CAPTION('x'),4)",
        "(ANOTHER() ROOT(3.0,'abcd',(.T.),CAPTION('x')) RESTRICTED(4))",
    ] {
        assert!(
            format!("DATA; #1={invalid}; ENDSEC;")
                .parse::<Tables>()
                .is_err(),
            "{invalid}"
        );
    }
}

#[test]
fn nested_aggregates_keep_original_selected_keywords_and_enforce_narrowed_elements()
 {
    let table: Tables =
        "DATA; #1=NESTED_CHILD(((CAPTION('a'),CAPTION('b')))); ENDSEC;"
            .parse()
            .unwrap();
    assert_eq!(
        EntityTable::<NestedChildHolder>::get_owned(&table, 1)
            .unwrap()
            .nested_root
            .groups[0]
            .len(),
        2
    );
    for invalid in [
        "NESTED_CHILD(())",
        "NESTED_CHILD(((CAPTION('a'),CAPTION('a'))))",
        "NESTED_CHILD(((AMOUNT(1.))))",
        "NESTED_CHILD((('a')))",
        "FLAG_CHILD($)",
        "FLAG_CHILD(.U.)",
    ] {
        assert!(
            format!("DATA; #1={invalid}; ENDSEC;")
                .parse::<Tables>()
                .is_err(),
            "{invalid}"
        );
    }
}

#[test]
fn narrowed_integer_bounds_accept_original_real_encoding() {
    let table: Tables = "DATA; #1=NUMERIC_CHILD(2.0,(1,2)); ENDSEC;"
        .parse()
        .unwrap();
    assert_eq!(
        EntityTable::<NumericChildHolder>::get_owned(&table, 1)
            .unwrap()
            .data,
        vec![1, 2]
    );
    for record in ["NUMERIC_CHILD(2.5,(1,2))", "NUMERIC_CHILD(2.0,(1,2,3))"] {
        assert!(
            format!("DATA; #1={record}; ENDSEC;")
                .parse::<Tables>()
                .is_err(),
            "{record}"
        );
    }
}

#[test]
fn entity_select_restriction_keeps_original_reference_encoding() {
    let table: Tables = "DATA; #1=NARROWED_COLLECTION((#2,#3)); #2=LEFT(); #3=RIGHT(); #4=OTHER(); #5=COLLECTION((#4)); ENDSEC;"
        .parse()
        .unwrap();
    assert_eq!(
        EntityTable::<NarrowedCollectionHolder>::get_owned(&table, 1)
            .unwrap()
            .collection
            .items
            .len(),
        2
    );
    assert!(
        "DATA; #1=NARROWED_COLLECTION((#2)); #2=OTHER(); ENDSEC;"
            .parse::<Tables>()
            .is_err()
    );
}
