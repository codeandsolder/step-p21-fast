use crate::ir::{ConstraintExpr, Entity, EntityAttribute, TypeRef};

use check_keyword::CheckKeyword;
use inflector::Inflector;
use proc_macro2::TokenStream;
use quote::{ToTokens, TokenStreamExt, format_ident, quote};
use syn::parse_quote;

// Each component of Rust struct corresponding to ENTITY in EXPRESS
struct Field {
    name: syn::Ident,
    ty: syn::Type,
    attributes: Vec<syn::Attribute>,
}

/// Check if the field should use place holder
///
/// A field will not use place holder iff its type is one of:
///
/// - a simple type
/// - an enumeration
/// - a set or list whose base type use place holder
pub(super) fn use_place_holder(ty: &TypeRef) -> bool {
    match ty {
        TypeRef::SimpleType(..) => false,
        TypeRef::Named { is_enumerate, .. } => !*is_enumerate,
        TypeRef::Aggregate { base, .. } => use_place_holder(base),
        TypeRef::Entity { .. } => true,
    }
}

impl Field {
    fn from_attribute(
        attr: &EntityAttribute,
        step_p21_path: &syn::Path,
        boxed: bool,
    ) -> Self {
        let EntityAttribute {
            name,
            ty,
            optional,
            may_be_derived,
        } = attr;

        let name = format_ident!("{}", name.as_str().into_safe());
        let attributes = if use_place_holder(ty) {
            vec![parse_quote! { #[holder(use_place_holder)] }]
        } else {
            Vec::new()
        };
        let ty: syn::Type = if boxed {
            parse_quote!(Box<#ty>)
        } else {
            parse_quote!(#ty)
        };
        let ty = if *optional {
            parse_quote! { Option<#ty> }
        } else {
            parse_quote! { #ty }
        };

        let ty = if *may_be_derived {
            parse_quote! { #step_p21_path::primitive::AttributeValue<#ty> }
        } else {
            ty
        };
        Self {
            name,
            ty,
            attributes,
        }
    }
}

impl ToTokens for Field {
    fn to_tokens(&self, tokens: &mut TokenStream) {
        let Self {
            name,
            ty,
            attributes,
        } = self;

        tokens.append_all(quote! {
            #( #attributes )*
            pub #name : #ty
        });
    }
}

// Additional functions to use in codegen/rust for ir::Entity.
impl Entity {
    fn name_ident(&self) -> syn::Ident {
        format_ident!("{}", self.name.to_pascal_case())
    }

    fn any_ident(&self) -> syn::Ident {
        // `Any` indentifier must be appears if the entity is supertype
        format_ident!("{}Any", self.name.to_pascal_case())
    }

    /// Field identifier
    fn field_ident(&self) -> syn::Ident {
        format_ident!("{}", self.name.as_str().into_safe())
    }

    /// Generate declaration of `XxxAny` enum
    fn generate_any_enum(&self, tokens: &mut TokenStream, supports_eq: bool) {
        let eq = supports_eq.then(|| quote! { #[derive(Eq)] #[holder(eq)] });
        let any = self.any_ident();

        let mut variants =
            vec![format_ident!("{}", self.name.to_pascal_case())];
        let mut constraints =
            vec![format_ident!("{}", self.name.to_pascal_case())];
        let mut wire_names = vec![self.name.to_ascii_uppercase()];

        for ty in &self.subtypes {
            match ty {
                TypeRef::Entity {
                    name, is_supertype, ..
                } => {
                    variants.push(format_ident!("{}", name.to_pascal_case()));
                    wire_names.push(name.to_ascii_uppercase());
                    if *is_supertype {
                        constraints.push(format_ident!(
                            "{}Any",
                            name.to_pascal_case()
                        ));
                    } else {
                        constraints
                            .push(format_ident!("{}", name.to_pascal_case()));
                    }
                }
                _ => unreachable!(),
            }
        }

        tokens.append_all(quote! {
            #[derive(Debug, Clone, PartialEq, Holder)]
            #eq
            #[holder(table = Tables)]
            #[holder(generate_deserialize)]
            pub enum #any {
                #(
                #[holder(use_place_holder)]
                #[holder(name = #wire_names)]
                #variants(Box<#constraints>)
                ),*
            }
        }); // tokens.append_all
    }

    /// Generate `impl Into<SelfAny> for SubType` for self and all constraints
    fn generate_into_any(&self, tokens: &mut TokenStream) {
        let any = self.any_ident();
        let name = self.name_ident();

        // `Self` to `SelfAny`
        tokens.append_all(quote! {
            impl Into<#any> for #name {
                fn into(self) -> #any {
                    #any::#name(Box::new(self))
                }
            }
        });

        for ty in &self.subtypes {
            if let TypeRef::Entity { name, .. } = ty {
                let name = format_ident!("{}", name.to_pascal_case());
                tokens.append_all(quote! {
                    impl Into<#any> for #name {
                        fn into(self) -> #any {
                            #any::#name(Box::new(self.into()))
                        }
                    }
                });
            }
        }
    }

    /// Generate `impl AsRef<Self> for SelfAny` and `impl AsRef<Super> for
    /// SelfAny`
    fn generate_asref_from_any(&self, tokens: &mut TokenStream) {
        let any = self.any_ident();
        let name = self.name_ident();

        let constraints = self
            .subtypes
            .iter()
            .map(|ty| match ty {
                TypeRef::Entity { name, .. } => {
                    format_ident!("{}", name.to_pascal_case())
                }
                _ => unreachable!(),
            })
            .collect::<Vec<_>>();

        tokens.append_all(quote! {
            impl AsRef<#name> for #any {
                fn as_ref(&self) -> &#name {
                    match self {
                        #any::#name (x) => x.as_ref(),
                        #(#any::#constraints (x) => (**x).as_ref(),)*
                    }
                }
            }
        });

        for ty in &self.supertypes {
            let supertype = match ty {
                TypeRef::Entity { name, .. } => {
                    format_ident!("{}", name.to_pascal_case())
                }
                _ => unreachable!(),
            };

            tokens.append_all(quote! {
                impl AsRef<#supertype> for #any {
                    fn as_ref(&self) -> &#supertype {
                        match self {
                            #any::#name (x) => AsRef::<#name>::as_ref(x).as_ref(),
                            #(#any::#constraints (x) => AsRef::<#name>::as_ref(x.as_ref()).as_ref(),)*
                        }
                    }
                }
            });
        }
    }

    fn supertype_fields(&self) -> Vec<Field> {
        self.supertypes
            .iter()
            .map(|ty| {
                let mut attributes = Vec::new();
                attributes.push(parse_quote! { #[as_ref] });
                attributes.push(parse_quote! { #[as_mut] });

                if self.supertypes.len() == 1 {
                    attributes.push(parse_quote! { #[deref] });
                    attributes.push(parse_quote! { #[deref_mut] });
                }
                attributes.push(parse_quote! { #[holder(supertype)] });
                let (name, ty) = match ty {
                    TypeRef::Named { name, .. }
                    | TypeRef::Entity { name, .. } => {
                        let ty = format_ident!("{}", name.to_pascal_case());
                        (
                            format_ident!("{}", name.as_str().into_safe()),
                            parse_quote! { #ty },
                        )
                    }
                    _ => unreachable!(),
                };

                Field {
                    name,
                    ty,
                    attributes,
                }
            })
            .collect()
    }

    fn derives(&self) -> Vec<syn::Path> {
        let mut derives = vec![
            syn::parse_quote!(Debug),
            syn::parse_quote!(Clone),
            syn::parse_quote!(PartialEq),
            syn::parse_quote!(::derive_new::new),
            syn::parse_quote!(Holder),
        ];
        if !self.supertypes.is_empty() {
            derives.push(syn::parse_quote!(AsRef));
            derives.push(syn::parse_quote!(AsMut));
        }
        if self.supertypes.len() == 1 {
            derives.push(syn::parse_quote!(Deref));
            derives.push(syn::parse_quote!(DerefMut));
        }
        derives
    }
}

fn constraint_tokens(
    rule: &ConstraintExpr,
    step_p21_path: &syn::Path,
) -> TokenStream {
    let path = quote!(#step_p21_path::tables::SubtypeConstraint);
    match rule {
        ConstraintExpr::Reference(entity) => {
            let name = entity.name.to_ascii_uppercase();
            quote!(#path::Reference(#name))
        }
        ConstraintExpr::And(children)
        | ConstraintExpr::AndOr(children)
        | ConstraintExpr::OneOf(children) => {
            let variant = match rule {
                ConstraintExpr::And(_) => format_ident!("And"),
                ConstraintExpr::AndOr(_) => format_ident!("AndOr"),
                _ => format_ident!("OneOf"),
            };
            let children = children
                .iter()
                .map(|child| constraint_tokens(child, step_p21_path));
            quote!(#path::#variant(&[#(#children),*]))
        }
    }
}

impl Entity {
    pub(super) fn emit(
        &self,
        tokens: &mut TokenStream,
        supports_eq: bool,
        any_eq: bool,
        step_p21_path: &syn::Path,
        observations: Option<&TokenStream>,
        indirection: &super::indirection::Indirection<'_>,
    ) {
        let eq = supports_eq.then(|| quote! { #[derive(Eq)] #[holder(eq)] });
        let name = self.name_ident();
        let field_name = self.field_ident();
        let wire_name = self.name.to_ascii_uppercase();
        let entity_kind = if self.is_abstract {
            quote!(#[holder(abstract_entity)])
        } else {
            quote!(#[holder(entity)])
        };
        let constraint = self.subtype_constraint.as_ref().map(|rule| {
            let rule = constraint_tokens(rule, step_p21_path);
            quote!(#[holder(subtype_constraint = #rule)])
        });
        let total_over = self.total_over.iter().map(|group| {
            let names = group.iter().map(|path| path.name.to_ascii_uppercase());
            quote!(#[holder(total_over = &[#(#names),*])])
        });

        let derived_slots = self.derived_slots.iter().map(|slot| {
            let entity = slot.entity.to_ascii_uppercase();
            let index = slot.index;
            quote!(#[holder(derived_slot = #step_p21_path::tables::AttributeSlot { entity: #entity, index: #index })])
        });

        let derivations = self.derivations.iter().map(|derivation| {
            let definition =
                super::domain::derivation_tokens(derivation, step_p21_path);
            quote!(#[holder(numeric_derivation = #definition)])
        });

        let restrictions = self.redeclarations.iter().map(|restriction| {
            let entity = restriction.slot.entity.to_ascii_uppercase();
            let index = restriction.slot.index;
            let original = super::domain::domain_tokens(&restriction.original, step_p21_path);
            let narrowed = super::domain::domain_tokens(&restriction.narrowed, step_p21_path);
            let optional = restriction.optional;
            quote!(#[holder(attribute_restriction = #step_p21_path::tables::AttributeRestriction {
                slot: #step_p21_path::tables::AttributeSlot { entity: #entity, index: #index },
                original: #original, narrowed: #narrowed, optional: #optional,
            })])
        });

        // Each component of struct is called "field" in Rust,
        // and "attribute" refers other items
        //
        // https://doc.rust-lang.org/std/keyword.struct.html
        let fields = self
            .attributes
            .iter()
            .map(|attr| {
                let mut field = Field::from_attribute(
                    attr,
                    step_p21_path,
                    indirection.box_reference(&self.name, &attr.ty),
                );
                let domain =
                    super::domain::domain_tokens(&attr.ty, step_p21_path);
                let domain = if attr.optional {
                    quote!(#step_p21_path::tables::Domain::Optional(&#domain))
                } else {
                    domain
                };
                field
                    .attributes
                    .push(parse_quote!(#[holder(domain = #domain)]));
                field
            })
            .collect::<Vec<Field>>();
        let supertype_fields = self.supertype_fields();

        let derive = self.derives();

        tokens.append_all(quote! {
            #( #[derive(#derive)] )*
            #eq
            #[holder(table = Tables)]
            #[holder(field = #field_name)]
            #entity_kind
            #constraint
            #(#total_over)*
            #(#derived_slots)*
            #(#derivations)*
            #(#restrictions)*
            #observations
            #[holder(name = #wire_name)]
            #[holder(generate_deserialize)]
            pub struct #name {
                #(#supertype_fields,)*
                #(#fields,)*
            }
        });

        // Generate `Any` enum if this entity is a supertype of other entities
        if !self.subtypes.is_empty() {
            self.generate_any_enum(tokens, any_eq);
            // Generate `impl Into<XxxAny> for Yyy` for self and all constraints
            self.generate_into_any(tokens);
            self.generate_asref_from_any(tokens);
        }
    }
}
