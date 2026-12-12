//! `#[derive(TimeSeriesValues)]`: the compile-time stand-in for C#'s
//! `TimeSeriesValueAttribute` and `TimeSeriesValuesHelper.GetMembersMapping` (ADR-0010).
//!
//! C# checks the mapping by reflection the first time a type is used and throws
//! `InvalidOperationException`; the derive reports the same problems as compile errors:
//! a mapped member that isn't a double, two members mapped to one index, and indexes that
//! aren't consecutive from 0.

use proc_macro2::TokenStream as TokenStream2;
use quote::quote;
use syn::parse::ParseStream;
use syn::spanned::Spanned;
use syn::{Data, DeriveInput, Fields, Ident, LitInt, LitStr, Token, Type};

/// A field marked `#[time_series_value(index)]`.
struct Mapped {
    ident: Ident,
    index: u8,
    name: String,
    span: proc_macro2::Span,
}

pub(crate) fn expand(input: &DeriveInput) -> syn::Result<TokenStream2> {
    let type_name = input.ident.to_string();
    let Data::Struct(data) = &input.data else {
        return Err(syn::Error::new(
            input.span(),
            "#[derive(TimeSeriesValues)] supports structs with named fields only",
        ));
    };
    let Fields::Named(fields) = &data.fields else {
        return Err(syn::Error::new(
            input.span(),
            "#[derive(TimeSeriesValues)] supports structs with named fields only",
        ));
    };

    let mut mapped: Vec<Mapped> = Vec::new();
    let mut unmapped = false;
    for field in &fields.named {
        let Some(ident) = field.ident.clone() else {
            continue;
        };
        let mut attribute = None;
        for attr in &field.attrs {
            if attr.path().is_ident("time_series_value") {
                if attribute.is_some() {
                    return Err(syn::Error::new(
                        attr.span(),
                        "duplicate #[time_series_value] attribute",
                    ));
                }
                attribute = Some(parse_attribute(attr)?);
            }
        }
        let Some((index, name)) = attribute else {
            unmapped = true;
            continue;
        };
        if !is_f64(&field.ty) {
            // C#: "Cannot create a mapping for '{t}' type, because member '{member}' is not a
            // double."
            return Err(syn::Error::new(
                field.ty.span(),
                format!(
                    "Cannot create a mapping for '{type_name}' type, because member '{}' is not \
                     a double (f64).",
                    unraw(&ident)
                ),
            ));
        }
        if let Some(other) = mapped.iter().find(|m| m.index == index) {
            return Err(syn::Error::new(
                field.span(),
                format!(
                    "Cannot map '{}' to {index}, since '{}' already mapped to it.",
                    unraw(&ident),
                    unraw(&other.ident)
                ),
            ));
        }
        let name = name.unwrap_or_else(|| pascal_case(&unraw(&ident)));
        mapped.push(Mapped {
            ident,
            index,
            name,
            span: field.span(),
        });
    }
    if mapped.is_empty() {
        // C#: "{Type} must contain TimeSeriesValueAttribute."
        return Err(syn::Error::new(
            input.ident.span(),
            format!("{type_name} must contain a #[time_series_value(index)] field."),
        ));
    }
    mapped.sort_by_key(|m| m.index);
    for (position, m) in mapped.iter().enumerate() {
        if usize::from(m.index) != position {
            return Err(syn::Error::new(
                m.span,
                format!(
                    "The mapping of '{type_name}' must contain consecutive values starting from \
                     0."
                ),
            ));
        }
    }

    let ty = &input.ident;
    let (impl_generics, ty_generics, where_clause) = input.generics.split_for_impl();
    let names = mapped.iter().map(|m| &m.name);
    let idents: Vec<&Ident> = mapped.iter().map(|m| &m.ident).collect();
    let positions = mapped.iter().map(|m| usize::from(m.index));
    let rest = if unmapped {
        quote! { ..::core::default::Default::default() }
    } else {
        quote! {}
    };
    let path = quote! { ::ravendb_client::documents::operations::time_series::TimeSeriesValues };
    Ok(quote! {
        #[automatically_derived]
        impl #impl_generics #path for #ty #ty_generics #where_clause {
            fn value_names() -> &'static [&'static str] {
                &[#(#names),*]
            }

            fn to_values(&self) -> ::std::vec::Vec<f64> {
                ::std::vec![#(self.#idents),*]
            }

            fn from_values(values: &[f64]) -> Self {
                Self {
                    #(#idents: values.get(#positions).copied().unwrap_or(f64::NAN),)*
                    #rest
                }
            }
        }
    })
}

/// `#[time_series_value(index)]` or `#[time_series_value(index, name = "…")]`.
fn parse_attribute(attr: &syn::Attribute) -> syn::Result<(u8, Option<String>)> {
    attr.parse_args_with(|input: ParseStream<'_>| {
        let index: LitInt = input.parse()?;
        let index = index.base10_parse::<u8>().map_err(|_| {
            syn::Error::new(
                index.span(),
                "the index of a time-series value is a number from 0 to 255",
            )
        })?;
        let mut name = None;
        if input.peek(Token![,]) {
            input.parse::<Token![,]>()?;
            if !input.is_empty() {
                let key: Ident = input.parse()?;
                if key != "name" {
                    return Err(syn::Error::new(
                        key.span(),
                        "expected `name = \"…\"` after the index",
                    ));
                }
                input.parse::<Token![=]>()?;
                let value: LitStr = input.parse()?;
                name = Some(value.value());
                if input.peek(Token![,]) {
                    input.parse::<Token![,]>()?;
                }
            }
        }
        Ok((index, name))
    })
}

fn is_f64(ty: &Type) -> bool {
    match ty {
        Type::Path(path) => path.qself.is_none() && path.path.is_ident("f64"),
        Type::Group(group) => is_f64(&group.elem),
        Type::Paren(paren) => is_f64(&paren.elem),
        _ => false,
    }
}

fn unraw(ident: &Ident) -> String {
    let name = ident.to_string();
    name.strip_prefix("r#").map(str::to_owned).unwrap_or(name)
}

/// `open_price` → `OpenPrice`: C#'s member names, for the value names.
fn pascal_case(field: &str) -> String {
    let mut pascal = String::new();
    let mut capitalize = true;
    for ch in field.chars() {
        if ch == '_' {
            capitalize = true;
        } else if capitalize {
            pascal.push(ch.to_ascii_uppercase());
            capitalize = false;
        } else {
            pascal.push(ch);
        }
    }
    pascal
}
