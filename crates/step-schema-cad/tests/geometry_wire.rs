//! Cross-edition geometry attributes from the real CAD schemas.
use step_p21::ast::{EntityInstance, Name, Parameter};
use step_schema_cad::{
    CAD_WIRE,
    ap214e3::automotive_design::attributes::{cartesian_point, representation},
};

#[test]
fn representation_and_point_attributes_are_borrowed_across_cad_editions()
-> Result<(), Box<dyn std::error::Error>> {
    let instance: EntityInstance =
        "#1=ADVANCED_BREP_SHAPE_REPRESENTATION('',(#2,#3),#4);".parse()?;
    assert_eq!(
        CAD_WIRE.attribute(&instance, representation::CONTEXT_OF_ITEMS),
        Some(&Parameter::Ref(Name::Entity(4)))
    );
    assert_eq!(
        CAD_WIRE.attribute(&instance, representation::ITEMS),
        Some(&Parameter::List(vec![
            Parameter::Ref(Name::Entity(2)),
            Parameter::Ref(Name::Entity(3))
        ]))
    );
    let point: EntityInstance =
        "#2=CARTESIAN_POINT('origin',(1.,2.,3.));".parse()?;
    assert_eq!(
        CAD_WIRE.attribute(&point, cartesian_point::COORDINATES),
        Some(&Parameter::List(vec![
            Parameter::Real(1.),
            Parameter::Real(2.),
            Parameter::Real(3.)
        ]))
    );
    let external: EntityInstance = "#1=(CARTESIAN_POINT((1.,2.,3.)) GEOMETRIC_REPRESENTATION_ITEM() POINT() REPRESENTATION_ITEM('origin'));".parse()?;
    assert_eq!(
        CAD_WIRE.attribute(&external, cartesian_point::COORDINATES),
        CAD_WIRE.attribute(&point, cartesian_point::COORDINATES)
    );
    Ok(())
}

#[test]
fn actual_editions_disagree_on_dated_effectivity_wire_order()
-> Result<(), Box<dyn std::error::Error>> {
    use step_schema_cad::{
        ap203::config_control_design as early,
        ap214::automotive_design as automotive,
        ap214e3::automotive_design as automotive_e3,
        ap242e4::ap242_managed_model_based_3d_engineering_mim_lf as managed,
    };
    let slot = early::attributes::dated_effectivity::EFFECTIVITY_START_DATE;
    let id = early::attributes::effectivity::ID;
    // The local slots are START, END in AP203, but END, START in both AP214
    // editions and AP242. The inherited ID never moves.
    for source in [
        "#1=DATED_EFFECTIVITY('lot',#7,#8);",
        "#1=(DATED_EFFECTIVITY(#7,#8) EFFECTIVITY('lot'));",
    ] {
        let instance: EntityInstance = source.parse()?;
        for (schema, expected) in [
            (&early::SCHEMA, 7),
            (&automotive::SCHEMA, 8),
            (&automotive_e3::SCHEMA, 8),
            (&managed::SCHEMA, 8),
        ] {
            assert_eq!(
                schema.attribute(&instance, slot),
                Some(&Parameter::Ref(Name::Entity(expected)))
            );
            assert_eq!(
                schema
                    .component(&instance, "DATED_EFFECTIVITY")
                    .map(<[_]>::len),
                Some(2)
            );
        }
        assert!(CAD_WIRE.attribute(&instance, slot).is_none());
        assert!(CAD_WIRE.component(&instance, "DATED_EFFECTIVITY").is_none());
        assert_eq!(
            CAD_WIRE.attribute(&instance, id),
            Some(&Parameter::String("lot".into()))
        );
    }
    Ok(())
}
