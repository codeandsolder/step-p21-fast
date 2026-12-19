//! Borrow schema-derived slots without constructing typed holder tables.
use step_p21::{
    ast::{EntityInstance, Parameter},
    graph::build_index,
    source::{StepSection, StepValue},
};

step_p11_derive::inline_express_wire!(
    r"
SCHEMA test_wire;
    ENTITY leaf SUBTYPE OF (right,left,empty);
        values : LIST [1:?] OF INTEGER;
    END_ENTITY;
    ENTITY root;
        tag : INTEGER;
    END_ENTITY;
    ENTITY left SUBTYPE OF (root);
        label : STRING;
    END_ENTITY;
    ENTITY right SUBTYPE OF (root);
        flag : BOOLEAN;
    END_ENTITY;
    ENTITY empty SUBTYPE OF (root);
    END_ENTITY;
    ENTITY derived SUBTYPE OF (root);
    DERIVE
        SELF\root.tag : INTEGER := 7;
    END_ENTITY;
    ENTITY renamed_leaf SUBTYPE OF (root);
        SELF\root.tag RENAMED marker : INTEGER;
        extra : STRING;
    END_ENTITY;
END_SCHEMA;
"
);
use test_wire::{
    SCHEMA,
    attributes::{leaf, left, renamed_leaf, right, root},
};

#[test]
fn inherited_slots_have_the_same_values_in_both_wire_mappings()
-> anyhow::Result<()> {
    for source in [
        "#1=LEAF(42,.T.,'left',(1,2,3));",
        "#1=(EMPTY() LEAF((1,2,3)) LEFT('left') RIGHT(.T.) ROOT(42));",
        "#1=(ROOT(42) LEFT('left') RIGHT(.T.) LEAF((1,2,3)) EMPTY());",
    ] {
        let entity: EntityInstance = source.parse()?;
        assert_eq!(
            SCHEMA.attribute(&entity, root::TAG),
            Some(&Parameter::Integer(42))
        );
        assert_eq!(
            SCHEMA.attribute(&entity, left::LABEL),
            Some(&Parameter::String("left".into()))
        );
        assert_eq!(
            SCHEMA.attribute(&entity, right::FLAG),
            Some(&Parameter::Enumeration("T".into()))
        );
        assert_eq!(
            SCHEMA.attribute(&entity, leaf::VALUES),
            Some(&Parameter::List(vec![
                Parameter::Integer(1),
                Parameter::Integer(2),
                Parameter::Integer(3)
            ]))
        );
        assert_eq!(SCHEMA.component(&entity, "EMPTY"), Some([].as_slice()));
        let entities = [entity];
        let index = build_index(&entities);
        let source = StepSection::new(0, &entities, &index);
        let located = source
            .entity(1)
            .ok_or_else(|| anyhow::anyhow!("entity missing"))?;
        assert_eq!(
            located
                .attribute(&SCHEMA, left::LABEL)
                .and_then(StepValue::string),
            Some("left")
        );
        let list = located
            .attribute(&SCHEMA, leaf::VALUES)
            .and_then(StepValue::list)
            .ok_or_else(|| anyhow::anyhow!("list missing"))?;
        assert_eq!(list.len(), 3);
    }
    Ok(())
}

#[test]
fn malformed_or_unknown_wire_layouts_do_not_return_misaligned_values()
-> anyhow::Result<()> {
    for source in [
        "#1=LEAF(42,.T.,'left');",
        "#1=LEAF(42,.T.,'left',(1,2,3),$);",
        "#1=UNKNOWN(42);",
        "#1=(ROOT(42) ROOT(43));",
        "#1=(ROOT(42,43));",
        "#1=(LEFT('left') RIGHT(.T.));",
    ] {
        let entity: EntityInstance = source.parse()?;
        assert!(SCHEMA.attribute(&entity, root::TAG).is_none(), "{source}");
    }
    // Tolerant structural reads do not impose whole-instance validation:
    // an unrelated exporter extension does not invalidate a known component.
    let entity: EntityInstance = "#1=(ROOT(42) VENDOR_EXTENSION());".parse()?;
    assert_eq!(
        SCHEMA.attribute(&entity, root::TAG),
        Some(&Parameter::Integer(42))
    );
    Ok(())
}

#[test]
fn redeclarations_keep_the_original_slot_and_omitted_values_are_preserved()
-> anyhow::Result<()> {
    let derived: EntityInstance = "#1=DERIVED(*);".parse()?;
    assert_eq!(
        SCHEMA.attribute(&derived, root::TAG),
        Some(&Parameter::Omitted)
    );
    let renamed_leaf: EntityInstance =
        "#2=RENAMED_LEAF(42,'extra');".parse()?;
    assert_eq!(
        SCHEMA.attribute(&renamed_leaf, root::TAG),
        Some(&Parameter::Integer(42))
    );
    assert_eq!(
        SCHEMA.attribute(&renamed_leaf, renamed_leaf::EXTRA),
        Some(&Parameter::String("extra".into()))
    );
    Ok(())
}

