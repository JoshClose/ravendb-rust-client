//! Derive macros for `ravendb-client`. Not used directly; `ravendb-client` re-exports them
//! (`ravendb_client::Document`).
//!
//! `#[derive(Document)]` implements `ravendb_client::documents::session::Document`, the
//! identity trait the session uses (ADR-0001, ADR-0004). It stands in for what the C# client
//! finds by reflection: the identity property (`DocumentConventions.FindIdentityProperty`,
//! `GenerateEntityIdOnTheClient`), the collection and the type name written to the metadata.
//! See the trait's documentation for the attributes.
//!
//! `#[derive(TimeSeriesValues)]` maps a struct's fields to the values of a time-series entry
//! (C#'s `TimeSeriesValueAttribute`, ADR-0010).

use proc_macro::TokenStream;
use proc_macro2::{Span, TokenStream as TokenStream2};
use quote::quote;
use syn::spanned::Spanned;
use syn::{Data, DeriveInput, Fields, Ident, LitBool, LitStr, parse_macro_input};

mod time_series_values;

/// Implements `ravendb_client::documents::session::Document` for a type.
///
/// Container attributes: `#[ravendb(collection = "…")]`, `#[ravendb(type_name = "…")]`,
/// `#[ravendb(preserve_unknown_fields = false)]`, `#[ravendb(no_identity)]`. Field attribute:
/// `#[ravendb(id)]` marks the identity field (by default the field named `id`). Serde's
/// `rename` and `rename_all` attributes decide the identity field's serialized name.
#[proc_macro_derive(Document, attributes(ravendb))]
pub fn derive_document(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    match expand(&input) {
        Ok(tokens) => tokens.into(),
        Err(error) => error.to_compile_error().into(),
    }
}

/// Implements `ravendb_client::documents::operations::time_series::TimeSeriesValues` for a
/// struct with named fields (C#'s `TimeSeriesValueAttribute`, ADR-0010).
///
/// Field attribute: `#[time_series_value(index)]` maps an `f64` field to the value at `index`
/// (indexes are consecutive from 0); `#[time_series_value(index, name = "…")]` also names the
/// value (by default the field name in PascalCase). Unmarked fields are filled from
/// `Default` when an entry is read.
#[proc_macro_derive(TimeSeriesValues, attributes(time_series_value))]
pub fn derive_time_series_values(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    match time_series_values::expand(&input) {
        Ok(tokens) => tokens.into(),
        Err(error) => error.to_compile_error().into(),
    }
}

/// What `#[ravendb(...)]` on the type says.
#[derive(Default)]
struct ContainerOptions {
    collection: Option<LitStr>,
    type_name: Option<LitStr>,
    preserve_unknown_fields: Option<LitBool>,
    no_identity: bool,
}

/// What `#[serde(...)]` on the type says, as far as the identity field's name goes.
#[derive(Default)]
struct SerdeContainer {
    rename_all: Option<String>,
}

/// The identity field.
struct Identity {
    member: TokenStream2,
    serialized_name: Option<String>,
}

