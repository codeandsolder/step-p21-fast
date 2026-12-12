//! Part 21 bit strings preserve length and distinguish bits from aggregates.
use serde::{Deserialize, Serialize};
use step_p21::{
    ast::{Parameter, Record, ser::to_record},
    primitive::Binary,
    tables::EntityTable,
};

step_p11_derive::inline_express!(
    r"
SCHEMA bit_values;
    TYPE packet = BINARY(5) FIXED;
    END_TYPE;
    TYPE selection = SELECT (packet);
    END_TYPE;
    ENTITY sample;
        data : BINARY;
        flags : BINARY(3);
        chosen : selection;
        distinct_values : SET [1:?] OF BINARY;
    END_ENTITY;
END_SCHEMA;
"
);
use bit_values::*;

#[test]
fn binary_roundtrips_all_padding_positions_and_leading_zero_bits() {
    for (wire, bits, bytes) in [
        (r#""0""#, 0, &[][..]),
        (r#""31""#, 1, &[1][..]),
        (r#""21""#, 2, &[1][..]),
        (r#""11""#, 3, &[1][..]),
        (r#""01""#, 4, &[1][..]),
        (r#""301""#, 5, &[1][..]),
        (r#""0FF""#, 8, &[255][..]),
        (r#""10ABC""#, 15, &[10, 188][..]),
        (r#""0ABCD""#, 16, &[171, 205][..]),
    ] {
        let parameter: Parameter = wire.parse().unwrap();
        let value = Binary::deserialize(&parameter).unwrap();
        assert_eq!(value, Binary::new(bits, bytes.to_vec()).unwrap());
        assert_eq!(value.to_string(), wire);
        #[derive(Serialize)]
        struct Example<'a> {
            bits: &'a Binary,
        }
        let record = to_record(&Example { bits: &value }).unwrap();
        assert_eq!(record.parameter, Parameter::List(vec![parameter]));
    }
}

#[test]
fn arbitrary_bit_lengths_preserve_zero_prefixes_and_packed_bytes() {
    for bit_len in 0_usize..=129 {
        let count = bit_len.div_ceil(8);
        for pattern in [0_u8, 0x55, 0xaa, 0xff] {
            let mut bytes = vec![pattern; count];
            if !bit_len.is_multiple_of(8)
                && let Some(first) = bytes.first_mut()
            {
                *first &= 0xff >> (8 - bit_len % 8);
            }
            let original = Binary::new(bit_len, bytes).unwrap();
            let wire = original.to_string();
            assert_eq!(wire.parse::<Binary>().unwrap(), original);
            let parameter: Parameter = wire.parse().unwrap();
            assert_eq!(Binary::deserialize(&parameter).unwrap(), original);
        }
    }
}

#[test]
fn invalid_binary_and_other_parameter_kinds_are_rejected() {
    for wire in [
        r#""""#,
        r#""4""#,
        r#""3""#,
        r#""3F""#,
        r#""2F""#,
        r#""1F""#,
        r#""0ab""#,
        r#""0G""#,
        r#""01 2""#,
        r#""01"#,
    ] {
        assert!(wire.parse::<Parameter>().is_err(), "{wire}");
    }
    assert!(Binary::new(1, vec![2]).is_err());
    assert!(Binary::new(8, vec![]).is_err());
    assert!(
        Binary::deserialize(&"'01'".parse::<Parameter>().unwrap()).is_err()
    );
    assert!(
        Binary::deserialize(&"(1,2)".parse::<Parameter>().unwrap()).is_err()
    );
    assert!(
        Vec::<u8>::deserialize(&r#""0AB""#.parse::<Parameter>().unwrap())
            .is_err()
    );
}

#[test]
fn schema_binary_domains_use_bit_count_not_byte_count() {
    let source =
        r#"DATA; #1=SAMPLE("301","11",PACKET("31F"),("31","21")); ENDSEC;"#;
    let table: Tables = source.parse().unwrap();
    let value = EntityTable::<SampleHolder>::get_owned(&table, 1).unwrap();
    assert_eq!(value.data.bit_len(), 5);
    assert_eq!(value.flags.bit_len(), 3);
    assert_eq!(
        value.chosen,
        Selection::Packet(Box::new(Packet(Binary::new(5, vec![31]).unwrap())))
    );
    assert_ne!(value.distinct_values[0], value.distinct_values[1]);
    for invalid in [
        source.replace(r#""11""#, r#""01""#),
        source.replace(r#""31F""#, r#""11""#),
        source.replace(r#"("31","21")"#, r#"("31","31")"#),
        source.replace(r#""301""#, "(1)"),
    ] {
        assert!(invalid.parse::<Tables>().is_err(), "{invalid}");
    }
    let record: Record = r#"PACKET("31F")"#.parse().unwrap();
    assert_eq!(
        SelectionHolder::deserialize(&record).unwrap(),
        SelectionHolder::Packet(Box::new(PacketHolder(
            Binary::new(5, vec![31]).unwrap()
        )))
    );
}
