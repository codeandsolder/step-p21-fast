use nom::Finish;
use serde::Deserialize;
use step_p21::{ast::*, parser::exchange};

#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
enum MagicaQuartet {
    #[serde(rename = "MAMI_TOMOE")]
    MamiTomoe,
    #[serde(rename = "MADOKA_KANAME")]
    MadokaKaname,
    #[serde(rename = "SAYAKA_MIKI")]
    SayakaMiki,
    #[serde(rename = "KYOKO_SAKURA")]
    KyokoSakura,
    #[serde(rename = "HOMURA_AKEMI")]
    HomuraAkemi,
}

#[test]
fn enum_deserialize() {
    let (residual, p): (_, Parameter) =
        exchange::parameter(".HOMURA_AKEMI.").finish().unwrap();
    assert_eq!(residual, "");
    assert_eq!(p, Parameter::Enumeration("HOMURA_AKEMI".to_string()));

    let a: MagicaQuartet = Deserialize::deserialize(&p).unwrap();
    assert_eq!(a, MagicaQuartet::HomuraAkemi);
}
