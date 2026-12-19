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
