use proc_macro::TokenStream;
use proc_macro2::Span;
use quote::{format_ident, quote};
use syn::{Data, DeriveInput, Expr, Fields, Lit, Type, parse_macro_input};

#[proc_macro_derive(Component, attributes(component))]
pub fn derive_component(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    match expand_component(&input) {
        Ok(tokens) => tokens.into(),
        Err(error) => error.to_compile_error().into(),
    }
}

#[proc_macro_derive(ModMessage, attributes(message))]
pub fn derive_mod_message(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    match expand_message(&input) {
        Ok(tokens) => tokens.into(),
        Err(error) => error.to_compile_error().into(),
    }
}

fn expand_component(input: &DeriveInput) -> syn::Result<proc_macro2::TokenStream> {
    if !has_repr_c(&input.attrs) {
        return Err(syn::Error::new_spanned(
            &input.ident,
            "#[derive(Component)] exige #[repr(C)] no struct",
        ));
    }

    let struct_ident = &input.ident;
    let component_name = parse_name_attr(&input.attrs, "component")?
        .unwrap_or_else(|| struct_ident.to_string());

    let fields = match &input.data {
        Data::Struct(data_struct) => match &data_struct.fields {
            Fields::Named(named) => named.named.iter().collect::<Vec<_>>(),
            Fields::Unit => Vec::new(),
            Fields::Unnamed(_) => {
                return Err(syn::Error::new_spanned(
                    &input.ident,
                    "#[derive(Component)] suporta apenas structs com campos nomeados ou unit structs",
                ));
            }
        },
        _ => {
            return Err(syn::Error::new_spanned(
                &input.ident,
                "#[derive(Component)] suporta apenas structs",
            ));
        }
    };

    let mut pod_checks = Vec::with_capacity(fields.len());
    let mut field_entries = Vec::with_capacity(fields.len());
    let reflected_fields: Vec<_> = fields
        .iter()
        .copied()
        .filter(|field| {
            !field
                .ident
                .as_ref()
                .expect("campo nomeado")
                .to_string()
                .starts_with("_pad")
        })
        .collect();

    for field in &fields {
        let field_ty = &field.ty;
        pod_checks.push(quote! {
            const _: fn() = || {
                fn assert_pod<T: vox_mod_sdk::PodField>() {}
                assert_pod::<#field_ty>();
            };
        });
    }

    for field in &reflected_fields {
        let field_ident = field.ident.as_ref().expect("campo nomeado");
        let field_name = field_ident.to_string();
        let field_ty = &field.ty;
        let reflect_kind = infer_reflect_kind(field_ty);

        field_entries.push(quote! {
            vox_mod_sdk::ReflectFieldEntry {
                name: #field_name,
                kind: #reflect_kind,
                offset: core::mem::offset_of!(#struct_ident, #field_ident) as u16,
                size: core::mem::size_of::<#field_ty>() as u16,
            }
        });
    }

    let is_zst = fields.is_empty();
    let section_static_ident = format_ident!(
        "__VOX_REFLECT_{}",
        struct_ident.to_string().to_uppercase(),
        span = Span::call_site()
    );
    let record_len_ident = format_ident!(
        "__VOX_REFLECT_LEN_{}",
        struct_ident.to_string().to_uppercase(),
        span = Span::call_site()
    );
    let comp_name_len = component_name.len();
    let field_count_u16 = reflected_fields.len() as u16;
    let field_names_bytes: Vec<_> = reflected_fields
        .iter()
        .map(|field| {
            let s = field.ident.as_ref().expect("campo nomeado").to_string();
            let len = s.len();
            quote! { (#s.as_bytes(), #len) }
        })
        .collect();
    let mut const_field_writes = Vec::with_capacity(reflected_fields.len());
    let mut total_fields_bytes_expr = quote! { 0usize };
    for (index, field) in reflected_fields.iter().enumerate() {
        let field_ident = field.ident.as_ref().expect("campo nomeado");
        let field_name = field_ident.to_string();
        let field_name_len = field_name.len();
        let field_ty = &field.ty;
        let reflect_kind = infer_reflect_kind(field_ty);
        total_fields_bytes_expr = quote! { #total_fields_bytes_expr + 2 + #field_name_len + 6 };
        let _ = index;
        const_field_writes.push(quote! {
            {
                let fname = #field_name.as_bytes();
                let flen = fname.len() as u16;
                let flen_b = flen.to_le_bytes();
                buf[cursor] = flen_b[0];
                buf[cursor + 1] = flen_b[1];
                cursor += 2;
                let mut i = 0usize;
                while i < fname.len() {
                    buf[cursor + i] = fname[i];
                    i += 1;
                }
                cursor += fname.len();
                buf[cursor] = #reflect_kind;
                buf[cursor + 1] = 0;
                let off_b = (core::mem::offset_of!(#struct_ident, #field_ident) as u16).to_le_bytes();
                buf[cursor + 2] = off_b[0];
                buf[cursor + 3] = off_b[1];
                let sz_b = (core::mem::size_of::<#field_ty>() as u16).to_le_bytes();
                buf[cursor + 4] = sz_b[0];
                buf[cursor + 5] = sz_b[1];
                cursor += 6;
            }
        });
    }
    let _ = field_names_bytes;

    let reflect_record_expr = quote! {
        vox_mod_sdk::ReflectComponentEntry {
            name: #component_name,
            size: core::mem::size_of::<#struct_ident>() as u32,
            align: core::mem::align_of::<#struct_ident>() as u32,
            fields: &[#(#field_entries),*],
        }
    };

    Ok(quote! {
        #(#pod_checks)*

        impl vox_mod_sdk::Component for #struct_ident {
            const NAME: &'static str = #component_name;
            const IS_ZST: bool = #is_zst;

            fn reflect_entry() -> vox_mod_sdk::ReflectComponentEntry {
                #reflect_record_expr
            }
        }

        const #record_len_ident: usize = 12 + 2 + #comp_name_len + 10 + (#total_fields_bytes_expr);

        #[cfg_attr(target_arch = "wasm32", unsafe(link_section = "vox_reflect"))]
        #[used]
        #[doc(hidden)]
        static #section_static_ident: [u8; #record_len_ident] = {
            let mut buf = [0u8; #record_len_ident];
            let magic = vox_mod_sdk::VOX_REFLECT_MAGIC;
            buf[0] = magic[0];
            buf[1] = magic[1];
            buf[2] = magic[2];
            buf[3] = magic[3];
            let ver_b = vox_mod_sdk::VOX_REFLECT_VERSION.to_le_bytes();
            buf[4] = ver_b[0];
            buf[5] = ver_b[1];
            buf[6] = ver_b[2];
            buf[7] = ver_b[3];
            buf[8] = 1;
            let mut cursor = 12usize;
            let cname = #component_name.as_bytes();
            let clen_b = (cname.len() as u16).to_le_bytes();
            buf[cursor] = clen_b[0];
            buf[cursor + 1] = clen_b[1];
            cursor += 2;
            let mut ci = 0usize;
            while ci < cname.len() {
                buf[cursor + ci] = cname[ci];
                ci += 1;
            }
            cursor += cname.len();
            let sz_b = (core::mem::size_of::<#struct_ident>() as u32).to_le_bytes();
            buf[cursor] = sz_b[0];
            buf[cursor + 1] = sz_b[1];
            buf[cursor + 2] = sz_b[2];
            buf[cursor + 3] = sz_b[3];
            cursor += 4;
            let al_b = (core::mem::align_of::<#struct_ident>() as u32).to_le_bytes();
            buf[cursor] = al_b[0];
            buf[cursor + 1] = al_b[1];
            buf[cursor + 2] = al_b[2];
            buf[cursor + 3] = al_b[3];
            cursor += 4;
            let fc_b = #field_count_u16.to_le_bytes();
            buf[cursor] = fc_b[0];
            buf[cursor + 1] = fc_b[1];
            cursor += 2;
            #(#const_field_writes)*
            buf
        };
    })
}

fn expand_message(input: &DeriveInput) -> syn::Result<proc_macro2::TokenStream> {
    if !has_repr_c(&input.attrs) {
        return Err(syn::Error::new_spanned(
            &input.ident,
            "#[derive(ModMessage)] exige #[repr(C)] no struct",
        ));
    }

    let struct_ident = &input.ident;
    let message_name = parse_name_attr(&input.attrs, "message")?
        .unwrap_or_else(|| struct_ident.to_string());

    let fields = match &input.data {
        Data::Struct(data_struct) => match &data_struct.fields {
            Fields::Named(named) => named.named.iter().collect::<Vec<_>>(),
            Fields::Unit => Vec::new(),
            Fields::Unnamed(_) => {
                return Err(syn::Error::new_spanned(
                    &input.ident,
                    "#[derive(ModMessage)] suporta apenas structs com campos nomeados ou unit structs",
                ));
            }
        },
        _ => {
            return Err(syn::Error::new_spanned(
                &input.ident,
                "#[derive(ModMessage)] suporta apenas structs",
            ));
        }
    };

    let mut pod_checks = Vec::with_capacity(fields.len());
    for field in &fields {
        let field_ty = &field.ty;
        pod_checks.push(quote! {
            const _: fn() = || {
                fn assert_pod<T: vox_mod_sdk::PodField>() {}
                assert_pod::<#field_ty>();
            };
        });
    }

    Ok(quote! {
        #(#pod_checks)*

        impl vox_mod_sdk::ModMessage for #struct_ident {
            const NAME: &'static str = #message_name;
        }
    })
}

fn has_repr_c(attrs: &[syn::Attribute]) -> bool {
    attrs.iter().any(|attr| {
        if !attr.path().is_ident("repr") {
            return false;
        }
        let mut found = false;
        let _ = attr.parse_nested_meta(|meta| {
            if meta.path.is_ident("C") {
                found = true;
            }
            Ok(())
        });
        found
    })
}

fn parse_name_attr(attrs: &[syn::Attribute], attr_name: &str) -> syn::Result<Option<String>> {
    for attr in attrs {
        if !attr.path().is_ident(attr_name) {
            continue;
        }
        let mut parsed_name: Option<String> = None;
        attr.parse_nested_meta(|meta| {
            if meta.path.is_ident("name") {
                let value = meta.value()?;
                let expr: Expr = value.parse()?;
                if let Expr::Lit(expr_lit) = expr
                    && let Lit::Str(lit_str) = expr_lit.lit
                {
                    parsed_name = Some(lit_str.value());
                    return Ok(());
                }
                return Err(meta.error("esperado literal string em name = \"...\""));
            }
            Err(meta.error("atributo desconhecido"))
        })?;
        if parsed_name.is_some() {
            return Ok(parsed_name);
        }
    }
    Ok(None)
}

fn infer_reflect_kind(ty: &Type) -> u8 {
    let Type::Path(type_path) = ty else {
        if let Type::Array(arr) = ty {
            if let Expr::Lit(expr_lit) = &arr.len
                && let Lit::Int(lit_int) = &expr_lit.lit
                && let Ok(len) = lit_int.base10_parse::<usize>()
                && let Type::Path(elem_path) = &*arr.elem
                && let Some(ident) = elem_path.path.get_ident()
            {
                let name = ident.to_string();
                if name == "f32" {
                    return match len {
                        2 => vox_mod_abi::REFLECT_KIND_VEC2_F32,
                        3 => vox_mod_abi::REFLECT_KIND_VEC3_F32,
                        4 => vox_mod_abi::REFLECT_KIND_VEC4_F32,
                        _ => 0,
                    };
                }
                if name == "i32" && len == 3 {
                    return vox_mod_abi::REFLECT_KIND_VEC3_I32;
                }
            }
        }
        return 0;
    };
    let Some(last_segment) = type_path.path.segments.last() else {
        return 0;
    };
    match last_segment.ident.to_string().as_str() {
        "u8" => vox_mod_abi::REFLECT_KIND_U8,
        "i8" => vox_mod_abi::REFLECT_KIND_I8,
        "u16" => vox_mod_abi::REFLECT_KIND_U16,
        "i16" => vox_mod_abi::REFLECT_KIND_I16,
        "u32" => vox_mod_abi::REFLECT_KIND_U32,
        "i32" => vox_mod_abi::REFLECT_KIND_I32,
        "u64" => vox_mod_abi::REFLECT_KIND_U64,
        "i64" => vox_mod_abi::REFLECT_KIND_I64,
        "f32" => vox_mod_abi::REFLECT_KIND_F32,
        "f64" => vox_mod_abi::REFLECT_KIND_F64,
        "bool" | "VoxBool" => vox_mod_abi::REFLECT_KIND_BOOL,
        _ => 0,
    }
}
