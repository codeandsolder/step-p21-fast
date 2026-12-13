//! A name denotes one logical attribute only when exactly one actual
//! attribute of the selected instance bears that name.
use step_p21::{error::Error, tables::TableInit};

step_p11_derive::inline_express!(
    r"
SCHEMA attribute_dispatch;
    ENTITY root_item;
        amount : INTEGER;
    END_ENTITY;
    ENTITY left_item SUBTYPE OF (root_item);
        cap : INTEGER;
        SELF\root_item.amount RENAMED alias_amount : INTEGER;
    END_ENTITY;
    ENTITY right_item SUBTYPE OF (root_item);
        cap : INTEGER;
    END_ENTITY;
    ENTITY alias_child SUBTYPE OF (left_item);
    END_ENTITY;
    ENTITY plain_child SUBTYPE OF (root_item);
    END_ENTITY;
    TYPE choice = SELECT (root_item);
    END_TYPE;
    ENTITY check_cap;
        items : LIST [0:destination.cap] OF INTEGER;
        destination : choice;
    END_ENTITY;
    ENTITY check_alias;
        items : LIST [0:destination.alias_amount] OF INTEGER;
        destination : root_item;
    END_ENTITY;
    ENTITY check_amount;
        items : LIST [0:destination.amount] OF INTEGER;
        destination : root_item;
    END_ENTITY;
    ENTITY leaf_a;
        count_hint : INTEGER;
    END_ENTITY;
    ENTITY leaf_b;
        count_hint : INTEGER;
    END_ENTITY;
    ENTITY route_base;
    END_ENTITY;
    ENTITY route_a SUBTYPE OF (route_base);
        destination : leaf_a;
    END_ENTITY;
    ENTITY route_b SUBTYPE OF (route_base);
        destination : leaf_b;
    END_ENTITY;
    ENTITY check_route;
        items : LIST [0:route.destination.count_hint] OF INTEGER;
        route : route_base;
    END_ENTITY;
END_SCHEMA;
"
);
use attribute_dispatch::*;

#[test]
fn same_name_uses_the_unique_actual_attribute_or_indeterminate() {
    for record in ["LEFT_ITEM(7,2)", "RIGHT_ITEM(7,2)", "ALIAS_CHILD(7,2)"] {
        let source =
            format!("DATA; #1=CHECK_CAP((1,2),#2); #2={record}; ENDSEC;");
        let table: Tables = source.parse().unwrap();
        table.validate_references().unwrap();
        assert!(matches!(
            source.replace("((1,2)", "((1,2,3)").parse::<Tables>(),
            Err(Error::ReferencedNumericDomain { source_id: 1, .. })
        ));
    }
    for record in [
        "PLAIN_CHILD(1)",
        "(ROOT_ITEM(1) LEFT_ITEM(1) RIGHT_ITEM(2))",
    ] {
        let source =
            format!("DATA; #1=CHECK_CAP((1,2,3),#2); #2={record}; ENDSEC;");
        let table: Tables = source.parse().unwrap();
        table.validate_references().unwrap();
    }
}

#[test]
fn aliases_require_introducing_facet_and_shared_slots_are_not_ambiguous() {
    for record in [
        "LEFT_ITEM(2,7)",
        "ALIAS_CHILD(2,7)",
        "(ROOT_ITEM(2) LEFT_ITEM(7) RIGHT_ITEM(8))",
    ] {
        for keyword in ["CHECK_ALIAS", "CHECK_AMOUNT"] {
            let source =
                format!("DATA; #1={keyword}((1,2,3),#2); #2={record}; ENDSEC;");
            assert!(matches!(
                source.parse::<Tables>(),
                Err(Error::ReferencedNumericDomain { .. })
            ));
        }
    }
    let table: Tables =
        "DATA; #1=CHECK_ALIAS((1,2,3),#2); #2=RIGHT_ITEM(1,1); ENDSEC;"
            .parse()
            .unwrap();
    table.validate_references().unwrap();
    assert!(matches!(
        "DATA; #1=CHECK_AMOUNT((1,2,3),#2); #2=RIGHT_ITEM(1,1); ENDSEC;"
            .parse::<Tables>(),
        Err(Error::ReferencedNumericDomain { .. })
    ));
}

#[test]
fn multihop_dispatch_checks_actual_branches_and_rolls_back() {
    for (route, leaf) in [("ROUTE_A", "LEAF_A"), ("ROUTE_B", "LEAF_B")] {
        let mut table: Tables =
            "DATA; #1=CHECK_ROUTE((1,2,3),#2); ENDSEC;".parse().unwrap();
        let middle = format!("DATA; #2={route}(#3); ENDSEC;");
        table.append_data_section(&middle.parse().unwrap()).unwrap();
        let before = table.clone();
        let bad = format!("DATA; #3={leaf}(2); ENDSEC;");
        assert!(matches!(
            table.append_data_section(&bad.parse().unwrap()),
            Err(Error::ReferencedNumericDomain { source_id: 1, .. })
        ));
        assert_eq!(table, before);
        let good = format!("DATA; #3={leaf}(3); ENDSEC;");
        table.append_data_section(&good.parse().unwrap()).unwrap();
        table.validate_references().unwrap();
    }
    let table: Tables = "DATA; #1=CHECK_ROUTE((1,2,3),#2); #2=(ROUTE_BASE() ROUTE_A(#3) ROUTE_B(#4)); #3=LEAF_A(1); #4=LEAF_B(2); ENDSEC;".parse().unwrap();
    table.validate_references().unwrap();
}
