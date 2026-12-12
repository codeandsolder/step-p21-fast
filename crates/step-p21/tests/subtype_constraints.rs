//! Constraint membership and abstract coverage at the exchange boundary.
use step_p21::{
    error::Error,
    tables::{EntityTable, TableInit},
};

step_p11_derive::inline_express!(
    r"
    SCHEMA rules;
      ENTITY person ABSTRACT SUPERTYPE OF (ONEOF (employee, student) AND ONEOF (citizen, visitor));
        name : STRING;
      END_ENTITY;
      ENTITY employee SUBTYPE OF (person);
        salary : INTEGER;
      END_ENTITY;
      ENTITY student SUBTYPE OF (person);
        school : STRING;
      END_ENTITY;
      ENTITY citizen SUBTYPE OF (person);
      END_ENTITY;
      ENTITY visitor SUBTYPE OF (person);
      END_ENTITY;
      ENTITY worker SUBTYPE OF (employee, citizen);
      END_ENTITY;
      ENTITY entity_ref;
        who : person;
      END_ENTITY;
      ENTITY pet;
      END_ENTITY;
      ENTITY dog SUBTYPE OF (pet);
      END_ENTITY;
      ENTITY cat SUBTYPE OF (pet);
      END_ENTITY;
      SUBTYPE_CONSTRAINT pet_rule FOR pet;
        ABSTRACT SUPERTYPE;
        ONEOF(dog, cat);
      END_SUBTYPE_CONSTRAINT;
      ENTITY object;
      END_ENTITY;
      ENTITY covered SUBTYPE OF (object);
      END_ENTITY;
      ENTITY covered_again SUBTYPE OF (object);
      END_ENTITY;
      ENTITY other SUBTYPE OF (object);
      END_ENTITY;
      SUBTYPE_CONSTRAINT coverage FOR object;
        TOTAL_OVER(covered, covered_again);
      END_SUBTYPE_CONSTRAINT;
    END_SCHEMA;
    "
);
use rules::*;

#[test]
fn conjunction_accepts_multiple_leaf_instances_and_single_leaf_multiple_inheritance()
 {
    let table: Tables = "DATA; #1=(PERSON('A') EMPLOYEE(12) CITIZEN()); #2=WORKER('B',34); #3=ENTITY_REF(#1); ENDSEC;".parse().unwrap();
    let complex = table.complex_instances().unwrap().get(1).unwrap();
    assert_eq!(complex.leaves(), &["CITIZEN", "EMPLOYEE"]);
    assert_eq!(
        EntityTable::<EmployeeHolder>::get_owned(&table, 1)
            .unwrap()
            .salary,
        12
    );
    assert_eq!(
        EntityTable::<WorkerHolder>::get_owned(&table, 2)
            .unwrap()
            .employee
            .salary,
        34
    );
    let view = EntityTable::<EntityRefHolder>::get_holder(&table, 3)
        .unwrap()
        .unwrap();
    let projections = view.who.resolve_holders(&table).unwrap();
    assert_eq!(projections.len(), 2);
    assert!(
        projections
            .iter()
            .any(|projection| projection.type_name == "CITIZEN")
    );
    assert!(
        projections
            .iter()
            .any(|projection| projection.type_name == "EMPLOYEE")
    );
    let matches =
        EntityTable::<PersonAnyHolder>::matching_holders(&table, 2).unwrap();
    assert_eq!(matches.len(), 1);
    assert_eq!(matches[0].type_name, "WORKER");
}

#[test]
fn illegal_subtype_combinations_rejected_before_commit() {
    for source in [
        "PERSON('A')",
        "EMPLOYEE('A',1)",
        "STUDENT('A','s')",
        "(PERSON('A') EMPLOYEE(1) STUDENT('s') CITIZEN())",
        "(PERSON('A') EMPLOYEE(1) CITIZEN() VISITOR())",
        "(PERSON('A') CITIZEN())",
    ] {
        let result = format!("DATA; #1={source}; ENDSEC;").parse::<Tables>();
        assert!(
            matches!(
                result,
                Err(Error::AbstractEntity(_)
                    | Error::InvalidSubtypeCombination { .. })
            ),
            "{source}: {result:?}"
        );
    }
}

#[test]
fn separate_abstract_and_total_coverage_constraints_are_enforced() {
    for source in ["PET()", "(PET() DOG() CAT())", "OBJECT()", "OTHER()"] {
        let result = format!("DATA; #1={source}; ENDSEC;").parse::<Tables>();
        assert!(result.is_err(), "{source}");
    }
    for source in [
        "DOG()",
        "CAT()",
        "COVERED()",
        "COVERED_AGAIN()",
        "(OBJECT() COVERED() OTHER())",
    ] {
        let result = format!("DATA; #1={source}; ENDSEC;").parse::<Tables>();
        assert!(result.is_ok(), "{source}: {result:?}");
    }
}
