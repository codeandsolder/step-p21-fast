//! Parse the associated attribute `#[holder(...)]` with `#[derive(Holder)]`
//!
//! Supported attributes:
//!
//! - `#[holder(table = {path::to::table::struct})]`
//! - `#[holder(field = {field_ident})]`
//! - `#[holder(entity)]` for schema-aware entity hydration
//! - `#[holder(supertype)]` for an embedded inherited holder
//! - `#[holder(use_place_holder)]`
//! - `#[holder(generate_deserialize)]`
//! - `#[holder(name = "STEP_KEYWORD")]` to preserve wire identity
//! - `#[holder(eq)]` to derive `Eq` on the generated holder

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FieldMapping {
    #[default]
    Direct,
    Reference,
    Supertype,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EntityKind {
    #[default]
    None,
    Concrete,
    Abstract,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HolderAttr {
    pub table: Option<syn::Path>,
    pub field: Option<syn::Member>,
    pub name: Option<String>,
    pub entity: EntityKind,
    pub subtype_constraint: Option<syn::Expr>,
    pub total_over: Vec<syn::Expr>,
    pub derived_slots: Vec<syn::Expr>,
    pub numeric_derivations: Vec<syn::Expr>,
    pub attribute_restrictions: Vec<syn::Expr>,
    pub domain: Option<syn::Expr>,
    pub mapping: FieldMapping,
    pub generate_deserialize: bool,
    pub derive_eq: bool,
}

impl HolderAttr {
    pub fn parse(attrs: &[syn::Attribute]) -> syn::Result<Self> {
        let mut table = None;
        let mut field = None;
        let mut name = None;
        let mut entity = EntityKind::None;
        let mut subtype_constraint = None;
        let mut total_over = Vec::new();
        let mut derived_slots = Vec::new();
        let mut numeric_derivations = Vec::new();
        let mut attribute_restrictions = Vec::new();
        let mut domain = None;
        let mut mapping = FieldMapping::Direct;
        let mut generate_deserialize = false;
        let mut derive_eq = false;

        for attr in attrs {
            // Only read `#[holder(...)]`
            if let Some(ident) = attr.meta.path().get_ident() {
                if ident != "holder" {
                    continue;
                }
            } else {
                continue;
            }

            match attr.parse_args().map_err(|error: syn::Error| {
                syn::Error::new(
                    error.span(),
                    format!("invalid #[holder] attribute: {error}"),
                )
            })? {
                Attr::Table(path) => {
                    table = Some(path);
                }
                Attr::Field(ident) => {
                    field = Some(ident);
                }
                Attr::Name(keyword) => {
                    if name.replace(keyword.value()).is_some() {
                        return Err(syn::Error::new_spanned(
                            keyword,
                            "duplicate holder name",
                        ));
                    }
                }
                Attr::Entity => entity = EntityKind::Concrete,
                Attr::AbstractEntity => entity = EntityKind::Abstract,
                Attr::SubtypeConstraint(expr) => {
                    if subtype_constraint.replace(expr).is_some() {
                        return Err(syn::Error::new_spanned(
                            attr,
                            "duplicate subtype constraint",
                        ));
                    }
                }
                Attr::TotalOver(expr) => total_over.push(expr),
                Attr::DerivedSlot(expr) => derived_slots.push(expr),
                Attr::NumericDerivation(expr) => numeric_derivations.push(expr),
                Attr::AttributeRestriction(expr) => {
                    attribute_restrictions.push(expr)
                }
                Attr::Domain(expr) => {
                    if domain.replace(expr).is_some() {
                        return Err(syn::Error::new_spanned(
                            attr,
                            "duplicate holder domain",
                        ));
                    }
                }
                kind @ (Attr::Supertype | Attr::PlaceHolder) => {
                    if mapping != FieldMapping::Direct {
                        return Err(syn::Error::new_spanned(
                            attr,
                            "a field can have only one holder mapping",
                        ));
                    }
                    mapping = if matches!(kind, Attr::Supertype) {
                        FieldMapping::Supertype
                    } else {
                        FieldMapping::Reference
                    };
                }
                Attr::GenerateDeserialize => {
                    generate_deserialize = true;
                }
                Attr::Eq => {
                    derive_eq = true;
                }
            }
        }
        Ok(Self {
            table,
            field,
            name,
            entity,
            subtype_constraint,
            total_over,
            derived_slots,
            numeric_derivations,
            attribute_restrictions,
            domain,
            mapping,
            generate_deserialize,
            derive_eq,
        })
    }
}

#[derive(Debug, PartialEq)]
enum Attr {
    Table(syn::Path),
    Field(syn::Member),
    Name(syn::LitStr),
    Entity,
    AbstractEntity,
    SubtypeConstraint(syn::Expr),
    TotalOver(syn::Expr),
    DerivedSlot(syn::Expr),
    NumericDerivation(syn::Expr),
    AttributeRestriction(syn::Expr),
    Domain(syn::Expr),
    Supertype,
    PlaceHolder,
    GenerateDeserialize,
    Eq,
}

impl syn::parse::Parse for Attr {
    fn parse(input: syn::parse::ParseStream) -> syn::parse::Result<Self> {
        let ident: syn::Ident = input.parse()?;
        match ident.to_string().as_str() {
            "table" => {
                let _eq: syn::Token![=] = input.parse()?;
                let path = input.parse()?;
                Ok(Self::Table(path))
            }
            "field" => {
                let _eq: syn::Token![=] = input.parse()?;
                let member = input.parse()?;
                Ok(Self::Field(member))
            }
            "name" => {
                let _eq: syn::Token![=] = input.parse()?;
                let name: syn::LitStr = input.parse()?;
                let value = name.value();
                let keyword = value.strip_prefix('!').unwrap_or(&value);
                let valid = matches!(keyword.as_bytes(), [first, rest @ ..]
                    if (first.is_ascii_uppercase() || *first == b'_')
                        && rest.iter().all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit() || *byte == b'_'));
                if !valid {
                    return Err(syn::Error::new_spanned(
                        name,
                        "expected a STEP keyword",
                    ));
                }
                Ok(Self::Name(name))
            }
            "entity" => Ok(Self::Entity),
            "abstract_entity" => Ok(Self::AbstractEntity),
            "subtype_constraint" => {
                let _: syn::Token![=] = input.parse()?;
                Ok(Self::SubtypeConstraint(input.parse()?))
            }
            "total_over" => {
                let _: syn::Token![=] = input.parse()?;
                Ok(Self::TotalOver(input.parse()?))
            }
            "domain" => {
                let _: syn::Token![=] = input.parse()?;
                Ok(Self::Domain(input.parse()?))
            }
            "attribute_restriction" => {
                let _: syn::Token![=] = input.parse()?;
                Ok(Self::AttributeRestriction(input.parse()?))
            }
            "numeric_derivation" => {
                let _: syn::Token![=] = input.parse()?;
                Ok(Self::NumericDerivation(input.parse()?))
            }
            "derived_slot" => {
                let _: syn::Token![=] = input.parse()?;
                Ok(Self::DerivedSlot(input.parse()?))
            }
            "supertype" => Ok(Self::Supertype),
            "use_place_holder" => Ok(Self::PlaceHolder),
            "generate_deserialize" => Ok(Self::GenerateDeserialize),
            "eq" => Ok(Self::Eq),
            _ => Err(syn::parse::Error::new(
                ident.span(),
                "expected holder table, field, name, entity, supertype, eq, generate_deserialize, or use_place_holder",
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_attr_table() {
        let attr: Attr = syn::parse_str("table = Tables").unwrap();
        assert_eq!(attr, Attr::Table(syn::parse_str("Tables").unwrap()));

        let attr: Attr =
            syn::parse_str("table = ::some::path::to::Tables").unwrap();
        assert_eq!(
            attr,
            Attr::Table(syn::parse_str("::some::path::to::Tables").unwrap())
        );

        // table must take path
        assert!(syn::parse_str::<Attr>("table").is_err());
        // path cannot be empty
        assert!(syn::parse_str::<Attr>("table =").is_err());
    }

    #[test]
    fn parse_attr_field() {
        let attr: Attr = syn::parse_str("field = a").unwrap();
        assert_eq!(attr, Attr::Field(syn::parse_str("a").unwrap()));

        let attr: Attr = syn::parse_str("field = 1").unwrap();
        assert_eq!(attr, Attr::Field(syn::parse_str("1").unwrap()));

        // field cannot accept path
        assert!(syn::parse_str::<Attr>("field = ::some::path").is_err());
        // field must take an identifier or a positional index
        assert!(syn::parse_str::<Attr>("field").is_err());
        // identifier is empty
        assert!(syn::parse_str::<Attr>("field =").is_err());
    }

    #[test]
    fn wire_names_must_be_exact_step_keywords() {
        for name in ["AXIS2_PLACEMENT_3D", "WRAPPED__VALUE", "!CUSTOM_1"] {
            let attr: syn::Attribute =
                syn::parse_quote!(#[holder(name = #name)]);
            assert_eq!(
                HolderAttr::parse(&[attr]).unwrap().name.as_deref(),
                Some(name)
            );
        }
        for name in ["", "lower", "9KEY", "A-B", "A B", "!"] {
            let attr: syn::Attribute =
                syn::parse_quote!(#[holder(name = #name)]);
            assert!(HolderAttr::parse(&[attr]).is_err());
        }
    }

    #[test]
    fn parse_attr_eq() {
        assert_eq!(syn::parse_str::<Attr>("eq").unwrap(), Attr::Eq);
        assert!(syn::parse_str::<Attr>("eq = true").is_err());

        let attr: syn::Attribute = syn::parse_quote!(#[holder(eq)]);
        assert!(HolderAttr::parse(&[attr]).unwrap().derive_eq);
    }

    #[test]
    fn parse_attr_place_holder() {
        let attr: Attr = syn::parse_str("use_place_holder").unwrap();
        assert_eq!(attr, Attr::PlaceHolder);

        assert!(syn::parse_str::<Attr>("use_place_holder = true").is_err());
        // typo
        assert!(syn::parse_str::<Attr>("use_place_helder").is_err());
    }
}