fn expand(input: &DeriveInput) -> syn::Result<TokenStream2> {
    let options = container_options(input)?;
    let serde = serde_container(input)?;
    let identity = if options.no_identity {
        reject_id_attributes(input)?;
        None
    } else {
        find_identity(input, &serde)?
    };

    let name = &input.ident;
    let krate = quote!(::ravendb_client);
    // A generic type is a document when its parameters make it one (serde's derives add
    // their own bounds on the parameters).
    let mut generics = input.generics.clone();
    if !generics.params.is_empty() {
        generics
            .make_where_clause()
            .predicates
            .push(syn::parse_quote! {
                Self: #krate::__private::serde::Serialize
                    + #krate::__private::serde::de::DeserializeOwned
                    + ::core::marker::Send
                    + ::core::marker::Sync
                    + 'static
            });
    }
    let (impl_generics, type_generics, where_clause) = generics.split_for_impl();
    let session = quote!(#krate::documents::session);

    let type_name = match &options.type_name {
        Some(type_name) => quote!(#type_name),
        None => {
            let ident = name.to_string();
            quote!(::core::concat!(::core::module_path!(), "::", #ident))
        }
    };
    let mut descriptor = quote!(#session::DocumentDescriptor::new().type_name(#type_name));
    if let Some(collection) = &options.collection {
        descriptor = quote!(#descriptor.collection(#collection));
    }
    if let Some(preserve) = &options.preserve_unknown_fields {
        descriptor = quote!(#descriptor.preserve_unknown_fields(#preserve));
    }
    let methods = match &identity {
        Some(identity) => {
            let member = &identity.member;
            if let Some(serialized) = &identity.serialized_name {
                descriptor = quote!(#descriptor.identity_property(#serialized));
            }
            quote! {
                fn identity(&self) -> ::core::option::Option<&str> {
                    #krate::__private::IdentityField::identity(&self.#member)
                }

                fn set_identity(&mut self, id: &str) {
                    #krate::__private::IdentityField::set_identity(&mut self.#member, id);
                }
            }
        }
        None => quote!(),
    };

    Ok(quote! {
        #[automatically_derived]
        impl #impl_generics #session::Document for #name #type_generics #where_clause {
            const DESCRIPTOR: #session::DocumentDescriptor = #descriptor;

            #methods
        }
    })
}

fn container_options(input: &DeriveInput) -> syn::Result<ContainerOptions> {
    let mut options = ContainerOptions::default();
    for attribute in &input.attrs {
        if !attribute.path().is_ident("ravendb") {
            continue;
        }
        attribute.parse_nested_meta(|meta| {
            if meta.path.is_ident("collection") {
                let value: LitStr = meta.value()?.parse()?;
                if value.value().trim().is_empty() {
                    return Err(meta.error("the collection name cannot be empty"));
                }
                options.collection = Some(value);
                Ok(())
            } else if meta.path.is_ident("type_name") {
                options.type_name = Some(meta.value()?.parse()?);
                Ok(())
            } else if meta.path.is_ident("preserve_unknown_fields") {
                options.preserve_unknown_fields = Some(if meta.input.peek(syn::Token![=]) {
                    meta.value()?.parse()?
                } else {
                    LitBool::new(true, meta.path.span())
                });
                Ok(())
            } else if meta.path.is_ident("no_identity") {
                options.no_identity = true;
                Ok(())
            } else if meta.path.is_ident("id") {
                Err(meta.error("`#[ravendb(id)]` goes on the identity field, not on the type"))
            } else {
                Err(meta.error(
                    "unknown attribute; expected `collection`, `type_name`, `preserve_unknown_fields` or `no_identity`",
                ))
            }
        })?;
    }
    Ok(options)
}

fn serde_container(input: &DeriveInput) -> syn::Result<SerdeContainer> {
    let mut serde = SerdeContainer::default();
    for attribute in &input.attrs {
        if !attribute.path().is_ident("serde") {
            continue;
        }
        attribute.parse_nested_meta(|meta| {
            if meta.path.is_ident("rename_all") {
                if meta.input.peek(syn::Token![=]) {
                    let value: LitStr = meta.value()?.parse()?;
                    serde.rename_all = Some(value.value());
                } else {
                    meta.parse_nested_meta(|nested| {
                        let value: LitStr = nested.value()?.parse()?;
                        if nested.path.is_ident("serialize") {
                            serde.rename_all = Some(value.value());
                        }
                        Ok(())
                    })?;
                }
            } else {
                skip_meta_value(&meta)?;
            }
            Ok(())
        })?;
    }
    Ok(serde)
}

/// Consumes whatever follows a serde attribute we don't read (`= value` or `(…)`).
fn skip_meta_value(meta: &syn::meta::ParseNestedMeta<'_>) -> syn::Result<()> {
    if meta.input.peek(syn::Token![=]) {
        let _: syn::Expr = meta.value()?.parse()?;
    } else if meta.input.peek(syn::token::Paren) {
        let content;
        syn::parenthesized!(content in meta.input);
        let _: TokenStream2 = content.parse()?;
    }
    Ok(())
}

/// Serde's attributes on a field, as far as its serialized name goes.
#[derive(Default)]
struct SerdeField {
    rename: Option<String>,
    skip_serializing: bool,
}

fn serde_field(field: &syn::Field) -> syn::Result<SerdeField> {
    let mut serde = SerdeField::default();
    for attribute in &field.attrs {
        if !attribute.path().is_ident("serde") {
            continue;
        }
        attribute.parse_nested_meta(|meta| {
            if meta.path.is_ident("rename") {
                if meta.input.peek(syn::Token![=]) {
                    let value: LitStr = meta.value()?.parse()?;
                    serde.rename = Some(value.value());
                } else {
                    meta.parse_nested_meta(|nested| {
                        let value: LitStr = nested.value()?.parse()?;
                        if nested.path.is_ident("serialize") {
                            serde.rename = Some(value.value());
                        }
                        Ok(())
                    })?;
                }
            } else if meta.path.is_ident("skip") || meta.path.is_ident("skip_serializing") {
                serde.skip_serializing = true;
            } else {
                skip_meta_value(&meta)?;
            }
            Ok(())
        })?;
    }
    Ok(serde)
}

/// Whether the field carries `#[ravendb(id)]`.
fn has_id_attribute(field: &syn::Field) -> syn::Result<bool> {
    let mut found = false;
    for attribute in &field.attrs {
        if !attribute.path().is_ident("ravendb") {
            continue;
        }
        attribute.parse_nested_meta(|meta| {
            if meta.path.is_ident("id") {
                found = true;
                Ok(())
            } else {
                Err(meta.error("unknown field attribute; expected `id`"))
            }
        })?;
    }
    Ok(found)
}

fn reject_id_attributes(input: &DeriveInput) -> syn::Result<()> {
    if let Data::Struct(data) = &input.data {
        for field in &data.fields {
            if has_id_attribute(field)? {
                return Err(syn::Error::new(
                    field.span(),
                    "`#[ravendb(id)]` contradicts `#[ravendb(no_identity)]` on the type",
                ));
            }
        }
    }
    Ok(())
}

fn find_identity(input: &DeriveInput, serde: &SerdeContainer) -> syn::Result<Option<Identity>> {
    let fields = match &input.data {
        Data::Struct(data) => &data.fields,
        Data::Enum(data) => {
            for variant in &data.variants {
                for field in &variant.fields {
                    if has_id_attribute(field)? {
                        return Err(syn::Error::new(
                            field.span(),
                            "`#[ravendb(id)]` is only supported on struct fields",
                        ));
                    }
                }
            }
            return Ok(None);
        }
        Data::Union(data) => {
            return Err(syn::Error::new(
                data.union_token.span,
                "`#[derive(Document)]` doesn't support unions",
            ));
        }
    };

    let mut marked = None;
    for (index, field) in fields.iter().enumerate() {
        if has_id_attribute(field)? {
            if marked.is_some() {
                return Err(syn::Error::new(
                    field.span(),
                    "only one field can be marked `#[ravendb(id)]`",
                ));
            }
            marked = Some((index, field));
        }
    }
    let chosen = match marked {
        Some(found) => Some(found),
        None => match fields {
            Fields::Named(named) => named.named.iter().enumerate().find(|(_, field)| {
                field
                    .ident
                    .as_ref()
                    .is_some_and(|ident| unraw(ident) == "id")
            }),
            _ => None,
        },
    };
    let Some((index, field)) = chosen else {
        return Ok(None);
    };

    let field_serde = serde_field(field)?;
    let (member, rust_name) = match &field.ident {
        Some(ident) => (quote!(#ident), Some(unraw(ident))),
        None => {
            let index = syn::Index::from(index);
            (quote!(#index), None)
        }
    };
    let serialized_name = if field_serde.skip_serializing {
        None
    } else if let Some(rename) = field_serde.rename {
        Some(rename)
    } else {
        match rust_name {
            Some(name) => Some(apply_rename_all(&name, serde.rename_all.as_deref())?),
            // A tuple struct serializes as an array: there is no property to strip.
            None => None,
        }
    };
    Ok(Some(Identity {
        member,
        serialized_name,
    }))
}

/// The identifier without a raw-identifier prefix (`r#type` → `type`), as serde names it.
fn unraw(ident: &Ident) -> String {
    let name = ident.to_string();
    name.strip_prefix("r#").map(str::to_owned).unwrap_or(name)
}

/// Serde's `RenameRule::apply_to_field`.
fn apply_rename_all(field: &str, rule: Option<&str>) -> syn::Result<String> {
    let pascal = || {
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
    };
    Ok(match rule {
        None | Some("lowercase") | Some("snake_case") => field.to_owned(),
        Some("UPPERCASE") | Some("SCREAMING_SNAKE_CASE") => field.to_ascii_uppercase(),
        Some("PascalCase") => pascal(),
        Some("camelCase") => {
            let pascal = pascal();
            let mut chars = pascal.chars();
            match chars.next() {
                Some(first) => first.to_ascii_lowercase().to_string() + chars.as_str(),
                None => String::new(),
            }
        }
        Some("kebab-case") => field.replace('_', "-"),
        Some("SCREAMING-KEBAB-CASE") => field.to_ascii_uppercase().replace('_', "-"),
        Some(other) => {
            return Err(syn::Error::new(
                Span::call_site(),
                format!("unknown serde rename_all rule `{other}`"),
            ));
        }
    })
}