step_p11_derive::inline_express_wire!(
    "SCHEMA edition_one;
        ENTITY pair;
            x : INTEGER;
            y : INTEGER;
        END_ENTITY;
    END_SCHEMA;
    SCHEMA edition_two;
        ENTITY pair;
            y : INTEGER;
            x : INTEGER;
        END_ENTITY;
    END_SCHEMA;
    SCHEMA edition_three;
        ENTITY pair;
            x : INTEGER;
            y : INTEGER;
            z : INTEGER;
        END_ENTITY;
    END_SCHEMA;"
);

#[test]
fn schema_sets_require_agreement_on_actual_wire_positions() -> anyhow::Result<()>
{
    use step_p21::schema::WireSchemaSet;
    static SCHEMAS: WireSchemaSet = WireSchemaSet::new(&[
        &edition_one::SCHEMA,
        &edition_two::SCHEMA,
        &edition_three::SCHEMA,
    ]);
    let attribute = edition_one::attributes::pair::X;
    let ambiguous: EntityInstance = "#1=PAIR(7,7);".parse()?;
    assert_eq!(
        edition_one::SCHEMA.attribute(&ambiguous, attribute),
        Some(&Parameter::Integer(7))
    );
    assert_eq!(
        edition_two::SCHEMA.attribute(&ambiguous, attribute),
        Some(&Parameter::Integer(7))
    );
    assert!(SCHEMAS.attribute(&ambiguous, attribute).is_none());
    let newer: EntityInstance = "#1=PAIR(1,2,3);".parse()?;
    assert_eq!(
        SCHEMAS.attribute(&newer, attribute),
        Some(&Parameter::Integer(1))
    );
    let external: EntityInstance = "#1=(PAIR(7,7));".parse()?;
    assert!(SCHEMAS.attribute(&external, attribute).is_none());
    Ok(())
}

step_p11_derive::inline_express_wire!(
    "SCHEMA edition_missing;
        ENTITY pair;
            other : INTEGER;
            y : INTEGER;
        END_ENTITY;
    END_SCHEMA;"
);

#[test]
fn matching_edition_without_attribute_vetoes_consensus() -> anyhow::Result<()> {
    use step_p21::schema::WireSchemaSet;
    static SCHEMAS: WireSchemaSet =
        WireSchemaSet::new(&[&edition_one::SCHEMA, &edition_missing::SCHEMA]);
    for source in ["#1=PAIR(7,8);", "#1=(PAIR(7,8));"] {
        let entity: EntityInstance = source.parse()?;
        let attribute = edition_one::attributes::pair::X;
        assert_eq!(
            edition_one::SCHEMA.attribute(&entity, attribute),
            Some(&Parameter::Integer(7))
        );
        assert!(SCHEMAS.attribute(&entity, attribute).is_none());
    }
    Ok(())
}

step_p11_derive::inline_express_wire!(
    "SCHEMA inherited_one;
        ENTITY root; x : INTEGER; y : INTEGER; END_ENTITY;
        ENTITY leaf SUBTYPE OF (root); z : INTEGER; END_ENTITY;
    END_SCHEMA;
    SCHEMA inherited_two;
        ENTITY root; y : INTEGER; x : INTEGER; END_ENTITY;
        ENTITY leaf SUBTYPE OF (root); z : INTEGER; END_ENTITY;
    END_SCHEMA;
    SCHEMA inherited_three;
        ENTITY root; x : INTEGER; y : INTEGER; END_ENTITY;
        ENTITY leaf SUBTYPE OF (root); z : INTEGER; END_ENTITY;
    END_SCHEMA;
    SCHEMA inherited_four;
        ENTITY leaf; x : INTEGER; y : INTEGER; z : INTEGER; END_ENTITY;
    END_SCHEMA;"
);

#[test]
fn cross_edition_index_preserves_inherited_attribute_identity()
-> anyhow::Result<()> {
    use step_p21::schema::WireSchemaSet;
    static AGREE: WireSchemaSet =
        WireSchemaSet::new(&[&inherited_one::SCHEMA, &inherited_three::SCHEMA]);
    static REORDER: WireSchemaSet = WireSchemaSet::new(&[
        &inherited_one::SCHEMA,
        &inherited_two::SCHEMA,
        &inherited_three::SCHEMA,
    ]);
    static NO_ANCESTOR: WireSchemaSet =
        WireSchemaSet::new(&[&inherited_one::SCHEMA, &inherited_four::SCHEMA]);
    let slot = inherited_one::attributes::root::X;
    let leaf: EntityInstance = "#1=LEAF(7,7,9);".parse()?;
    assert_eq!(AGREE.attribute(&leaf, slot), Some(&Parameter::Integer(7)));
    assert!(REORDER.attribute(&leaf, slot).is_none());
    assert!(NO_ANCESTOR.attribute(&leaf, slot).is_none());
    assert_eq!(
        REORDER.attribute(&leaf, inherited_one::attributes::leaf::Z),
        Some(&Parameter::Integer(9))
    );
    assert!(
        REORDER
            .attribute(&"#1=(ROOT(7,7) LEAF(9));".parse()?, slot)
            .is_none()
    );
    Ok(())
}
