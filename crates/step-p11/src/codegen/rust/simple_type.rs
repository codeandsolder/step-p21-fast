use proc_macro2::TokenStream;
use quote::{ToTokens, TokenStreamExt, format_ident, quote};

use crate::ir::SimpleType;

impl ToTokens for SimpleType {
    fn to_tokens(&self, tokens: &mut TokenStream) {
        use crate::ir::SimpleType::{
            Binary, Boolean, Integer, Logical, Number, Real, String,
        };
        match self {
            Number | Real { .. } => tokens.append(format_ident!("f64")),
            Integer => tokens.append(format_ident!("i64")),
            Logical => tokens.append_all(quote! { Logical }),
            Boolean => tokens.append(format_ident!("bool")),
            String { .. } => tokens.append(format_ident!("String")),
            Binary { .. } => tokens.append_all(quote! { Binary }),
        }
    }
}
