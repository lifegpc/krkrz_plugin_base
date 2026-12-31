use convert_case::{Case, Casing, ccase};
use proc_macro::TokenStream;
use proc_macro_crate::{FoundCrate, crate_name};
use proc_macro2::Span;
use quote::quote;
use syn::{
    Attribute, Error, Expr, FnArg, Ident, ImplItem, ImplItemFn, ItemFn, ItemImpl, LitStr,
    ReturnType, UnOp,
    parse::{Parse, ParseStream, Parser, discouraged::Speculative},
    parse_macro_input,
    punctuated::Punctuated,
    spanned::Spanned,
    token::{Comma, Eq},
};

/// Resolve the runtime crate from the manifest of the crate invoking this macro.
///
/// This allows downstream crates to rename their `krkrz_plugin_base` dependency.
fn runtime_crate() -> proc_macro2::TokenStream {
    match crate_name("krkrz_plugin_base")
        .expect("`krkrz_plugin_base` must be a dependency of crates using these macros")
    {
        FoundCrate::Itself => quote!(crate),
        FoundCrate::Name(name) => {
            let ident = Ident::new(&name, proc_macro2::Span::call_site());
            quote!(::#ident)
        }
    }
}

enum Tjs2GetArg {
    Value(Expr),
    Spread(Expr),
}

fn parse_tjs2_get_args(input: TokenStream) -> syn::Result<Vec<Tjs2GetArg>> {
    let values = Punctuated::<Expr, Comma>::parse_terminated.parse(input)?;
    Ok(values
        .into_iter()
        .map(|value| match value {
            Expr::Unary(unary) if matches!(unary.op, UnOp::Deref(_)) => {
                Tjs2GetArg::Spread(*unary.expr)
            }
            value => Tjs2GetArg::Value(value),
        })
        .collect())
}

/// Makes an owned TJS argument list.
///
/// Each ordinary argument initializes a new `tTJSVariant` with `assign`.
/// A `*iter` argument expands the iterator and therefore returns the dynamic
/// [`Tjs2ArgsVec`](https://docs.rs/krkrz_plugin_base/latest/krkrz_plugin_base/struct.Tjs2ArgsVec.html)
/// form. Calls without an expansion return `Tjs2ArgsArray`.
#[proc_macro]
pub fn tjs2_get_args(input: TokenStream) -> TokenStream {
    let values = match parse_tjs2_get_args(input) {
        Ok(values) => values,
        Err(error) => return error.into_compile_error().into(),
    };
    let runtime_crate = runtime_crate();
    let variant = Ident::new("__tjs2_variant", Span::mixed_site());
    let values_ident = Ident::new("__tjs2_values", Span::mixed_site());
    let item = Ident::new("__tjs2_item", Span::mixed_site());
    let has_spread = values
        .iter()
        .any(|value| matches!(value, Tjs2GetArg::Spread(_)));

    if !has_spread {
        let values = values.into_iter().map(|value| match value {
            Tjs2GetArg::Value(value) => quote! {{
                let mut #variant = #runtime_crate::tp_stub::tTJSVariant::new();
                #variant.assign(#value);
                #variant
            }},
            Tjs2GetArg::Spread(_) => unreachable!(),
        });
        return quote! {
            #runtime_crate::Tjs2ArgsArray::new([#(#values),*])
        }
        .into();
    }

    let values = values.into_iter().map(|value| match value {
        Tjs2GetArg::Value(value) => quote! {
            {
                let mut #variant = #runtime_crate::tp_stub::tTJSVariant::new();
                #variant.assign(#value);
                #values_ident.push(#variant);
            }
        },
        Tjs2GetArg::Spread(iter) => quote! {
            for #item in (#iter) {
                let mut #variant = #runtime_crate::tp_stub::tTJSVariant::new();
                #variant.assign(#item);
                #values_ident.push(#variant);
            }
        },
    });
    quote! {{
        let mut #values_ident = ::std::vec::Vec::new();
        #(#values)*
        #runtime_crate::Tjs2ArgsVec::new(#values_ident)
    }}
    .into()
}

/// Makes an owned TJS argument list by serializing every argument.
///
/// This macro is available only when the `serde` feature is enabled. Its
/// result is `Result<Tjs2ArgsArray<_> | Tjs2ArgsVec, SerError>`; use `?` to
/// propagate serialization failures. `*iter` expands an iterator.
#[cfg(feature = "serde")]
#[proc_macro]
pub fn tjs2_serde_get_args(input: TokenStream) -> TokenStream {
    let values = match parse_tjs2_get_args(input) {
        Ok(values) => values,
        Err(error) => return error.into_compile_error().into(),
    };
    let runtime_crate = runtime_crate();
    let values_ident = Ident::new("__tjs2_values", Span::mixed_site());
    let item = Ident::new("__tjs2_item", Span::mixed_site());
    let has_spread = values
        .iter()
        .any(|value| matches!(value, Tjs2GetArg::Spread(_)));

    if !has_spread {
        let values = values.into_iter().map(|value| match value {
            Tjs2GetArg::Value(value) => quote! {
                #runtime_crate::ser::to(&(#value))?
            },
            Tjs2GetArg::Spread(_) => unreachable!(),
        });
        return quote! {
            ::core::result::Result::Ok(#runtime_crate::Tjs2ArgsArray::new([#(#values),*]))
        }
        .into();
    }

    let values = values.into_iter().map(|value| match value {
        Tjs2GetArg::Value(value) => quote! {
            #values_ident.push(#runtime_crate::ser::to(&(#value))?);
        },
        Tjs2GetArg::Spread(iter) => quote! {
            for #item in (#iter) {
                #values_ident.push(#runtime_crate::ser::to(&#item)?);
            }
        },
    });
    quote! {{
        let mut #values_ident = ::std::vec::Vec::new();
        #(#values)*
        ::core::result::Result::Ok(#runtime_crate::Tjs2ArgsVec::new(#values_ident))
    }}
    .into()
}

fn parse_case(case: &str) -> Case<'static> {
    let case = ccase!(snake, case);
    match case.as_str() {
        "snake" => Case::Snake,
        "constant" => Case::Constant,
        "upper_snake" => Case::UpperSnake,
        "ada" => Case::Ada,
        "kebab" => Case::Kebab,
        "cobol" => Case::Cobol,
        "upper_kebab" => Case::UpperKebab,
        "train" => Case::Train,
        "flat" => Case::Flat,
        "upper_flat" => Case::UpperFlat,
        "pascal" => Case::Pascal,
        "upper_camel" => Case::UpperCamel,
        "camel" => Case::Camel,
        "lower" => Case::Lower,
        "upper" => Case::Upper,
        "title" => Case::Title,
        "sentence" => Case::Sentence,
        _ => panic!("Unsupported case: {}", case),
    }
}

struct OriginStaticBlockVars(Vec<Ident>);

impl Parse for OriginStaticBlockVars {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        let mut data = Vec::new();
        loop {
            if input.cursor().eof() {
                break;
            }
            data.push(input.parse()?);
            if input.cursor().eof() {
                break;
            }
            input.parse::<Comma>()?;
        }
        Ok(Self(data))
    }
}

struct OriginStaticBlockOn {
    target: LitStr,
    vars: Vec<Ident>,
}

impl Parse for OriginStaticBlockOn {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        let target: LitStr = input.parse()?;
        if !input.cursor().eof() {
            input.parse::<Comma>()?;
        }
        let vars = input.parse::<OriginStaticBlockVars>()?.0;
        Ok(Self { target, vars })
    }
}

struct RegisterVar {
    ident: Ident,
    name: String,
    ignore_prop: bool,
}

struct RegisterVars(Vec<RegisterVar>);

impl Parse for RegisterVars {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        let mut case = Case::Pascal;
        let mut ignore_prop = false;
        let mut data = Vec::new();
        loop {
            if input.cursor().eof() {
                break;
            }
            let key: Ident = input.parse()?;
            let fork = input.fork();
            if let Ok(_) = fork.parse::<Eq>() {
                let ckey = key.to_string().to_lowercase();
                if ckey == "case" {
                    let value: Ident = fork.parse()?;
                    input.advance_to(&fork);
                    case = parse_case(&value.to_string());
                } else if ckey == "ignoreprop" {
                    let value: syn::LitBool = fork.parse()?;
                    input.advance_to(&fork);
                    ignore_prop = value.value;
                } else {
                    return Err(Error::new(key.span(), "Unknown key."));
                }
            } else {
                let name = key.to_string().to_case(case);
                data.push(RegisterVar {
                    ident: key,
                    name,
                    ignore_prop,
                });
            }
            if input.cursor().eof() {
                break;
            }
            input.parse::<Comma>()?;
        }
        Ok(Self(data))
    }
}

struct RegisterVarsOn {
    target: LitStr,
    vars: Vec<RegisterVar>,
}

impl Parse for RegisterVarsOn {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        let target: LitStr = input.parse()?;
        if !input.cursor().eof() {
            input.parse::<Comma>()?;
        }
        let vars = input.parse::<RegisterVars>()?.0;
        Ok(Self { target, vars })
    }
}

fn origin_ident(target_path: Option<&str>, var: &Ident) -> Ident {
    let var_const = ccase!(constant, var.to_string());
    let name = match target_path {
        Some(path) => {
            let prefix = path
                .split('.')
                .filter(|part| !part.is_empty())
                .map(|part| ccase!(constant, part))
                .collect::<Vec<_>>()
                .join("_");
            if prefix.is_empty() {
                format!("ORIGIN_{var_const}")
            } else {
                format!("ORIGIN_{prefix}_{var_const}")
            }
        }
        None => format!("ORIGIN_{var_const}"),
    };
    Ident::new(&name, var.span())
}

fn gen_origin_static_block(target_path: Option<&str>, vars: &[Ident]) -> TokenStream {
    let runtime_crate = runtime_crate();
    let streams: Vec<_> = vars
        .iter()
        .map(|s| {
            let name = origin_ident(target_path, s);
            quote!(static mut #name: *mut #runtime_crate::tp_stub::iTJSDispatch2 = std::ptr::null_mut();)
        })
        .collect();
    quote! {
        #(#streams)*
    }
    .into()
}

fn gen_resolve_target(
    target_ident: &Ident,
    target_path: Option<&LitStr>,
    ignore_prop_last: bool,
) -> proc_macro2::TokenStream {
    let Some(target_path) = target_path else {
        return quote! {
            let #target_ident = unsafe { TVPGetScriptDispatch() };
        };
    };
    let val_ident = Ident::new("__krkrz_target_val", Span::mixed_site());
    let next_ident = Ident::new("__krkrz_target_next", Span::mixed_site());
    let path_str = target_path.value();
    let parts: Vec<&str> = path_str
        .split('.')
        .filter(|part| !part.is_empty())
        .collect();
    let len = parts.len();
    let steps: Vec<_> = parts
        .into_iter()
        .enumerate()
        .map(|(i, part)| {
            let seg = LitStr::new(part, target_path.span());
            let flag = if ignore_prop_last && i + 1 == len {
                quote!(TJS_IGNOREPROP as u32)
            } else {
                quote!(0)
            };
            quote! {
                if !#target_ident.is_null() {
                    let mut #val_ident = tTJSVariant::new();
                    let #next_ident = if TJS_SUCCEEDED(unsafe {
                        (*#target_ident).prop_get(
                            #flag,
                            tjs_w!(#seg),
                            std::ptr::null_mut(),
                            &mut #val_ident,
                            #target_ident,
                        )
                    }) && #val_ident.is_object()
                    {
                        #val_ident.as_object()
                    } else {
                        std::ptr::null_mut()
                    };
                    #val_ident.clear();
                    unsafe { (*#target_ident).release() };
                    #target_ident = #next_ident;
                }
            }
        })
        .collect();
    quote! {
        let mut #target_ident = unsafe { TVPGetScriptDispatch() };
        #(#steps)*
    }
}

#[proc_macro]
/// Resolve an object from TVP global scope using a dotted path string literal.
///
/// Prefix the path with `&` (e.g. `tjs2_get_object!("&Foo.bar")`) to pass
/// `TJS_IGNOREPROP` on the final `prop_get`, matching TJS2's `&obj.member`
/// property-object lookup semantics.
///
/// Returns a [`tTJSVariant`](krkrz_plugin_base::tp_stub::tTJSVariant) holding
/// the resolved object. Throws a TJS exception if any segment is missing or
/// not an object.
pub fn tjs2_get_object(input: TokenStream) -> TokenStream {
    let raw = parse_macro_input!(input as LitStr);
    let value = raw.value();
    let (ignore_prop_last, path) = match value.strip_prefix('&') {
        Some(rest) => (true, LitStr::new(rest, raw.span())),
        None => (false, raw.clone()),
    };
    let runtime_crate = runtime_crate();
    let target_ident = Ident::new("__krkrz_target", Span::mixed_site());
    let resolve_target = gen_resolve_target(&target_ident, Some(&path), ignore_prop_last);
    let err_msg = LitStr::new(
        &format!("Failed to resolve TJS object: {value}"),
        raw.span(),
    );
    quote! {{
        use #runtime_crate::{tp_stub::*, tjs_w};
        #resolve_target
        if !#target_ident.is_null() {
            let __krkrz_var = tTJSVariant::from(#target_ident);
            unsafe { (*#target_ident).release() };
            __krkrz_var
        } else {
            #runtime_crate::throw_exception_message(#err_msg)
        }
    }}
    .into()
}

fn gen_register_var(target_path: Option<&LitStr>, vars: &[RegisterVar]) -> TokenStream {
    let runtime_crate = runtime_crate();
    let target_ident = Ident::new("__krkrz_target", Span::mixed_site());
    let path_value = target_path.map(|s| s.value());
    let resolve_target = gen_resolve_target(&target_ident, target_path, false);
    let ok_streams: Vec<_> = vars
        .iter()
        .map(|s| {
            let name = LitStr::new(&s.name, s.ident.span());
            let origin = origin_ident(path_value.as_deref(), &s.ident);
            let ident = s.ident.clone();
            let prop_get_flag = if s.ignore_prop {
                quote!(TJS_IGNOREPROP as u32)
            } else {
                quote!(0)
            };
            let prop_set_flag = if s.ignore_prop {
                quote!((TJS_MEMBERENSURE | TJS_IGNOREPROP) as u32)
            } else {
                quote!(TJS_MEMBERENSURE as u32)
            };
            quote! {
                let n = tjs_w!(#name);
                let mut val = tTJSVariant::new();
                if TJS_SUCCEEDED(unsafe {
                    (*#target_ident).prop_get(
                        #prop_get_flag,
                        n,
                        std::ptr::null_mut(),
                        &mut val,
                        #target_ident,
                    )
                }) {
                    unsafe {
                        #origin = val.as_object();
                    }
                    val.clear();
                }
                let val = tTJSVariant::from(#ident);
                unsafe { (*#ident).release() };
                unsafe {
                    (*#target_ident).prop_set(
                        #prop_set_flag,
                        n,
                        std::ptr::null_mut(),
                        &val,
                        #target_ident,
                    )
                };
            }
        })
        .collect();
    let err_streams: Vec<_> = vars
        .iter()
        .map(|s| {
            let ident = s.ident.clone();
            quote!(unsafe { (*#ident).release() };)
        })
        .collect();
    quote! {{
        use #runtime_crate::tp_stub::*;
        #resolve_target
        if !#target_ident.is_null() {
            #(#ok_streams)*
            unsafe { (*#target_ident).release() };
        } else {
            #(#err_streams)*
        }
    }}
    .into()
}

fn gen_unregister_var(target_path: Option<&LitStr>, vars: &[RegisterVar]) -> TokenStream {
    let runtime_crate = runtime_crate();
    let target_ident = Ident::new("__krkrz_target", Span::mixed_site());
    let path_value = target_path.map(|s| s.value());
    let resolve_target = gen_resolve_target(&target_ident, target_path, false);
    let streams: Vec<_> = vars
        .iter()
        .map(|s| {
            let name = LitStr::new(&s.name, s.ident.span());
            let origin = origin_ident(path_value.as_deref(), &s.ident);
            let delete_flag = if s.ignore_prop {
                quote!(TJS_IGNOREPROP as u32)
            } else {
                quote!(0)
            };
            let prop_set_flag = if s.ignore_prop {
                quote!((TJS_MEMBERENSURE | TJS_IGNOREPROP) as u32)
            } else {
                quote!(TJS_MEMBERENSURE as u32)
            };
            quote! {
                let n = tjs_w!(#name);
                unsafe {
                    (*#target_ident).delete_member(
                        #delete_flag,
                        n,
                        std::ptr::null_mut(),
                        #target_ident,
                    )
                };
                unsafe {
                    if !#origin.is_null() {
                        let val: tTJSVariant = tTJSVariant::from(#origin);
                        (*#origin).release();
                        #origin = std::ptr::null_mut();
                        (*#target_ident).prop_set(
                            #prop_set_flag,
                            n,
                            std::ptr::null_mut(),
                            &val,
                            #target_ident,
                        );
                    }
                }
            }
        })
        .collect();
    quote! {{
        use #runtime_crate::tp_stub::*;
        #resolve_target
        if !#target_ident.is_null() {
            #(#streams)*
            unsafe { (*#target_ident).release() };
        }
    }}
    .into()
}

#[proc_macro]
/// Generate a list static mut global variable to store original TJS variant
pub fn generate_origin_static_block(input: TokenStream) -> TokenStream {
    let vars = parse_macro_input!(input as OriginStaticBlockVars).0;
    gen_origin_static_block(None, &vars)
}

#[proc_macro]
/// Generate a list of static mut global variables to store original TJS variants on a nested target object.
///
/// The first argument is a dotted object path string literal (e.g. `"Array"` or `"Temporal.Now"`).
/// Generated static names follow `ORIGIN_<PATH>_<VAR>` in `CONSTANT_CASE`.
pub fn generate_origin_static_block_on(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as OriginStaticBlockOn);
    let path = input.target.value();
    gen_origin_static_block(Some(&path), &input.vars)
}

#[proc_macro]
/// Regsister variables to TVP global scope.
///
/// Accept a list of variables.
/// Use `case = xxx` to specify case of variable name. Default case is [`PascalCase`](Case::Pascal). See [`Case`] for more information.
/// Use `ignoreprop = true` or `ignoreprop = false` to control whether `TJS_IGNOREPROP` is passed to `prop_get`/`prop_set`. Default is `false`.
///
/// ```ignore
/// use krkrz_plugin_base::tp_stub::*;
/// static mut GLOBAL_REF_COUNT_AT_INIT: tjs_int = 0;
/// generate_origin_static_block!(func_a, class_a);
/// #[unsafe(export_name = "V2Link")]
/// unsafe extern "system-unwind" fn v2_link(exporter: *mut iTVPFunctionExporter) -> i32 {
///     unsafe { TVPInitImportStub(exporter) };
///     let func_a = create_func_a();
///     let class_a = create_class_a();
///     register_var!(case = camel, func_a, case = pascal, class_a); // Register func_a as funcA, class_a as ClassA
///     unsafe { GLOBAL_REF_COUNT_AT_INIT = TVPPluginGlobalRefCount };
///     0
/// }
/// #[unsafe(export_name = "V2Unlink")]
/// {
///     if unsafe { TVPPluginGlobalRefCount > GLOBAL_REF_COUNT_AT_INIT } {
///         return TJS_E_FAIL;
///     }
///     unregister_var!(case = camel, func_a, case = pascal, class_a);
///     unsafe { TVPUninitImportStub() };
///     0
/// }
/// ```
pub fn register_var(input: TokenStream) -> TokenStream {
    let vars = parse_macro_input!(input as RegisterVars).0;
    gen_register_var(None, &vars)
}

#[proc_macro]
/// Register variables on a target object resolved from TVP global scope.
///
/// The first argument is a dotted object path string literal (e.g. `"Array"` or `"Temporal.Now"`).
/// Remaining arguments match [`register_var!`], including `case = xxx` and `ignoreprop = true/false`.
/// Original values are stored in statics generated by [`generate_origin_static_block_on!`].
pub fn register_var_on(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as RegisterVarsOn);
    gen_register_var(Some(&input.target), &input.vars)
}

#[proc_macro]
/// Unregsister variables to TVP global scope.
///
/// Accept same arguments for [register_var].
/// See [register_var] for more information.
pub fn unregister_var(input: TokenStream) -> TokenStream {
    let vars = parse_macro_input!(input as RegisterVars).0;
    gen_unregister_var(None, &vars)
}

#[proc_macro]
/// Unregister variables from a target object resolved from TVP global scope.
///
/// Accept same arguments for [`register_var_on!`].
/// See [`register_var_on!`] for more information.
pub fn unregister_var_on(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as RegisterVarsOn);
    gen_unregister_var(Some(&input.target), &input.vars)
}

#[derive(Default)]
struct GlobalTjsAttributes {
    class_name: Option<LitStr>,
    new: Option<LitStr>,
    dispatch: bool,
    no_prop_get_method: bool,
}

impl GlobalTjsAttributes {
    fn parse(attrs: &[Attribute]) -> syn::Result<Self> {
        let mut data = Self::default();
        for attr in attrs {
            if attr.path().is_ident("tjs") {
                attr.parse_nested_meta(|meta| {
                    if meta.path.is_ident("class_name") {
                        let value = meta.value()?;
                        let s: LitStr = value.parse()?;
                        data.class_name = Some(s);
                        Ok(())
                    } else if meta.path.is_ident("new") {
                        let value = meta.value()?;
                        let s: LitStr = value.parse()?;
                        data.new = Some(s);
                        Ok(())
                    } else if meta.path.is_ident("dispatch") {
                        data.dispatch = true;
                        Ok(())
                    } else if meta.path.is_ident("no_prop_get_method") {
                        data.no_prop_get_method = true;
                        Ok(())
                    } else {
                        Err(meta.error("unsupported tjs attribute for impl block"))
                    }
                })?;
            }
        }
        Ok(data)
    }
}

#[derive(Default)]
struct FnTjsAttributes {
    constructor: bool,
    skip: bool,
    static_member: bool,
    static_method: bool,
    case: Option<Case<'static>>,
    rename: Option<LitStr>,
    get_prop: bool,
    method: bool,
    return_this: bool,
    serde: bool,
    class_dispatch: Option<Option<LitStr>>,
    object_dispatch: Option<Option<LitStr>>,
}

impl FnTjsAttributes {
    fn parse(attrs: &[Attribute]) -> syn::Result<Self> {
        let mut data = Self::default();
        for attr in attrs {
            if attr.path().is_ident("tjs") {
                attr.parse_nested_meta(|meta| {
                    if meta.path.is_ident("constructor") {
                        data.constructor = true;
                        Ok(())
                    } else if meta.path.is_ident("skip") {
                        data.skip = true;
                        Ok(())
                    } else if meta.path.is_ident("static_member") {
                        data.static_member = true;
                        Ok(())
                    } else if meta.path.is_ident("static_method") {
                        data.static_method = true;
                        Ok(())
                    } else if meta.path.is_ident("case") {
                        let value = meta.value()?;
                        let i: Ident = value.parse()?;
                        data.case = Some(parse_case(&i.to_string()));
                        Ok(())
                    } else if meta.path.is_ident("rename") {
                        let value = meta.value()?;
                        let i: LitStr = value.parse()?;
                        data.rename = Some(i);
                        Ok(())
                    } else if meta.path.is_ident("get_prop") {
                        data.get_prop = true;
                        Ok(())
                    } else if meta.path.is_ident("return_this") {
                        data.return_this = true;
                        Ok(())
                    } else if meta.path.is_ident("method") {
                        data.method = true;
                        Ok(())
                    } else if meta.path.is_ident("class_dispatch") {
                        let target = if meta.input.peek(Eq) {
                            let s: LitStr = meta.value()?.parse()?;
                            Some(s)
                        } else {
                            None
                        };
                        data.class_dispatch = Some(target);
                        Ok(())
                    } else if meta.path.is_ident("object_dispatch") {
                        let target = if meta.input.peek(Eq) {
                            let s: LitStr = meta.value()?.parse()?;
                            Some(s)
                        } else {
                            None
                        };
                        data.object_dispatch = Some(target);
                        Ok(())
                    } else if meta.path.is_ident("serde") {
                        if !cfg!(feature = "serde") {
                            return Err(meta
                                .error("the `tjs(serde)` attribute requires the `serde` feature"));
                        }
                        data.serde = true;
                        Ok(())
                    } else {
                        Err(meta.error("unsupported tjs attribute for impl block"))
                    }
                })?;
            }
        }
        Ok(data)
    }
}

fn skip_meta_value(meta: &syn::meta::ParseNestedMeta<'_>) -> syn::Result<()> {
    if meta.input.peek(Eq) {
        let _: Expr = meta.value()?.parse()?;
    }
    Ok(())
}

fn arg_uses_serde(attrs: &[Attribute], function_serde: bool) -> syn::Result<bool> {
    if function_serde {
        return Ok(true);
    }
    for attr in attrs {
        if attr.path().is_ident("tjs") {
            let mut serde = false;
            attr.parse_nested_meta(|meta| {
                if meta.path.is_ident("serde") {
                    if !cfg!(feature = "serde") {
                        return Err(
                            meta.error("the `tjs(serde)` attribute requires the `serde` feature")
                        );
                    }
                    serde = true;
                    Ok(())
                } else {
                    skip_meta_value(&meta)
                }
            })?;
            if serde {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

fn arg_is_this(attrs: &[Attribute]) -> syn::Result<bool> {
    for attr in attrs {
        if attr.path().is_ident("tjs") {
            let mut is_this = false;
            attr.parse_nested_meta(|meta| {
                if meta.path.is_ident("this") {
                    is_this = true;
                    Ok(())
                } else {
                    skip_meta_value(&meta)
                }
            })?;
            if is_this {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

fn validate_no_serde_in_attrs(attrs: &[Attribute]) -> syn::Result<()> {
    for attr in attrs {
        if attr.path().is_ident("tjs") {
            attr.parse_nested_meta(|meta| {
                if meta.path.is_ident("serde") {
                    Err(meta.error("the `tjs(serde)` attribute requires the `serde` feature"))
                } else {
                    skip_meta_value(&meta)
                }
            })?;
        }
    }
    Ok(())
}

fn validate_serde_attrs(input: &ItemImpl) -> syn::Result<()> {
    if cfg!(feature = "serde") {
        return Ok(());
    }
    validate_no_serde_in_attrs(&input.attrs)?;
    for item in &input.items {
        if let ImplItem::Fn(function) = item {
            validate_no_serde_in_attrs(&function.attrs)?;
            for arg in &function.sig.inputs {
                if let FnArg::Typed(arg) = arg {
                    validate_no_serde_in_attrs(&arg.attrs)?;
                }
            }
        }
    }
    Ok(())
}

fn validate_serde_attrs_fn(input: &ItemFn) -> syn::Result<()> {
    if cfg!(feature = "serde") {
        return Ok(());
    }
    validate_no_serde_in_attrs(&input.attrs)?;
    for arg in &input.sig.inputs {
        if let FnArg::Typed(arg) = arg {
            validate_no_serde_in_attrs(&arg.attrs)?;
        }
    }
    Ok(())
}

fn gen_param_stream(t: &syn::PatType, i: usize, function_serde: bool) -> proc_macro2::TokenStream {
    use syn::Pat;
    let runtime_crate = runtime_crate();
    let is_option = is_option_type(&t.ty);
    let name = match t.pat.as_ref() {
        Pat::Ident(idt) => idt.ident.clone(),
        _ => panic!("Unsupported name decalre of argument."),
    };
    let serde = arg_uses_serde(&t.attrs, function_serde).unwrap();
    let convert = if serde {
        quote! {
            match #runtime_crate::de::from(p) {
                Ok(t) => t,
                Err(e) => {
                    throw_exception_message!("Failed to deserialize param: {}", e);
                }
            }
        }
    } else {
        quote! {
            match TjsParam::to_param(p) {
                Ok(t) => t,
                Err(e) => {
                    throw_exception_message!("Failed to convert param to specify type: {}", e);
                }
            }
        }
    };
    if is_option {
        quote! {
            let #name = if numparams <= (#i as tjs_int) {
                None
            } else {
                let p = unsafe { *param.add(#i) };
                if p.is_null() {
                    None
                } else {
                    let p = unsafe { &mut *p };
                    if p.is_void() {
                        None
                    } else {
                        Some(#convert)
                    }
                }
            };
        }
    } else {
        quote! {
            let p = unsafe { *param.add(#i) };
            let #name = if p.is_null() {
                throw_null_access();
            } else {
                let p = unsafe { &mut *p };
                #convert
            };
        }
    }
}

fn get_class_name(ty: &syn::Type) -> syn::Result<String> {
    match ty {
        syn::Type::Path(p) => Ok(p
            .path
            .segments
            .last()
            .ok_or_else(|| syn::Error::new(ty.span(), "Failed to get class name from self type."))?
            .ident
            .to_string()),
        _ => Err(syn::Error::new(
            ty.span(),
            "Failed to get class name from self type.",
        )),
    }
}

fn is_self_type(ty: &syn::Type, self_ty: &syn::Type) -> bool {
    if let syn::Type::Path(type_path) = ty {
        if type_path.path.is_ident("Self") {
            return true;
        }
    }
    let normalize = |t: &syn::Type| -> String {
        quote!(#t)
            .to_string()
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect::<String>()
    };
    normalize(ty) == normalize(self_ty)
}

fn returns_self_or_result_self(output: &syn::ReturnType, self_ty: &syn::Type) -> bool {
    let ret_ty = match output {
        syn::ReturnType::Default => return false,
        syn::ReturnType::Type(_, ty) => ty.as_ref(),
    };
    if is_self_type(ret_ty, self_ty) {
        return true;
    }
    if let syn::Type::Path(type_path) = ret_ty {
        if let Some(segment) = type_path.path.segments.last() {
            if segment.ident == "Result" {
                if let syn::PathArguments::AngleBracketed(args) = &segment.arguments {
                    if let Some(syn::GenericArgument::Type(first_arg_ty)) = args.args.first() {
                        if is_self_type(first_arg_ty, self_ty) {
                            return true;
                        }
                    }
                }
            }
        }
    }
    false
}

fn find_constructor<'a>(items: &'a [ImplItem], self_ty: &syn::Type) -> Option<&'a ImplItemFn> {
    let mut constructor_class = None;
    let mut new_class = None;
    let mut first_class = None;
    for item in items {
        match item {
            ImplItem::Fn(f) => {
                let attr = FnTjsAttributes::parse(&f.attrs).unwrap();
                if attr.skip
                    || attr.static_member
                    || attr.get_prop
                    || attr.method
                    || attr.class_dispatch.is_some()
                    || attr.object_dispatch.is_some()
                {
                    continue;
                }
                if attr.constructor {
                    if constructor_class.is_none() {
                        constructor_class = Some(f);
                    } else {
                        panic!("Two function was marked as main constructor.");
                    }
                }
                if f.sig
                    .inputs
                    .first()
                    .is_some_and(|f| matches!(f, FnArg::Receiver(_)))
                {
                    continue;
                }
                if !returns_self_or_result_self(&f.sig.output, self_ty) {
                    continue;
                }
                if f.sig.ident == "new" {
                    new_class = Some(f);
                }
                first_class.get_or_insert(f);
            }
            _ => {}
        }
    }
    constructor_class.or(new_class.or(first_class))
}

fn find_constructors<'a>(
    items: &'a [ImplItem],
    main_constructor: &ImplItemFn,
    self_ty: &syn::Type,
) -> Vec<&'a ImplItemFn> {
    let mut data = Vec::new();
    for item in items {
        match item {
            ImplItem::Fn(f) => {
                if f.sig.ident == main_constructor.sig.ident {
                    continue;
                }
                let attr = FnTjsAttributes::parse(&f.attrs).unwrap();
                if attr.skip
                    || attr.static_member
                    || attr.get_prop
                    || attr.method
                    || attr.class_dispatch.is_some()
                    || attr.object_dispatch.is_some()
                {
                    continue;
                }
                if f.sig
                    .inputs
                    .first()
                    .is_some_and(|f| matches!(f, FnArg::Receiver(_)))
                {
                    continue;
                }
                if !returns_self_or_result_self(&f.sig.output, self_ty) {
                    continue;
                }
                data.push(f);
            }
            _ => {}
        }
    }
    data
}

fn peel_type(ty: &syn::Type) -> &syn::Type {
    match ty {
        syn::Type::Group(group) => peel_type(&group.elem),
        syn::Type::Paren(paren) => peel_type(&paren.elem),
        other => other,
    }
}

fn extract_option_inner_type(ty: &syn::Type) -> Option<&syn::Type> {
    use syn::{GenericArgument, PathArguments, Type, TypePath};

    let inner = peel_type(ty);
    if let Type::Path(TypePath { qself: None, path }) = inner {
        if let Some(segment) = path.segments.last() {
            if segment.ident == "Option" {
                if let PathArguments::AngleBracketed(ref args) = segment.arguments {
                    if args.args.len() == 1 {
                        if let Some(GenericArgument::Type(inner_ty)) = args.args.first() {
                            return Some(inner_ty);
                        }
                    }
                }
            }
        }
    }
    None
}

fn is_option_type(ty: &syn::Type) -> bool {
    extract_option_inner_type(ty).is_some()
}

fn extract_result_ok_type(ty: &syn::Type) -> Option<&syn::Type> {
    use syn::{GenericArgument, PathArguments, Type, TypePath};
    let inner = peel_type(ty);
    if let Type::Path(TypePath { qself: None, path }) = inner {
        if let Some(segment) = path.segments.last() {
            if segment.ident == "Result" {
                if let PathArguments::AngleBracketed(args) = &segment.arguments {
                    let len = args.args.len();
                    if len == 1 || len == 2 {
                        if let Some(GenericArgument::Type(ok_ty)) = args.args.first() {
                            return Some(ok_ty);
                        }
                    }
                }
            }
        }
    }
    None
}

fn is_result_type(ty: &syn::Type) -> bool {
    extract_result_ok_type(ty).is_some()
}

fn gen_assign_result(return_type: &ReturnType) -> proc_macro2::TokenStream {
    let is_option = match return_type {
        ReturnType::Default => false,
        ReturnType::Type(_, ty) => {
            let effective_ty = extract_result_ok_type(ty).unwrap_or(ty);
            is_option_type(effective_ty)
        }
    };
    if is_option {
        quote! {
            match re {
                ::core::option::Option::Some(v) => (*result).assign(v),
                ::core::option::Option::None => (*result).assign(()),
            };
        }
    } else {
        quote! { (*result).assign(re); }
    }
}

fn gen_fn_params<'a>(
    typed_args: impl Iterator<Item = &'a syn::PatType>,
    function_serde: bool,
) -> (
    usize,
    Vec<proc_macro2::TokenStream>,
    Vec<proc_macro2::TokenStream>,
) {
    use syn::Pat;
    let mut min_args = 0;
    let mut param_idx = 0usize;
    let mut streams = Vec::new();
    let mut args = Vec::new();

    for t in typed_args {
        let name = match t.pat.as_ref() {
            Pat::Ident(idt) => idt.ident.clone(),
            _ => panic!("Unsupported name decalre of argument."),
        };
        if arg_is_this(&t.attrs).unwrap() {
            streams.push(quote! {
                let #name = tjs_obj;
            });
        } else {
            if !is_option_type(&t.ty) {
                min_args = param_idx + 1;
            }
            streams.push(gen_param_stream(t, param_idx, function_serde));
            param_idx += 1;
        }
        args.push(quote!(#name,));
    }

    (min_args, streams, args)
}

fn gen_constructor(f: &ImplItemFn, self_ty: &syn::Type) -> proc_macro2::TokenStream {
    use syn::ReturnType;
    let function_serde = FnTjsAttributes::parse(&f.attrs).unwrap().serde;
    let typed_args = f.sig.inputs.iter().map(|arg| match arg {
        FnArg::Receiver(_) => panic!("constructor can not have a self argument."),
        FnArg::Typed(t) => t,
    });
    let (min_args, streams, args) = gen_fn_params(typed_args, function_serde);
    let name = f.sig.ident.clone();
    let output_type = match &f.sig.output {
        ReturnType::Default => panic!("constructor mut return something."),
        ReturnType::Type(_, ty) => ty,
    };
    let result = if is_result_type(&output_type) {
        quote!(
            let re = match re {
                Ok(re) => re,
                Err(e) => {
                    throw_exception_message!("Failed to construct object: {}", e);
                }
            };
        )
    } else {
        quote!()
    };
    quote! {
        if numparams < (#min_args as tjs_int) {
            return Err(TJS_E_BADPARAMCOUNT);
        }
        if numparams > 0 && param.is_null() {
            throw_null_access();
        }
        #(#streams)*
        let re = #self_ty::#name(#(#args)*);
        #result
        Ok(Box::new(re))
    }
}

fn non_this_typed_arg_count(f: &ImplItemFn) -> usize {
    f.sig
        .inputs
        .iter()
        .filter(|arg| match arg {
            FnArg::Receiver(_) => false,
            FnArg::Typed(t) => !arg_is_this(&t.attrs).unwrap(),
        })
        .count()
}

fn find_get_prop_func<'a>(items: &'a [ImplItem], self_ty: &syn::Type) -> Vec<&'a ImplItemFn> {
    let mut data = Vec::new();
    for item in items {
        match item {
            ImplItem::Fn(f) => {
                let attr = FnTjsAttributes::parse(&f.attrs).unwrap();
                if attr.skip
                    || attr.static_member
                    || attr.constructor
                    || attr.method
                    || attr.class_dispatch.is_some()
                    || attr.object_dispatch.is_some()
                {
                    continue;
                }
                if attr.get_prop {
                    data.push(f);
                    continue;
                }
                if !f
                    .sig
                    .inputs
                    .first()
                    .is_some_and(|f| matches!(f, FnArg::Receiver(_)))
                {
                    continue;
                }
                if non_this_typed_arg_count(f) != 0 {
                    continue;
                }
                if returns_self_or_result_self(&f.sig.output, self_ty) {
                    continue;
                }
                if !f.sig.ident.to_string().starts_with("get_") {
                    continue;
                }
                data.push(f);
            }
            _ => {}
        }
    }
    data
}

fn find_setter_for_getter<'a>(items: &'a [ImplItem], getter_name: &str) -> Option<&'a ImplItemFn> {
    let setter_name = format!(
        "set_{}",
        getter_name.strip_prefix("get_").unwrap_or(getter_name)
    );
    for item in items {
        match item {
            ImplItem::Fn(f) => {
                let attr = FnTjsAttributes::parse(&f.attrs).unwrap();
                if attr.skip
                    || attr.static_member
                    || attr.constructor
                    || attr.method
                    || attr.class_dispatch.is_some()
                    || attr.object_dispatch.is_some()
                {
                    continue;
                }
                if f.sig.ident == setter_name {
                    if matches!(f.sig.inputs.first(), Some(FnArg::Receiver(_)))
                        && non_this_typed_arg_count(f) >= 1
                    {
                        return Some(f);
                    }
                }
            }
            _ => {}
        }
    }
    None
}

fn find_methods<'a>(items: &'a [ImplItem], self_ty: &syn::Type) -> Vec<&'a ImplItemFn> {
    let mut data = Vec::new();
    for item in items {
        match item {
            ImplItem::Fn(f) => {
                let attr = FnTjsAttributes::parse(&f.attrs).unwrap();
                if attr.skip
                    || attr.static_member
                    || attr.static_method
                    || attr.constructor
                    || attr.get_prop
                    || attr.class_dispatch.is_some()
                    || attr.object_dispatch.is_some()
                {
                    continue;
                }
                // Exclude convention-based property getters (handled by find_get_prop_func)
                if !attr.method
                    && matches!(f.sig.inputs.first(), Some(FnArg::Receiver(_)))
                    && non_this_typed_arg_count(f) == 0
                    && f.sig.ident.to_string().starts_with("get_")
                {
                    continue;
                }
                // Exclude convention-based property setters (handled by find_setter_for_getter)
                if !attr.method
                    && matches!(f.sig.inputs.first(), Some(FnArg::Receiver(_)))
                    && non_this_typed_arg_count(f) >= 1
                    && f.sig.ident.to_string().starts_with("set_")
                {
                    let suffix = f
                        .sig
                        .ident
                        .to_string()
                        .strip_prefix("set_")
                        .unwrap()
                        .to_string();
                    let getter_name = format!("get_{}", suffix);
                    let has_getter = items.iter().any(
                        |item| matches!(item, ImplItem::Fn(gf) if gf.sig.ident == getter_name),
                    );
                    if has_getter {
                        continue;
                    }
                }
                if f.sig
                    .inputs
                    .first()
                    .is_none_or(|f| matches!(f, FnArg::Typed(_)))
                {
                    continue;
                }
                if returns_self_or_result_self(&f.sig.output, self_ty) {
                    continue;
                }
                data.push(f);
            }
            _ => {}
        }
    }
    data
}

const DISPATCH_HASHMAP_THRESHOLD: usize = 8;

const VALID_DISPATCH_METHODS: &[&str] = &[
    "before_destruction",
    "func_call",
    "func_call_by_num",
    "prop_get",
    "prop_get_by_num",
    "prop_set",
    "prop_set_by_num",
    "get_count",
    "get_count_by_num",
    "prop_set_by_vs",
    "enum_members",
    "delete_member",
    "delete_member_by_num",
    "invalidate",
    "invalidate_by_num",
    "is_valid",
    "is_valid_by_num",
    "create_new",
    "create_new_by_num",
    "is_instance_of",
    "is_instance_of_by_num",
    "operation",
    "operation_by_num",
    "native_instance_support",
    "class_instance_info",
];

fn collect_dispatch_fns<'a>(
    items: &'a [ImplItem],
    dispatch_enabled: bool,
) -> syn::Result<(
    std::collections::HashMap<String, &'a ImplItemFn>,
    std::collections::HashMap<String, &'a ImplItemFn>,
)> {
    let mut class_fns = std::collections::HashMap::new();
    let mut object_fns = std::collections::HashMap::new();
    for item in items {
        if let ImplItem::Fn(f) = item {
            let attr = FnTjsAttributes::parse(&f.attrs)?;
            if attr.class_dispatch.is_none() && attr.object_dispatch.is_none() {
                continue;
            }
            if !dispatch_enabled {
                return Err(Error::new(
                    f.sig.ident.span(),
                    "`#[tjs(class_dispatch)]` and `#[tjs(object_dispatch)]` require `#[tjs(dispatch)]` on the impl block",
                ));
            }
            if attr.class_dispatch.is_some() && attr.object_dispatch.is_some() {
                return Err(Error::new(
                    f.sig.ident.span(),
                    "a function cannot be marked both `class_dispatch` and `object_dispatch`",
                ));
            }
            let (is_class, target_name) = if let Some(target) = attr.class_dispatch {
                let name = target
                    .map(|lit| lit.value())
                    .unwrap_or_else(|| f.sig.ident.to_string());
                (true, name)
            } else {
                let target = attr.object_dispatch.unwrap();
                let name = target
                    .map(|lit| lit.value())
                    .unwrap_or_else(|| f.sig.ident.to_string());
                (false, name)
            };
            if !VALID_DISPATCH_METHODS.contains(&target_name.as_str()) {
                return Err(Error::new(
                    f.sig.ident.span(),
                    format!("`{}` is not a valid `TJSDispatch` method name", target_name),
                ));
            }
            if is_class {
                if class_fns.insert(target_name.clone(), f).is_some() {
                    return Err(Error::new(
                        f.sig.ident.span(),
                        format!("duplicate `#[tjs(class_dispatch)]` for `{}`", target_name),
                    ));
                }
            } else if object_fns.insert(target_name.clone(), f).is_some() {
                return Err(Error::new(
                    f.sig.ident.span(),
                    format!("duplicate `#[tjs(object_dispatch)]` for `{}`", target_name),
                ));
            }
        }
    }
    Ok((class_fns, object_fns))
}

fn gen_member_lookup(
    map_ident: &str,
    entries: &[(LitStr, proc_macro2::TokenStream)],
    fallback: proc_macro2::TokenStream,
) -> proc_macro2::TokenStream {
    if entries.is_empty() {
        return fallback;
    }
    if entries.len() < DISPATCH_HASHMAP_THRESHOLD {
        let arms = entries.iter().map(|(name, body)| {
            quote! {
                tjs_ws!(#name) => { #body }
            }
        });
        quote! {
            match member_slice {
                #(#arms)*
                _ => { #fallback }
            }
        }
    } else {
        let map_ident = Ident::new(map_ident, Span::call_site());
        let inserts = entries.iter().enumerate().map(|(idx, (name, _))| {
            quote! {
                m.insert(tjs_ws!(#name) as &'static [u16], #idx);
            }
        });
        let arms = entries.iter().enumerate().map(|(idx, (_, body))| {
            quote! {
                ::core::option::Option::Some(#idx) => { #body }
            }
        });
        quote! {
            static #map_ident: ::std::sync::LazyLock<::std::collections::HashMap<&'static [u16], usize>> =
                ::std::sync::LazyLock::new(|| {
                    let mut m = ::std::collections::HashMap::new();
                    #(#inserts)*
                    m
                });
            match #map_ident.get(member_slice).copied() {
                #(#arms)*
                _ => { #fallback }
            }
        }
    }
}

fn gen_class_dispatch_call(
    self_ty: &syn::Type,
    f: &ImplItemFn,
    args: proc_macro2::TokenStream,
) -> proc_macro2::TokenStream {
    let ident = &f.sig.ident;
    quote! { #self_ty::#ident(#args) }
}

fn gen_object_dispatch_call(
    self_ty: &syn::Type,
    f: &ImplItemFn,
    args: proc_macro2::TokenStream,
) -> proc_macro2::TokenStream {
    let ident = &f.sig.ident;
    let has_receiver = f
        .sig
        .inputs
        .first()
        .is_some_and(|arg| matches!(arg, FnArg::Receiver(_)));
    if has_receiver {
        quote! {
            match self.inner.as_mut() {
                ::core::option::Option::Some(s) => s.#ident(#args),
                ::core::option::Option::None => TJS_E_INVALIDOBJECT,
            }
        }
    } else {
        quote! { #self_ty::#ident(#args) }
    }
}

fn gen_extra_dispatch_methods(
    self_ty: &syn::Type,
    fns: &std::collections::HashMap<String, &ImplItemFn>,
    is_object: bool,
) -> Vec<proc_macro2::TokenStream> {
    let handled_elsewhere = [
        "before_destruction",
        "func_call",
        "prop_get",
        "prop_set",
        "is_instance_of",
        "class_instance_info",
        "create_new",
        "invalidate",
        "is_valid",
        "native_instance_support",
    ];
    let mut out = Vec::new();
    let call_for = |f: &ImplItemFn, args: proc_macro2::TokenStream| {
        if is_object {
            gen_object_dispatch_call(self_ty, f, args)
        } else {
            gen_class_dispatch_call(self_ty, f, args)
        }
    };
    for (name, f) in fns {
        if handled_elsewhere.contains(&name.as_str()) {
            continue;
        }
        // Only object dispatch handles invalidate/is_valid/native_instance_support specially,
        // and only class dispatch handles create_new specially.
        match name.as_str() {
            "func_call_by_num" => {
                let body = call_for(f, quote!(flag, num, result, numparams, param, objthis));
                out.push(quote! {
                    fn func_call_by_num(
                        &mut self,
                        flag: tjs_uint32,
                        num: tjs_int,
                        result: *mut tTJSVariant,
                        numparams: tjs_int,
                        param: *mut *mut tTJSVariant,
                        objthis: *mut iTJSDispatch2,
                    ) -> tjs_error { #body }
                });
            }
            "prop_get_by_num" => {
                let body = call_for(f, quote!(flag, num, result, objthis));
                out.push(quote! {
                    fn prop_get_by_num(
                        &mut self,
                        flag: tjs_uint32,
                        num: tjs_int,
                        result: *mut tTJSVariant,
                        objthis: *mut iTJSDispatch2,
                    ) -> tjs_error { #body }
                });
            }
            "prop_set_by_num" => {
                let body = call_for(f, quote!(flag, num, param, objthis));
                out.push(quote! {
                    fn prop_set_by_num(
                        &mut self,
                        flag: tjs_uint32,
                        num: tjs_int,
                        param: *const tTJSVariant,
                        objthis: *mut iTJSDispatch2,
                    ) -> tjs_error { #body }
                });
            }
            "get_count" => {
                let body = call_for(f, quote!(result, membername, hint, objthis));
                out.push(quote! {
                    fn get_count(
                        &mut self,
                        result: *mut tjs_int,
                        membername: *const tjs_char,
                        hint: *mut tjs_uint32,
                        objthis: *mut iTJSDispatch2,
                    ) -> tjs_error { #body }
                });
            }
            "get_count_by_num" => {
                let body = call_for(f, quote!(result, num, objthis));
                out.push(quote! {
                    fn get_count_by_num(
                        &mut self,
                        result: *mut tjs_int,
                        num: tjs_int,
                        objthis: *mut iTJSDispatch2,
                    ) -> tjs_error { #body }
                });
            }
            "prop_set_by_vs" => {
                let body = call_for(f, quote!(flag, membername, param, objthis));
                out.push(quote! {
                    fn prop_set_by_vs(
                        &mut self,
                        flag: tjs_uint32,
                        membername: *mut tTJSVariantString,
                        param: *const tTJSVariant,
                        objthis: *mut iTJSDispatch2,
                    ) -> tjs_error { #body }
                });
            }
            "enum_members" => {
                let body = call_for(f, quote!(flag, callback, objthis));
                out.push(quote! {
                    fn enum_members(
                        &mut self,
                        flag: tjs_uint32,
                        callback: *mut tTJSVariantClosure,
                        objthis: *mut iTJSDispatch2,
                    ) -> tjs_error { #body }
                });
            }
            "delete_member" => {
                let body = call_for(f, quote!(flag, membername, hint, objthis));
                out.push(quote! {
                    fn delete_member(
                        &mut self,
                        flag: tjs_uint32,
                        membername: *const tjs_char,
                        hint: *mut tjs_uint32,
                        objthis: *mut iTJSDispatch2,
                    ) -> tjs_error { #body }
                });
            }
            "delete_member_by_num" => {
                let body = call_for(f, quote!(flag, num, objthis));
                out.push(quote! {
                    fn delete_member_by_num(
                        &mut self,
                        flag: tjs_uint32,
                        num: tjs_int,
                        objthis: *mut iTJSDispatch2,
                    ) -> tjs_error { #body }
                });
            }
            "invalidate_by_num" => {
                let body = call_for(f, quote!(flag, num, objthis));
                out.push(quote! {
                    fn invalidate_by_num(
                        &mut self,
                        flag: tjs_uint32,
                        num: tjs_int,
                        objthis: *mut iTJSDispatch2,
                    ) -> tjs_error { #body }
                });
            }
            "is_valid_by_num" => {
                let body = call_for(f, quote!(flag, num, objthis));
                out.push(quote! {
                    fn is_valid_by_num(
                        &mut self,
                        flag: tjs_uint32,
                        num: tjs_int,
                        objthis: *mut iTJSDispatch2,
                    ) -> tjs_error { #body }
                });
            }
            "create_new_by_num" => {
                let body = call_for(f, quote!(flag, num, result, numparams, param, objthis));
                out.push(quote! {
                    fn create_new_by_num(
                        &mut self,
                        flag: tjs_uint32,
                        num: tjs_int,
                        result: *mut *mut iTJSDispatch2,
                        numparams: tjs_int,
                        param: *mut *mut tTJSVariant,
                        objthis: *mut iTJSDispatch2,
                    ) -> tjs_error { #body }
                });
            }
            "is_instance_of_by_num" => {
                let body = call_for(f, quote!(flag, num, classname, objthis));
                out.push(quote! {
                    fn is_instance_of_by_num(
                        &mut self,
                        flag: tjs_uint32,
                        num: tjs_int,
                        classname: *const tjs_char,
                        objthis: *mut iTJSDispatch2,
                    ) -> tjs_error { #body }
                });
            }
            "operation" => {
                let body = call_for(f, quote!(flag, membername, hint, result, param, objthis));
                out.push(quote! {
                    fn operation(
                        &mut self,
                        flag: tjs_uint32,
                        membername: *const tjs_char,
                        hint: *mut tjs_uint32,
                        result: *mut tTJSVariant,
                        param: *const tTJSVariant,
                        objthis: *mut iTJSDispatch2,
                    ) -> tjs_error { #body }
                });
            }
            "operation_by_num" => {
                let body = call_for(f, quote!(flag, num, result, param, objthis));
                out.push(quote! {
                    fn operation_by_num(
                        &mut self,
                        flag: tjs_uint32,
                        num: tjs_int,
                        result: *mut tTJSVariant,
                        param: *const tTJSVariant,
                        objthis: *mut iTJSDispatch2,
                    ) -> tjs_error { #body }
                });
            }
            _ => {}
        }
    }
    // Cross-side methods that have default handling on one side and simple forwarding on the other:
    if is_object {
        if let Some(f) = fns.get("create_new") {
            let body = call_for(
                f,
                quote!(flag, membername, hint, result, numparams, param, objthis),
            );
            out.push(quote! {
                fn create_new(
                    &mut self,
                    flag: tjs_uint32,
                    membername: *const tjs_char,
                    hint: *mut tjs_uint32,
                    result: *mut *mut iTJSDispatch2,
                    numparams: tjs_int,
                    param: *mut *mut tTJSVariant,
                    objthis: *mut iTJSDispatch2,
                ) -> tjs_error { #body }
            });
        }
    } else {
        if let Some(f) = fns.get("invalidate") {
            let body = call_for(f, quote!(flag, membername, hint, objthis));
            out.push(quote! {
                fn invalidate(
                    &mut self,
                    flag: tjs_uint32,
                    membername: *const tjs_char,
                    hint: *mut tjs_uint32,
                    objthis: *mut iTJSDispatch2,
                ) -> tjs_error { #body }
            });
        }
        if let Some(f) = fns.get("is_valid") {
            let body = call_for(f, quote!(flag, membername, hint, objthis));
            out.push(quote! {
                fn is_valid(
                    &mut self,
                    flag: tjs_uint32,
                    membername: *const tjs_char,
                    hint: *mut tjs_uint32,
                    objthis: *mut iTJSDispatch2,
                ) -> tjs_error { #body }
            });
        }
        if let Some(f) = fns.get("native_instance_support") {
            let body = call_for(f, quote!(flag, classid, pointer));
            out.push(quote! {
                fn native_instance_support(
                    &mut self,
                    flag: tjs_uint32,
                    classid: tjs_int32,
                    pointer: *mut *mut iTJSNativeInstance,
                ) -> tjs_error { #body }
            });
        }
        if let Some(f) = fns.get("before_destruction") {
            let ident = &f.sig.ident;
            out.push(quote! {
                fn before_destruction(&mut self) { #self_ty::#ident(); }
            });
        }
    }
    out
}

fn gen_dispatch_tjs2_class(
    input: &ItemImpl,
    emitted_input: &ItemImpl,
    runtime_crate: &proc_macro2::TokenStream,
    class_name: &LitStr,
    classid_name: &Ident,
    no_prop_get_method: bool,
    class_dispatch_fns: &std::collections::HashMap<String, &ImplItemFn>,
    object_dispatch_fns: &std::collections::HashMap<String, &ImplItemFn>,
) -> proc_macro2::TokenStream {
    let self_ty = &input.self_ty;
    let constructor = find_constructor(&input.items, self_ty);
    let main_ctor_body = constructor.map(|c| gen_constructor(c, self_ty));
    let invalidate = input
        .items
        .iter()
        .filter_map(|s| match s {
            ImplItem::Fn(s) if s.sig.ident == "invalidate" => {
                let attr = FnTjsAttributes::parse(&s.attrs).unwrap();
                if attr.skip || attr.class_dispatch.is_some() || attr.object_dispatch.is_some() {
                    return None;
                }
                Some(quote! { s.invalidate() })
            }
            _ => None,
        })
        .next()
        .unwrap_or_default();

    // Class static members stored in ClassDispatch struct.
    let mut static_member_fields = Vec::new();
    let mut static_member_inits = Vec::new();
    let mut static_member_get_entries = Vec::new();
    let mut static_member_set_entries = Vec::new();
    for (idx, item) in input.items.iter().enumerate() {
        if let ImplItem::Fn(s) = item {
            let attrs = FnTjsAttributes::parse(&s.attrs).unwrap();
            if !attrs.static_member
                || attrs.class_dispatch.is_some()
                || attrs.object_dispatch.is_some()
            {
                continue;
            }
            let ident = &s.sig.ident;
            let mut fnn = LitStr::new(&ident.to_string(), ident.span());
            if let Some(n) = attrs.rename {
                fnn = n;
            } else if let Some(case) = attrs.case {
                fnn = LitStr::new(&fnn.value().to_case(case), fnn.span());
            }
            let field = Ident::new(&format!("static_member_{}", idx), ident.span());
            static_member_fields.push(quote! { #field: #runtime_crate::tp_stub::tTJSVariant, });
            static_member_inits.push(quote! { #field: #self_ty::#ident(), });
            static_member_get_entries.push((
                fnn.clone(),
                quote! {
                    if !result.is_null() {
                        unsafe { (*result).copy_ref(&self.#field); }
                    }
                    return TJS_S_OK;
                },
            ));
            static_member_set_entries.push((
                fnn,
                quote! {
                    if !param.is_null() {
                        self.#field.copy_ref(unsafe { &*param });
                    }
                    return TJS_S_OK;
                },
            ));
        }
    }

    // Class func_call entries: named constructors + static methods.
    let mut class_func_entries = Vec::new();
    let mut class_method_fns = Vec::new();
    let mut class_method_prop_get_entries = Vec::new();
    if let Some(main) = constructor {
        for (idx, s) in find_constructors(&input.items, main, self_ty)
            .into_iter()
            .enumerate()
        {
            let attrs = FnTjsAttributes::parse(&s.attrs).unwrap();
            let mut bident = s.sig.ident.clone();
            if let Some(n) = attrs.rename {
                bident = Ident::new(&n.value(), n.span());
            } else if let Some(case) = attrs.case {
                bident = Ident::new(&bident.to_string().to_case(case), bident.span());
            }
            let fnn = LitStr::new(&bident.to_string(), bident.span());
            let fn_ident = Ident::new(&format!("__class_ctor_{}", idx), s.sig.ident.span());
            let g = gen_constructor(s, self_ty);
            let body = quote! {
                let tjs_obj = objthis;
                let inner = (|| -> ::core::result::Result<::std::boxed::Box<#self_ty>, i32> {
                    #g
                })();
                match inner {
                    ::core::result::Result::Ok(data) => {
                        if !result.is_null() {
                            let obj = tTJSDispatch::new(ObjectDispatch {
                                inner: ::core::option::Option::Some(data),
                            });
                            unsafe {
                                (*result).assign(obj);
                                (*obj).release();
                            }
                        }
                        TJS_S_OK
                    }
                    ::core::result::Result::Err(e) => e,
                }
            };
            class_method_fns.push(quote! {
                fn #fn_ident(
                    result: *mut #runtime_crate::tp_stub::tTJSVariant,
                    numparams: #runtime_crate::tp_stub::tjs_int,
                    param: *mut *mut #runtime_crate::tp_stub::tTJSVariant,
                    objthis: *mut #runtime_crate::tp_stub::iTJSDispatch2,
                ) -> #runtime_crate::tp_stub::tjs_error {
                    use #runtime_crate::{tp_stub::*, *};
                    #body
                }
            });
            class_func_entries.push((
                fnn.clone(),
                quote! {
                    return #fn_ident(result, numparams, param, objthis);
                },
            ));
            class_method_prop_get_entries.push((
                fnn,
                quote! {
                    if !result.is_null() {
                        let func = tTJSDispatch::new(MethodDispatch(#fn_ident));
                        unsafe {
                            (*result).assign(func);
                            (*func).release();
                        }
                    }
                    return TJS_S_OK;
                },
            ));
        }
    }
    for (idx, item) in input.items.iter().enumerate() {
        if let ImplItem::Fn(s) = item {
            let attrs = FnTjsAttributes::parse(&s.attrs).unwrap();
            let is_explicit = attrs.static_method;
            let is_auto = !is_explicit
                && !attrs.skip
                && !attrs.static_member
                && !attrs.constructor
                && !attrs.get_prop
                && !attrs.method
                && !attrs.class_dispatch.is_some()
                && !attrs.object_dispatch.is_some()
                && !s
                    .sig
                    .inputs
                    .iter()
                    .any(|arg| matches!(arg, FnArg::Receiver(_)))
                && !returns_self_or_result_self(&s.sig.output, self_ty);
            if !is_explicit && !is_auto {
                continue;
            }
            let mut bident = s.sig.ident.clone();
            if let Some(n) = attrs.rename {
                bident = Ident::new(&n.value(), n.span());
            } else if let Some(case) = attrs.case {
                bident = Ident::new(&bident.to_string().to_case(case), bident.span());
            }
            let fnn = LitStr::new(&bident.to_string(), bident.span());
            let oident = &s.sig.ident;
            let is_result = match &s.sig.output {
                ReturnType::Default => false,
                ReturnType::Type(_, ty) => is_result_type(ty),
            };
            let result_check = if is_result {
                quote! {
                    let re = match re {
                        ::core::result::Result::Ok(re) => re,
                        ::core::result::Result::Err(e) => {
                            throw_exception_message!("Failed to call static method: {}", e);
                        }
                    };
                }
            } else {
                quote!()
            };
            let return_stream = gen_assign_result(&s.sig.output);
            let typed_args = s.sig.inputs.iter().map(|arg| match arg {
                FnArg::Typed(t) => t,
                FnArg::Receiver(_) => panic!("static_method can not have a self argument."),
            });
            let (min_args, streams, args) = gen_fn_params(typed_args, attrs.serde);
            let fn_ident = Ident::new(&format!("__class_static_fn_{}", idx), s.sig.ident.span());
            class_method_fns.push(quote! {
                fn #fn_ident(
                    result: *mut #runtime_crate::tp_stub::tTJSVariant,
                    numparams: #runtime_crate::tp_stub::tjs_int,
                    param: *mut *mut #runtime_crate::tp_stub::tTJSVariant,
                    objthis: *mut #runtime_crate::tp_stub::iTJSDispatch2,
                ) -> #runtime_crate::tp_stub::tjs_error {
                    use #runtime_crate::{tp_stub::*, *};
                    let tjs_obj = objthis;
                    if numparams < (#min_args as tjs_int) {
                        return TJS_E_BADPARAMCOUNT;
                    }
                    if numparams > 0 && param.is_null() {
                        throw_null_access();
                    }
                    #(#streams)*
                    let re = #self_ty::#oident(#(#args)*);
                    #result_check
                    if !result.is_null() {
                        unsafe { #return_stream }
                    }
                    TJS_S_OK
                }
            });
            class_func_entries.push((
                fnn.clone(),
                quote! {
                    return #fn_ident(result, numparams, param, objthis);
                },
            ));
            class_method_prop_get_entries.push((
                fnn,
                quote! {
                    if !result.is_null() {
                        let func = tTJSDispatch::new(MethodDispatch(#fn_ident));
                        unsafe {
                            (*result).assign(func);
                            (*func).release();
                        }
                    }
                    return TJS_S_OK;
                },
            ));
        }
    }

    // Object func_call entries: instance methods.
    let mut object_func_entries = Vec::new();
    let mut object_method_fns = Vec::new();
    let mut object_method_prop_get_entries = Vec::new();
    for (idx, s) in find_methods(&input.items, self_ty).into_iter().enumerate() {
        let attrs = FnTjsAttributes::parse(&s.attrs).unwrap();
        let mut bident = s.sig.ident.clone();
        if let Some(n) = attrs.rename {
            bident = Ident::new(&n.value(), n.span());
        } else if let Some(case) = attrs.case {
            bident = Ident::new(&bident.to_string().to_case(case), bident.span());
        }
        let fnn = LitStr::new(&bident.to_string(), bident.span());
        let oident = &s.sig.ident;
        let is_result = match &s.sig.output {
            ReturnType::Default => false,
            ReturnType::Type(_, ty) => is_result_type(ty),
        };
        let result_check = if is_result {
            quote! {
                let re = match re {
                    ::core::result::Result::Ok(re) => re,
                    ::core::result::Result::Err(e) => {
                        throw_exception_message!("Failed to call method from object: {}", e);
                    }
                };
            }
        } else {
            quote!()
        };
        let return_stream = if attrs.return_this {
            quote! { (*result).assign(objthis); }
        } else {
            gen_assign_result(&s.sig.output)
        };
        let typed_args = s.sig.inputs.iter().skip(1).map(|arg| match arg {
            FnArg::Receiver(_) => panic!("params can not have a self argument."),
            FnArg::Typed(t) => t,
        });
        let (min_args, streams, args) = gen_fn_params(typed_args, attrs.serde);
        let fn_ident = Ident::new(&format!("__object_method_fn_{}", idx), s.sig.ident.span());
        object_method_fns.push(quote! {
            fn #fn_ident(
                result: *mut #runtime_crate::tp_stub::tTJSVariant,
                numparams: #runtime_crate::tp_stub::tjs_int,
                param: *mut *mut #runtime_crate::tp_stub::tTJSVariant,
                objthis: *mut #runtime_crate::tp_stub::iTJSDispatch2,
            ) -> #runtime_crate::tp_stub::tjs_error {
                use #runtime_crate::{tp_stub::*, *};
                if objthis.is_null() {
                    return TJS_E_NATIVECLASSCRASH;
                }
                let mut _this: *mut iTJSNativeInstance = ::core::ptr::null_mut();
                let hr = unsafe {
                    (*objthis).native_instance_support(
                        TJS_NIS_GETINSTANCE as u32,
                        #classid_name,
                        &mut _this,
                    )
                };
                if TJS_FAILED(hr) || _this.is_null() {
                    return TJS_E_NATIVECLASSCRASH;
                }
                let self_ = unsafe { &mut *(_this as *mut ObjectDispatch) };
                let tjs_obj = objthis;
                if numparams < (#min_args as tjs_int) {
                    return TJS_E_BADPARAMCOUNT;
                }
                if numparams > 0 && param.is_null() {
                    throw_null_access();
                }
                #(#streams)*
                let re = match self_.inner.as_mut() {
                    ::core::option::Option::Some(s) => s.#oident(#(#args)*),
                    ::core::option::Option::None => {
                        throw_exception_message!("Data is invalidated.");
                    }
                };
                #result_check
                if !result.is_null() {
                    unsafe { #return_stream }
                }
                TJS_S_OK
            }
        });
        object_func_entries.push((
            fnn.clone(),
            quote! {
                return #fn_ident(result, numparams, param, objthis);
            },
        ));
        object_method_prop_get_entries.push((
            fnn,
            quote! {
                if !result.is_null() {
                    let func = tTJSDispatch::new(MethodDispatch(#fn_ident));
                    let v = tTJSVariant::from((func, objthis));
                    unsafe {
                        (*result).copy_ref(&v);
                        (*func).release();
                    }
                }
                return TJS_S_OK;
            },
        ));
    }

    // Object prop_get / prop_set entries.
    let mut object_prop_fns = Vec::new();
    let mut object_prop_get_entries = Vec::new();
    let mut object_prop_set_entries = Vec::new();
    for (idx, s) in find_get_prop_func(&input.items, self_ty)
        .into_iter()
        .enumerate()
    {
        let attrs = FnTjsAttributes::parse(&s.attrs).unwrap();
        let mut bident = Ident::new(
            s.sig.ident.to_string().trim_start_matches("get_"),
            s.sig.ident.span(),
        );
        if let Some(n) = attrs.rename {
            bident = Ident::new(&n.value(), n.span());
        } else if let Some(case) = attrs.case {
            bident = Ident::new(&bident.to_string().to_case(case), bident.span());
        }
        let fnn = LitStr::new(&bident.to_string(), bident.span());
        let oident = &s.sig.ident;
        let output_type = match &s.sig.output {
            ReturnType::Default => panic!("get_prop mut return something."),
            ReturnType::Type(_, ty) => ty,
        };
        let result_check = if is_result_type(output_type) {
            quote! {
                let re = match re {
                    ::core::result::Result::Ok(re) => re,
                    ::core::result::Result::Err(e) => {
                        throw_exception_message!("Failed to get prop from object: {}", e);
                    }
                };
            }
        } else {
            quote!()
        };
        let return_stream = gen_assign_result(&s.sig.output);
        let getter_args: Vec<_> = s
            .sig
            .inputs
            .iter()
            .skip(1)
            .map(|arg| match arg {
                FnArg::Typed(t) if arg_is_this(&t.attrs).unwrap() => quote!(objthis,),
                _ => panic!("get_prop can only have self and #[tjs(this)] parameters"),
            })
            .collect();
        let get_fn_ident = Ident::new(&format!("__object_prop_get_fn_{}", idx), s.sig.ident.span());
        let set_fn_ident = Ident::new(&format!("__object_prop_set_fn_{}", idx), s.sig.ident.span());
        object_prop_fns.push(quote! {
            fn #get_fn_ident(
                result: *mut #runtime_crate::tp_stub::tTJSVariant,
                objthis: *mut #runtime_crate::tp_stub::iTJSDispatch2,
            ) -> #runtime_crate::tp_stub::tjs_error {
                use #runtime_crate::{tp_stub::*, *};
                if objthis.is_null() {
                    return TJS_E_NATIVECLASSCRASH;
                }
                let mut _this: *mut iTJSNativeInstance = ::core::ptr::null_mut();
                let hr = unsafe {
                    (*objthis).native_instance_support(
                        TJS_NIS_GETINSTANCE as u32,
                        #classid_name,
                        &mut _this,
                    )
                };
                if TJS_FAILED(hr) || _this.is_null() {
                    return TJS_E_NATIVECLASSCRASH;
                }
                let self_ = unsafe { &mut *(_this as *mut ObjectDispatch) };
                let re = match self_.inner.as_mut() {
                    ::core::option::Option::Some(s) => s.#oident(#(#getter_args)*),
                    ::core::option::Option::None => {
                        throw_exception_message!("Data is invalidated.");
                    }
                };
                #result_check
                if !result.is_null() {
                    unsafe { #return_stream }
                }
                TJS_S_OK
            }
        });
        if let Some(setter_fn) = find_setter_for_getter(&input.items, &s.sig.ident.to_string()) {
            let value_arg = setter_fn
                .sig
                .inputs
                .iter()
                .skip(1)
                .find_map(|arg| match arg {
                    FnArg::Typed(t) if !arg_is_this(&t.attrs).unwrap() => Some(t),
                    _ => None,
                })
                .expect("Setter must have a value parameter");
            let value_name = match value_arg.pat.as_ref() {
                syn::Pat::Ident(idt) => idt.ident.clone(),
                _ => panic!("Unsupported parameter pattern in setter"),
            };
            let setter_args: Vec<_> = setter_fn
                .sig
                .inputs
                .iter()
                .skip(1)
                .map(|arg| match arg {
                    FnArg::Typed(t) if arg_is_this(&t.attrs).unwrap() => quote!(objthis,),
                    FnArg::Typed(_) => quote!(#value_name,),
                    FnArg::Receiver(_) => panic!("Setter can not have multiple self arguments"),
                })
                .collect();
            let soident = &setter_fn.sig.ident;
            let setter_is_result = match &setter_fn.sig.output {
                ReturnType::Default => false,
                ReturnType::Type(_, ty) => is_result_type(ty),
            };
            let setter_body = if setter_is_result {
                quote! {
                    let re = match self_.inner.as_mut() {
                        ::core::option::Option::Some(s) => s.#soident(#(#setter_args)*),
                        ::core::option::Option::None => {
                            throw_exception_message!("Data is invalidated.");
                        }
                    };
                    if let ::core::result::Result::Err(e) = re {
                        throw_exception_message!("Failed to set prop on object: {}", e);
                    }
                }
            } else {
                quote! {
                    match self_.inner.as_mut() {
                        ::core::option::Option::Some(s) => { s.#soident(#(#setter_args)*); }
                        ::core::option::Option::None => {
                            throw_exception_message!("Data is invalidated.");
                        }
                    }
                }
            };
            object_prop_fns.push(quote! {
                fn #set_fn_ident(
                    param: *const #runtime_crate::tp_stub::tTJSVariant,
                    objthis: *mut #runtime_crate::tp_stub::iTJSDispatch2,
                ) -> #runtime_crate::tp_stub::tjs_error {
                    use #runtime_crate::{tp_stub::*, *};
                    if objthis.is_null() {
                        return TJS_E_NATIVECLASSCRASH;
                    }
                    let mut _this: *mut iTJSNativeInstance = ::core::ptr::null_mut();
                    let hr = unsafe {
                        (*objthis).native_instance_support(
                            TJS_NIS_GETINSTANCE as u32,
                            #classid_name,
                            &mut _this,
                        )
                    };
                    if TJS_FAILED(hr) || _this.is_null() {
                        return TJS_E_NATIVECLASSCRASH;
                    }
                    let self_ = unsafe { &mut *(_this as *mut ObjectDispatch) };
                    if param.is_null() {
                        return TJS_E_BADPARAMCOUNT;
                    }
                    let p = unsafe { &mut *(param as *mut tTJSVariant) };
                    let #value_name = match TjsParam::to_param(p) {
                        ::core::result::Result::Ok(t) => t,
                        ::core::result::Result::Err(e) => {
                            throw_exception_message!("Failed to convert param: {}", e);
                        }
                    };
                    #setter_body
                    TJS_S_OK
                }
            });
        } else {
            object_prop_fns.push(quote! {
                fn #set_fn_ident(
                    _param: *const #runtime_crate::tp_stub::tTJSVariant,
                    _objthis: *mut #runtime_crate::tp_stub::iTJSDispatch2,
                ) -> #runtime_crate::tp_stub::tjs_error {
                    #runtime_crate::tp_stub::TJS_E_ACCESSDENYED
                }
            });
        }
        object_prop_get_entries.push((
            fnn.clone(),
            quote! {
                if (flag & (TJS_IGNOREPROP as tjs_uint32)) != 0 {
                    if !result.is_null() {
                        let prop = tTJSDispatch::new(PropertyDispatch(#get_fn_ident, #set_fn_ident));
                        let v = tTJSVariant::from((prop, objthis));
                        unsafe {
                            (*result).copy_ref(&v);
                            (*prop).release();
                        }
                    }
                    return TJS_S_OK;
                }
                return #get_fn_ident(result, objthis);
            },
        ));
        object_prop_set_entries.push((
            fnn,
            quote! {
                return #set_fn_ident(param, objthis);
            },
        ));
    }

    // Class dispatch fallbacks.
    let class_func_fallback = if let Some(f) = class_dispatch_fns.get("func_call") {
        gen_class_dispatch_call(
            self_ty,
            f,
            quote!(flag, membername, hint, result, numparams, param, objthis),
        )
    } else {
        quote! { if !membername.is_null() { TJS_E_MEMBERNOTFOUND } else { TJS_E_NOTIMPL } }
    };
    let class_prop_get_fallback = if let Some(f) = class_dispatch_fns.get("prop_get") {
        gen_class_dispatch_call(self_ty, f, quote!(flag, membername, hint, result, objthis))
    } else {
        quote! { if !membername.is_null() { TJS_E_MEMBERNOTFOUND } else { TJS_E_NOTIMPL } }
    };
    let class_prop_set_fallback = if let Some(f) = class_dispatch_fns.get("prop_set") {
        gen_class_dispatch_call(self_ty, f, quote!(flag, membername, hint, param, objthis))
    } else {
        quote! { if !membername.is_null() { TJS_E_MEMBERNOTFOUND } else { TJS_E_NOTIMPL } }
    };
    let class_create_new_fallback = if let Some(f) = class_dispatch_fns.get("create_new") {
        gen_class_dispatch_call(
            self_ty,
            f,
            quote!(flag, membername, hint, result, numparams, param, objthis),
        )
    } else {
        quote! { if !membername.is_null() { TJS_E_MEMBERNOTFOUND } else { TJS_E_INVALIDPARAM } }
    };
    let class_is_instance_of_fallback = if let Some(f) = class_dispatch_fns.get("is_instance_of") {
        gen_class_dispatch_call(
            self_ty,
            f,
            quote!(flag, membername, hint, classname, objthis),
        )
    } else {
        quote! { if !membername.is_null() { TJS_E_MEMBERNOTFOUND } else { TJS_S_FALSE } }
    };
    let class_cii_fallback = if let Some(f) = class_dispatch_fns.get("class_instance_info") {
        gen_class_dispatch_call(self_ty, f, quote!(flag, num, value))
    } else {
        quote! { TJS_E_NOTIMPL }
    };

    let class_prop_get_all_entries: Vec<_> = static_member_get_entries
        .into_iter()
        .chain(
            class_method_prop_get_entries
                .into_iter()
                .map(|(name, body)| {
                    if no_prop_get_method {
                        (
                            name,
                            quote! {
                                if (flag & (TJS_IGNOREPROP as tjs_uint32)) != 0 {
                                    #body
                                } else {
                                    return #class_prop_get_fallback;
                                }
                            },
                        )
                    } else {
                        (name, body)
                    }
                }),
        )
        .collect();
    let class_func_lookup = gen_member_lookup(
        "CLASS_FUNC_MAP",
        &class_func_entries,
        class_func_fallback.clone(),
    );
    let class_prop_get_lookup = gen_member_lookup(
        "CLASS_PROP_GET_MAP",
        &class_prop_get_all_entries,
        class_prop_get_fallback.clone(),
    );
    let class_prop_set_lookup = gen_member_lookup(
        "CLASS_PROP_SET_MAP",
        &static_member_set_entries,
        class_prop_set_fallback.clone(),
    );

    let class_create_new_body = if let Some(ctor_body) = main_ctor_body {
        quote! {
            if membername.is_null() {
                let tjs_obj = objthis;
                let inner = (|| -> ::core::result::Result<::std::boxed::Box<#self_ty>, i32> {
                    #ctor_body
                })();
                return match inner {
                    ::core::result::Result::Ok(data) => {
                        if !result.is_null() {
                            unsafe {
                                *result = tTJSDispatch::new(ObjectDispatch {
                                    inner: ::core::option::Option::Some(data),
                                });
                            }
                        }
                        TJS_S_OK
                    }
                    ::core::result::Result::Err(e) => e,
                };
            }
            #class_create_new_fallback
        }
    } else {
        quote! { #class_create_new_fallback }
    };

    let class_extra_methods = gen_extra_dispatch_methods(self_ty, class_dispatch_fns, false);

    // Object dispatch fallbacks.
    let object_func_fallback = if let Some(f) = object_dispatch_fns.get("func_call") {
        gen_object_dispatch_call(
            self_ty,
            f,
            quote!(flag, membername, hint, result, numparams, param, objthis),
        )
    } else {
        quote! {
            if !membername.is_null() {
                if member_slice == tjs_ws!("finalize") {
                    TJS_S_OK
                } else {
                    TJS_E_MEMBERNOTFOUND
                }
            } else {
                TJS_E_NOTIMPL
            }
        }
    };
    let object_func_null_fallback = if let Some(f) = object_dispatch_fns.get("func_call") {
        gen_object_dispatch_call(
            self_ty,
            f,
            quote!(flag, membername, hint, result, numparams, param, objthis),
        )
    } else {
        quote! { TJS_E_NOTIMPL }
    };
    let object_prop_get_fallback = if let Some(f) = object_dispatch_fns.get("prop_get") {
        gen_object_dispatch_call(self_ty, f, quote!(flag, membername, hint, result, objthis))
    } else {
        quote! { if !membername.is_null() { TJS_E_MEMBERNOTFOUND } else { TJS_E_NOTIMPL } }
    };
    let object_prop_set_fallback = if let Some(f) = object_dispatch_fns.get("prop_set") {
        gen_object_dispatch_call(self_ty, f, quote!(flag, membername, hint, param, objthis))
    } else {
        quote! { if !membername.is_null() { TJS_E_MEMBERNOTFOUND } else { TJS_E_NOTIMPL } }
    };
    let object_is_instance_of_fallback = if let Some(f) = object_dispatch_fns.get("is_instance_of")
    {
        gen_object_dispatch_call(
            self_ty,
            f,
            quote!(flag, membername, hint, classname, objthis),
        )
    } else {
        quote! { if !membername.is_null() { TJS_E_MEMBERNOTFOUND } else { TJS_S_FALSE } }
    };
    let object_cii_fallback = if let Some(f) = object_dispatch_fns.get("class_instance_info") {
        gen_object_dispatch_call(self_ty, f, quote!(flag, num, value))
    } else {
        quote! { TJS_E_NOTIMPL }
    };
    let object_nis_fallback = if let Some(f) = object_dispatch_fns.get("native_instance_support") {
        gen_object_dispatch_call(self_ty, f, quote!(flag, classid, pointer))
    } else {
        quote! { TJS_E_NOTIMPL }
    };
    let object_is_valid_fallback = if let Some(f) = object_dispatch_fns.get("is_valid") {
        gen_object_dispatch_call(self_ty, f, quote!(flag, membername, hint, objthis))
    } else {
        quote! { TJS_E_MEMBERNOTFOUND }
    };
    let object_before_destruction = if let Some(f) = object_dispatch_fns.get("before_destruction") {
        let ident = &f.sig.ident;
        let has_receiver = f
            .sig
            .inputs
            .first()
            .is_some_and(|arg| matches!(arg, FnArg::Receiver(_)));
        let custom_call = if has_receiver {
            quote! {
                if let ::core::option::Option::Some(s) = self.inner.as_mut() {
                    s.#ident();
                }
            }
        } else {
            quote! { #self_ty::#ident(); }
        };
        quote! {
            fn before_destruction(&mut self) {
                #custom_call
                if let ::core::option::Option::Some(s) = self.inner.as_mut() {
                    #invalidate
                }
                self.inner.take();
            }
        }
    } else {
        quote! {
            fn before_destruction(&mut self) {
                if let ::core::option::Option::Some(s) = self.inner.as_mut() {
                    #invalidate
                }
                self.inner.take();
            }
        }
    };
    let object_invalidate = if let Some(f) = object_dispatch_fns.get("invalidate") {
        let custom_call =
            gen_object_dispatch_call(self_ty, f, quote!(flag, membername, hint, objthis));
        quote! {
            fn invalidate(
                &mut self,
                flag: tjs_uint32,
                membername: *const tjs_char,
                hint: *mut tjs_uint32,
                objthis: *mut iTJSDispatch2,
            ) -> tjs_error {
                let hr = #custom_call;
                if membername.is_null() {
                    self.inner.take();
                }
                hr
            }
        }
    } else {
        quote! {
            fn invalidate(
                &mut self,
                _flag: tjs_uint32,
                membername: *const tjs_char,
                _hint: *mut tjs_uint32,
                _objthis: *mut iTJSDispatch2,
            ) -> tjs_error {
                if membername.is_null() {
                    if let ::core::option::Option::Some(s) = self.inner.as_mut() {
                        #invalidate
                    }
                    self.inner.take();
                    TJS_S_OK
                } else {
                    TJS_E_MEMBERNOTFOUND
                }
            }
        }
    };

    let object_prop_get_all_entries: Vec<_> = object_prop_get_entries
        .into_iter()
        .chain(
            object_method_prop_get_entries
                .into_iter()
                .map(|(name, body)| {
                    if no_prop_get_method {
                        (
                            name,
                            quote! {
                                if (flag & (TJS_IGNOREPROP as tjs_uint32)) != 0 {
                                    #body
                                } else {
                                    return #object_prop_get_fallback;
                                }
                            },
                        )
                    } else {
                        (name, body)
                    }
                }),
        )
        .collect();
    let object_func_lookup = gen_member_lookup(
        "OBJECT_FUNC_MAP",
        &object_func_entries,
        object_func_fallback,
    );
    let object_prop_get_lookup = gen_member_lookup(
        "OBJECT_PROP_GET_MAP",
        &object_prop_get_all_entries,
        object_prop_get_fallback.clone(),
    );
    let object_prop_set_lookup = gen_member_lookup(
        "OBJECT_PROP_SET_MAP",
        &object_prop_set_entries,
        object_prop_set_fallback.clone(),
    );

    let object_extra_methods = gen_extra_dispatch_methods(self_ty, object_dispatch_fns, true);

    let method_dispatch_def = quote! {
        struct MethodDispatch(
            fn(
                result: *mut #runtime_crate::tp_stub::tTJSVariant,
                numparams: #runtime_crate::tp_stub::tjs_int,
                param: *mut *mut #runtime_crate::tp_stub::tTJSVariant,
                objthis: *mut #runtime_crate::tp_stub::iTJSDispatch2,
            ) -> #runtime_crate::tp_stub::tjs_error,
        );

        impl #runtime_crate::tp_stub::TJSDispatch for MethodDispatch {
            fn func_call(
                &mut self,
                _flag: #runtime_crate::tp_stub::tjs_uint32,
                membername: *const #runtime_crate::tp_stub::tjs_char,
                _hint: *mut #runtime_crate::tp_stub::tjs_uint32,
                result: *mut #runtime_crate::tp_stub::tTJSVariant,
                numparams: #runtime_crate::tp_stub::tjs_int,
                param: *mut *mut #runtime_crate::tp_stub::tTJSVariant,
                objthis: *mut #runtime_crate::tp_stub::iTJSDispatch2,
            ) -> #runtime_crate::tp_stub::tjs_error {
                use #runtime_crate::tp_stub::TJS_E_MEMBERNOTFOUND;
                if !membername.is_null() {
                    return TJS_E_MEMBERNOTFOUND;
                }
                (self.0)(result, numparams, param, objthis)
            }

            fn is_instance_of(
                &mut self,
                _flag: #runtime_crate::tp_stub::tjs_uint32,
                membername: *const #runtime_crate::tp_stub::tjs_char,
                _hint: *mut #runtime_crate::tp_stub::tjs_uint32,
                classname: *const #runtime_crate::tp_stub::tjs_char,
                _objthis: *mut #runtime_crate::tp_stub::iTJSDispatch2,
            ) -> #runtime_crate::tp_stub::tjs_error {
                #runtime_crate::function_is_instance_of(membername, classname)
            }

            fn class_instance_info(
                &mut self,
                flag: #runtime_crate::tp_stub::tjs_uint32,
                num: #runtime_crate::tp_stub::tjs_uint,
                value: *mut #runtime_crate::tp_stub::tTJSVariant,
            ) -> #runtime_crate::tp_stub::tjs_error {
                #runtime_crate::function_class_instance_info(flag, num, value)
            }
        }
    };

    let property_dispatch_def = if object_prop_fns.is_empty() {
        quote!()
    } else {
        quote! {
            struct PropertyDispatch(
                fn(
                    result: *mut #runtime_crate::tp_stub::tTJSVariant,
                    objthis: *mut #runtime_crate::tp_stub::iTJSDispatch2,
                ) -> #runtime_crate::tp_stub::tjs_error,
                fn(
                    param: *const #runtime_crate::tp_stub::tTJSVariant,
                    objthis: *mut #runtime_crate::tp_stub::iTJSDispatch2,
                ) -> #runtime_crate::tp_stub::tjs_error,
            );

            impl #runtime_crate::tp_stub::TJSDispatch for PropertyDispatch {
                fn prop_get(
                    &mut self,
                    _flag: #runtime_crate::tp_stub::tjs_uint32,
                    membername: *const #runtime_crate::tp_stub::tjs_char,
                    _hint: *mut #runtime_crate::tp_stub::tjs_uint32,
                    result: *mut #runtime_crate::tp_stub::tTJSVariant,
                    objthis: *mut #runtime_crate::tp_stub::iTJSDispatch2,
                ) -> #runtime_crate::tp_stub::tjs_error {
                    use #runtime_crate::tp_stub::{TJS_E_FAIL, TJS_E_MEMBERNOTFOUND, TJS_E_NATIVECLASSCRASH};
                    if !membername.is_null() {
                        return TJS_E_MEMBERNOTFOUND;
                    }
                    if objthis.is_null() {
                        return TJS_E_NATIVECLASSCRASH;
                    }
                    if result.is_null() {
                        return TJS_E_FAIL;
                    }
                    (self.0)(result, objthis)
                }

                fn prop_set(
                    &mut self,
                    _flag: #runtime_crate::tp_stub::tjs_uint32,
                    membername: *const #runtime_crate::tp_stub::tjs_char,
                    _hint: *mut #runtime_crate::tp_stub::tjs_uint32,
                    param: *const #runtime_crate::tp_stub::tTJSVariant,
                    objthis: *mut #runtime_crate::tp_stub::iTJSDispatch2,
                ) -> #runtime_crate::tp_stub::tjs_error {
                    use #runtime_crate::tp_stub::{TJS_E_FAIL, TJS_E_MEMBERNOTFOUND, TJS_E_NATIVECLASSCRASH};
                    if !membername.is_null() {
                        return TJS_E_MEMBERNOTFOUND;
                    }
                    if objthis.is_null() {
                        return TJS_E_NATIVECLASSCRASH;
                    }
                    if param.is_null() {
                        return TJS_E_FAIL;
                    }
                    (self.1)(param, objthis)
                }

                fn is_instance_of(
                    &mut self,
                    _flag: #runtime_crate::tp_stub::tjs_uint32,
                    membername: *const #runtime_crate::tp_stub::tjs_char,
                    _hint: *mut #runtime_crate::tp_stub::tjs_uint32,
                    classname: *const #runtime_crate::tp_stub::tjs_char,
                    _objthis: *mut #runtime_crate::tp_stub::iTJSDispatch2,
                ) -> #runtime_crate::tp_stub::tjs_error {
                    #runtime_crate::property_is_instance_of(membername, classname)
                }

                fn class_instance_info(
                    &mut self,
                    flag: #runtime_crate::tp_stub::tjs_uint32,
                    num: #runtime_crate::tp_stub::tjs_uint,
                    value: *mut #runtime_crate::tp_stub::tTJSVariant,
                ) -> #runtime_crate::tp_stub::tjs_error {
                    #runtime_crate::property_class_instance_info(flag, num, value)
                }
            }
        }
    };

    quote! {
        #emitted_input
        static mut #classid_name: i32 = -1;
        const _: () = {
            #method_dispatch_def
            #property_dispatch_def

            #(#class_method_fns)*
            #(#object_method_fns)*
            #(#object_prop_fns)*

            struct ObjectDispatch {
                inner: ::core::option::Option<::std::boxed::Box<#self_ty>>,
            }

            #[allow(unused_variables, unused_unsafe)]
            impl #runtime_crate::tp_stub::TJSDispatch for ObjectDispatch {
                #object_before_destruction

                fn func_call(
                    &mut self,
                    flag: #runtime_crate::tp_stub::tjs_uint32,
                    membername: *const #runtime_crate::tp_stub::tjs_char,
                    hint: *mut #runtime_crate::tp_stub::tjs_uint32,
                    result: *mut #runtime_crate::tp_stub::tTJSVariant,
                    numparams: #runtime_crate::tp_stub::tjs_int,
                    param: *mut *mut #runtime_crate::tp_stub::tTJSVariant,
                    objthis: *mut #runtime_crate::tp_stub::iTJSDispatch2,
                ) -> #runtime_crate::tp_stub::tjs_error {
                    use #runtime_crate::{tp_stub::*, *};
                    let objthis = unsafe { tTJSDispatch::<Self>::from_inner(self) };
                    if membername.is_null() {
                        return #object_func_null_fallback;
                    }
                    let member_slice = unsafe { c_wstr_to_slice(membername) };
                    #object_func_lookup
                }

                fn prop_get(
                    &mut self,
                    flag: #runtime_crate::tp_stub::tjs_uint32,
                    membername: *const #runtime_crate::tp_stub::tjs_char,
                    hint: *mut #runtime_crate::tp_stub::tjs_uint32,
                    result: *mut #runtime_crate::tp_stub::tTJSVariant,
                    objthis: *mut #runtime_crate::tp_stub::iTJSDispatch2,
                ) -> #runtime_crate::tp_stub::tjs_error {
                    use #runtime_crate::{tp_stub::*, *};
                    let objthis = unsafe { tTJSDispatch::<Self>::from_inner(self) };
                    if membername.is_null() {
                        return #object_prop_get_fallback;
                    }
                    let member_slice = unsafe { c_wstr_to_slice(membername) };
                    #object_prop_get_lookup
                }

                fn prop_set(
                    &mut self,
                    flag: #runtime_crate::tp_stub::tjs_uint32,
                    membername: *const #runtime_crate::tp_stub::tjs_char,
                    hint: *mut #runtime_crate::tp_stub::tjs_uint32,
                    param: *const #runtime_crate::tp_stub::tTJSVariant,
                    objthis: *mut #runtime_crate::tp_stub::iTJSDispatch2,
                ) -> #runtime_crate::tp_stub::tjs_error {
                    use #runtime_crate::{tp_stub::*, *};
                    let objthis = unsafe { tTJSDispatch::<Self>::from_inner(self) };
                    if membername.is_null() {
                        return #object_prop_set_fallback;
                    }
                    let member_slice = unsafe { c_wstr_to_slice(membername) };
                    #object_prop_set_lookup
                }

                #object_invalidate

                fn is_valid(
                    &mut self,
                    flag: #runtime_crate::tp_stub::tjs_uint32,
                    membername: *const #runtime_crate::tp_stub::tjs_char,
                    hint: *mut #runtime_crate::tp_stub::tjs_uint32,
                    objthis: *mut #runtime_crate::tp_stub::iTJSDispatch2,
                ) -> #runtime_crate::tp_stub::tjs_error {
                    use #runtime_crate::{tp_stub::*, *};
                    if membername.is_null() {
                        if self.inner.is_some() { TJS_S_TRUE } else { TJS_S_FALSE }
                    } else {
                        #object_is_valid_fallback
                    }
                }

                fn is_instance_of(
                    &mut self,
                    flag: #runtime_crate::tp_stub::tjs_uint32,
                    membername: *const #runtime_crate::tp_stub::tjs_char,
                    hint: *mut #runtime_crate::tp_stub::tjs_uint32,
                    classname: *const #runtime_crate::tp_stub::tjs_char,
                    objthis: *mut #runtime_crate::tp_stub::iTJSDispatch2,
                ) -> #runtime_crate::tp_stub::tjs_error {
                    use #runtime_crate::{tp_stub::*, *};
                    if membername.is_null() && !classname.is_null() {
                        if unsafe { c_wstr_to_slice(classname) } == tjs_ws!(#class_name) {
                            return TJS_S_TRUE;
                        }
                    }
                    #object_is_instance_of_fallback
                }

                fn class_instance_info(
                    &mut self,
                    flag: #runtime_crate::tp_stub::tjs_uint32,
                    num: #runtime_crate::tp_stub::tjs_uint,
                    value: *mut #runtime_crate::tp_stub::tTJSVariant,
                ) -> #runtime_crate::tp_stub::tjs_error {
                    use #runtime_crate::{tp_stub::*, *};
                    if flag == TJS_CII_GET as tjs_uint32 && num == 0 {
                        if let ::core::option::Option::Some(value) = unsafe { value.as_mut() } {
                            value.assign(tjs_w!(#class_name));
                            return TJS_S_OK;
                        }
                    }
                    #object_cii_fallback
                }

                fn native_instance_support(
                    &mut self,
                    flag: #runtime_crate::tp_stub::tjs_uint32,
                    classid: #runtime_crate::tp_stub::tjs_int32,
                    pointer: *mut *mut #runtime_crate::tp_stub::iTJSNativeInstance,
                ) -> #runtime_crate::tp_stub::tjs_error {
                    use #runtime_crate::{tp_stub::*, *};
                    if flag == TJS_NIS_GETINSTANCE as tjs_uint32 && classid == unsafe { #classid_name } {
                        if !pointer.is_null() {
                            unsafe { *pointer = self as *mut Self as *mut iTJSNativeInstance };
                        }
                        return TJS_S_OK;
                    }
                    #object_nis_fallback
                }

                #(#object_extra_methods)*
            }

            struct ClassDispatch {
                #(#static_member_fields)*
            }

            #[allow(unused_variables, unused_unsafe)]
            impl #runtime_crate::tp_stub::TJSDispatch for ClassDispatch {
                fn create_new(
                    &mut self,
                    flag: #runtime_crate::tp_stub::tjs_uint32,
                    membername: *const #runtime_crate::tp_stub::tjs_char,
                    hint: *mut #runtime_crate::tp_stub::tjs_uint32,
                    result: *mut *mut #runtime_crate::tp_stub::iTJSDispatch2,
                    numparams: #runtime_crate::tp_stub::tjs_int,
                    param: *mut *mut #runtime_crate::tp_stub::tTJSVariant,
                    objthis: *mut #runtime_crate::tp_stub::iTJSDispatch2,
                ) -> #runtime_crate::tp_stub::tjs_error {
                    use #runtime_crate::{tp_stub::*, *};
                    #class_create_new_body
                }

                fn func_call(
                    &mut self,
                    flag: #runtime_crate::tp_stub::tjs_uint32,
                    membername: *const #runtime_crate::tp_stub::tjs_char,
                    hint: *mut #runtime_crate::tp_stub::tjs_uint32,
                    result: *mut #runtime_crate::tp_stub::tTJSVariant,
                    numparams: #runtime_crate::tp_stub::tjs_int,
                    param: *mut *mut #runtime_crate::tp_stub::tTJSVariant,
                    objthis: *mut #runtime_crate::tp_stub::iTJSDispatch2,
                ) -> #runtime_crate::tp_stub::tjs_error {
                    use #runtime_crate::{tp_stub::*, *};
                    if membername.is_null() {
                        return #class_func_fallback;
                    }
                    let member_slice = unsafe { c_wstr_to_slice(membername) };
                    #class_func_lookup
                }

                fn prop_get(
                    &mut self,
                    flag: #runtime_crate::tp_stub::tjs_uint32,
                    membername: *const #runtime_crate::tp_stub::tjs_char,
                    hint: *mut #runtime_crate::tp_stub::tjs_uint32,
                    result: *mut #runtime_crate::tp_stub::tTJSVariant,
                    objthis: *mut #runtime_crate::tp_stub::iTJSDispatch2,
                ) -> #runtime_crate::tp_stub::tjs_error {
                    use #runtime_crate::{tp_stub::*, *};
                    if membername.is_null() {
                        return #class_prop_get_fallback;
                    }
                    let member_slice = unsafe { c_wstr_to_slice(membername) };
                    #class_prop_get_lookup
                }

                fn prop_set(
                    &mut self,
                    flag: #runtime_crate::tp_stub::tjs_uint32,
                    membername: *const #runtime_crate::tp_stub::tjs_char,
                    hint: *mut #runtime_crate::tp_stub::tjs_uint32,
                    param: *const #runtime_crate::tp_stub::tTJSVariant,
                    objthis: *mut #runtime_crate::tp_stub::iTJSDispatch2,
                ) -> #runtime_crate::tp_stub::tjs_error {
                    use #runtime_crate::{tp_stub::*, *};
                    if membername.is_null() {
                        return #class_prop_set_fallback;
                    }
                    let member_slice = unsafe { c_wstr_to_slice(membername) };
                    #class_prop_set_lookup
                }

                fn is_instance_of(
                    &mut self,
                    flag: #runtime_crate::tp_stub::tjs_uint32,
                    membername: *const #runtime_crate::tp_stub::tjs_char,
                    hint: *mut #runtime_crate::tp_stub::tjs_uint32,
                    classname: *const #runtime_crate::tp_stub::tjs_char,
                    objthis: *mut #runtime_crate::tp_stub::iTJSDispatch2,
                ) -> #runtime_crate::tp_stub::tjs_error {
                    use #runtime_crate::{tp_stub::*, *};
                    if membername.is_null() && !classname.is_null() {
                        let cls = unsafe { c_wstr_to_slice(classname) };
                        if cls == tjs_ws!("Class") || cls == tjs_ws!(#class_name) {
                            return TJS_S_TRUE;
                        }
                    }
                    #class_is_instance_of_fallback
                }

                fn class_instance_info(
                    &mut self,
                    flag: #runtime_crate::tp_stub::tjs_uint32,
                    num: #runtime_crate::tp_stub::tjs_uint,
                    value: *mut #runtime_crate::tp_stub::tTJSVariant,
                ) -> #runtime_crate::tp_stub::tjs_error {
                    use #runtime_crate::{tp_stub::*, *};
                    if flag == TJS_CII_GET as tjs_uint32 && num == 0 {
                        if let ::core::option::Option::Some(value) = unsafe { value.as_mut() } {
                            value.assign(tjs_w!("Class"));
                            return TJS_S_OK;
                        }
                    }
                    #class_cii_fallback
                }

                #(#class_extra_methods)*
            }

            impl #runtime_crate::Tjs2Class for #self_ty {
                fn create_native_class() -> (i32, *mut #runtime_crate::tp_stub::iTJSDispatch2) {
                    use #runtime_crate::{tp_stub::*, *};
                    let classid = unsafe { TJSRegisterNativeClass(tjs_w!(#class_name)) };
                    unsafe { #classid_name = classid };
                    let classobj = tTJSDispatch::new(ClassDispatch {
                        #(#static_member_inits)*
                    });
                    (classid, classobj)
                }

                fn create(obj: Self) -> *mut #runtime_crate::tp_stub::iTJSDispatch2 {
                    use #runtime_crate::tp_stub::tTJSDispatch;
                    tTJSDispatch::new(ObjectDispatch {
                        inner: ::core::option::Option::Some(::std::boxed::Box::new(obj)),
                    })
                }

                fn is_instance_of(obj: *mut #runtime_crate::tp_stub::iTJSDispatch2) -> bool {
                    use #runtime_crate::tp_stub::*;
                    if obj.is_null() {
                        return false;
                    }
                    let classid = unsafe { #classid_name };
                    if classid < 0 {
                        return false;
                    }
                    let mut _this: *mut iTJSNativeInstance = ::core::ptr::null_mut();
                    let hr = unsafe {
                        (*obj).native_instance_support(
                            TJS_NIS_GETINSTANCE as u32,
                            classid,
                            &mut _this,
                        )
                    };
                    TJS_SUCCEEDED(hr) && !_this.is_null()
                }

                fn is_instance_of2(obj: &#runtime_crate::tp_stub::tTJSVariant) -> bool {
                    if !obj.is_object() {
                        return false;
                    }
                    Self::is_instance_of(obj.as_object_no_add_ref())
                }

                fn get_ref(
                    obj: *mut #runtime_crate::tp_stub::iTJSDispatch2,
                ) -> impl ::core::ops::Deref<Target = Self> + ::core::ops::DerefMut {
                    use #runtime_crate::tp_stub::*;
                    if obj.is_null() {
                        panic!("iTJSDispatch2 pointer is null");
                    }
                    let classid = unsafe { #classid_name };
                    if classid < 0 {
                        panic!("Native class {} is not registered", #class_name);
                    }
                    let mut _this: *mut iTJSNativeInstance = ::core::ptr::null_mut();
                    let hr = unsafe {
                        (*obj).native_instance_support(
                            TJS_NIS_GETINSTANCE as u32,
                            classid,
                            &mut _this,
                        )
                    };
                    if TJS_FAILED(hr) || _this.is_null() {
                        panic!("Object is not an instance of {}", #class_name);
                    }
                    let self_ = unsafe { &mut *(_this as *mut ObjectDispatch) };
                    let inner = self_
                        .inner
                        .as_mut()
                        .expect("Native instance is not initialized")
                        .as_mut() as *mut #self_ty;
                    unsafe { #runtime_crate::TjsClassRef::new(obj, inner) }
                }

                fn get_ref2(
                    obj: &mut #runtime_crate::tp_stub::tTJSVariant,
                ) -> impl ::core::ops::Deref<Target = Self> + ::core::ops::DerefMut {
                    if !obj.is_object() {
                        panic!("tTJSVariant is not an object");
                    }
                    Self::get_ref(obj.as_object_no_add_ref())
                }
            }
        };
    }
}

#[proc_macro_attribute]
#[allow(non_snake_case)]
/// Expose an inherent Rust implementation as a TJS native class.
///
/// The macro implements [`krkrz_plugin_base::Tjs2Class`] for the target type.
/// Call `Type::create_native_class()` and register the returned dispatch object with
/// [`register_var`] to make the class available in the TJS global scope. It also provides
/// `Type::create(obj)`, `Type::is_instance_of(disp)`, `Type::is_instance_of2(var)`,
/// `Type::get_ref(disp)`, and `Type::get_ref2(var)` for creating, checking, and borrowing
/// native instances from Rust.
///
/// # Class attributes
///
/// Apply `#[tjs(...)]` to the `impl` block to customize the generated class:
///
/// - `class_name = "Name"` sets the native class name. The default is the Rust type name.
/// - `new = "Expression"` sets the TJS expression used by named constructors. The default is
///   `class_name`; this can be a dotted expression such as `"Temporal.Instant"`.
/// - `dispatch` implements the class and instance directly via
///   [`krkrz_plugin_base::tp_stub::TJSDispatch`] instead of krkrz's `TJSNativeClass` registration
///   helpers. Member lookups use `match` on `&[u16]` with [`tjs_ws!`] for small member sets and
///   a `HashMap` once the count reaches the threshold.
/// - `no_prop_get_method` (requires `#[tjs(dispatch)]`) disables returning method function objects
///   from normal `prop_get` on both the class and instance dispatch objects (while still returning
///   them when `TJS_IGNOREPROP` is set, e.g. `&obj.method`). Useful for map-like objects where
///   `obj.name` should fall through to `#[tjs(object_dispatch)] prop_get`.
///
/// # Constructors
///
/// A constructor is an associated function without a receiver that returns `Self` or
/// `Result<Self, E>`. The main constructor is selected in this order:
///
/// 1. A function marked `#[tjs(constructor)]`.
/// 2. A function named `new`.
/// 3. The first eligible associated function.
///
/// All other eligible associated functions are registered as static named constructors. Their
/// names can be changed with `rename` or `case`. `Option<T>` parameters are optional; omitted
/// arguments are passed as `None`.
///
/// # Members
///
/// By convention, methods with a receiver become instance methods and associated functions
/// without a receiver become static methods. Functions returning `Self` or `Result<Self, E>` are
/// treated as constructors instead of static methods.
///
/// A receiver method named `get_name` with no other arguments becomes a `name` property. A
/// matching `set_name(&mut self, value)` method becomes its setter. Use `#[tjs(method)]` to keep
/// a conventionally named getter or setter as a method, or `#[tjs(get_prop)]` to explicitly mark
/// a no-argument receiver method as a property getter.
///
/// # Function attributes
///
/// Apply `#[tjs(...)]` to individual functions to control member generation:
///
/// - `constructor` selects the main constructor.
/// - `skip` excludes the function from generated members.
/// - `static_method` explicitly exposes an eligible non-constructor associated function as a
///   static method.
/// - `static_member` evaluates a no-argument associated function once and exposes its
///   `tTJSVariant` result as a static property.
/// - `method` forces a receiver function to be generated as an instance method.
/// - `get_prop` explicitly exposes a no-argument receiver function as a property getter.
/// - `return_this` makes an instance method return the TJS object rather than its Rust return
///   value.
/// - `rename = "name"` sets the TJS member name.
/// - `case = camel` converts the Rust function name with `convert_case`. Supported cases are
///   `snake`, `constant`, `upper_snake`, `ada`, `kebab`, `cobol`, `upper_kebab`, `train`, `flat`,
///   `upper_flat`, `pascal`, `upper_camel`, `camel`, `lower`, `upper`, `title`, and `sentence`.
/// - `serde` deserializes parameters through `krkrz_plugin_base::de::from`. It requires the
///   crate's `serde` feature and may be placed on a function or on an individual parameter.
/// - `this` on a function parameter passes the raw `tjs_obj` (`*mut iTJSDispatch2`)
///   instead of reading a TJS call argument.
/// - `class_dispatch` (requires `#[tjs(dispatch)]`) routes a `TJSDispatch` method on the class
///   dispatch object to this associated function. For methods with default generated handling
///   (such as `prop_get`, `prop_set`, `func_call`, `create_new`, `is_instance_of`, and
///   `class_instance_info`), it is called after the default handling does not match.
/// - `object_dispatch` (requires `#[tjs(dispatch)]`) routes a `TJSDispatch` method on the
///   instance dispatch object to this method. For methods with default generated handling
///   (such as `prop_get`, `prop_set`, `func_call`, `invalidate`, `is_valid`, `is_instance_of`,
///   `class_instance_info`, and `native_instance_support`), it is called after the default
///   handling does not match.
///
/// Parameters use [`krkrz_plugin_base::TjsParam`] conversion unless `serde` is enabled. A
/// `Result<T, E>` returned from a constructor, method, property getter/setter, or static method is
/// unwrapped; an error is thrown to TJS via [`krkrz_plugin_base::throw_exception_message`].
///
/// An instance method named `invalidate` is called when the TJS native instance is invalidated.
/// It is not exported as a TJS member. The instance remains valid only until TJS calls its
/// invalidation hook.
///
/// # Example
///
/// ```ignore
/// use krkrz_plugin_base::{register_var, tjs, Tjs2Class, TjsParam};
///
/// struct Point {
///     x: i64,
///     y: i64,
/// }
///
/// #[Tjs2Class]
/// #[tjs(class_name = "Point")]
/// impl Point {
///     fn new(x: Option<i64>, y: Option<i64>) -> Self {
///         Self { x: x.unwrap_or_default(), y: y.unwrap_or_default() }
///     }
///
///     fn from_text(text: String) -> Result<Self, String> {
///         let (x, y) = text.split_once(',').ok_or("expected x,y")?;
///         Ok(Self { x: x.parse().map_err(|_| "invalid x")?, y: y.parse().map_err(|_| "invalid y")? })
///     }
///
///     fn get_x(&self) -> i64 { self.x }
///     fn set_x(&mut self, value: i64) { self.x = value; }
///
///     #[tjs(case = camel)]
///     fn translate_by(&mut self, dx: i64, dy: i64) {
///         self.x += dx;
///         self.y += dy;
///     }
///
///     #[tjs(static_method)]
///     fn dimensions() -> i64 { 2 }
/// }
///
/// let point_class = Point::create_native_class().1;
/// register_var!(case = camel, point_class);
/// ```
pub fn Tjs2Class(_attrs: TokenStream, input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as ItemImpl);
    let runtime_crate = runtime_crate();
    if let Err(error) = validate_serde_attrs(&input) {
        return error.into_compile_error().into();
    }
    let attrs = match GlobalTjsAttributes::parse(&input.attrs) {
        Ok(attrs) => attrs,
        Err(error) => return error.into_compile_error().into(),
    };
    let (class_dispatch_fns, object_dispatch_fns) =
        match collect_dispatch_fns(&input.items, attrs.dispatch) {
            Ok(fns) => fns,
            Err(error) => return error.into_compile_error().into(),
        };
    let class_name = attrs.class_name.clone().unwrap_or_else(|| {
        LitStr::new(
            &get_class_name(&input.self_ty).unwrap(),
            input.self_ty.span(),
        )
    });
    let new = attrs.new.clone().unwrap_or_else(|| class_name.clone());
    let self_ty = input.self_ty.clone();
    let classid_name = Ident::new(
        &format!(
            "CID_{}",
            ccase!(constant, &class_name.value()).replace('.', "_")
        ),
        class_name.span(),
    );
    if attrs.no_prop_get_method && !attrs.dispatch {
        return Error::new(
            input.self_ty.span(),
            "`#[tjs(no_prop_get_method)]` requires `#[tjs(dispatch)]` on the impl block",
        )
        .into_compile_error()
        .into();
    }
    if attrs.dispatch {
        let mut emitted_input = input.clone();
        for item in &mut emitted_input.items {
            if let ImplItem::Fn(function) = item {
                for arg in &mut function.sig.inputs {
                    if let FnArg::Typed(arg) = arg {
                        arg.attrs.retain(|attr| !attr.path().is_ident("tjs"));
                    }
                }
            }
        }
        return gen_dispatch_tjs2_class(
            &input,
            &emitted_input,
            &runtime_crate,
            &class_name,
            &classid_name,
            attrs.no_prop_get_method,
            &class_dispatch_fns,
            &object_dispatch_fns,
        )
        .into();
    }
    let constructor = find_constructor(&input.items, &self_ty);
    let mut main_constructor = if let Some(constructor) = constructor {
        gen_constructor(constructor, &self_ty)
    } else {
        quote! {
            Err(TJS_E_INVALIDPARAM)
        }
    };
    let classname_prefix = LitStr::new(
        &format!("pointer.{}:", class_name.value()),
        class_name.span(),
    );
    let len = classname_prefix.value().len();
    main_constructor = quote! {
        if numparams == 1 {
            if !param.is_null() {
                let p = unsafe { *param };
                if !p.is_null() {
                    let p = unsafe { &mut *p };
                    if p.is_string() {
                        if let Ok(s) = String::to_param(p) {
                            if s.starts_with(#classname_prefix) {
                                let s = &s[#len..];
                                if let Ok(pos) = s.parse::<usize>() {
                                    let pointer = (std::ptr::null_mut() as *mut #self_ty).with_addr(pos);
                                    let p = unsafe { Box::from_raw(pointer) };
                                    return Ok(p);
                                }
                            }
                        }
                    }
                }
            }
        }
        #main_constructor
    };
    let constructors = if let Some(main) = constructor {
        let constructors: Vec<_> = find_constructors(&input.items, main, &self_ty).iter().map(|s| {
            let g = gen_constructor(s, &self_ty);
            let mut bident = s.sig.ident.clone();
            let attrs = FnTjsAttributes::parse(&s.attrs).unwrap();
            if let Some(n) = attrs.rename {
                bident = Ident::new(&n.value(), n.span());
            } else if let Some(case) = attrs.case {
                bident = Ident::new(&bident.to_string().to_case(case), bident.span());
            }
            let ident = Ident::new(&format!("ncm_{}", s.sig.ident.to_string()), s.sig.ident.span());
            let fnn = LitStr::new(&bident.to_string(), bident.span());
            quote! {
                unsafe extern "C-unwind" fn #ident(
                    result: *mut tTJSVariant,
                    numparams: tjs_int,
                    param: *mut *mut tTJSVariant,
                    tjs_obj: *mut iTJSDispatch2,
                ) -> tjs_error {
                    fn inner(
                        numparams: tjs_int,
                        param: *mut *mut tTJSVariant,
                        tjs_obj: *mut iTJSDispatch2,
                    ) -> Result<Box<#self_ty>, i32> {
                        #g
                    }
                    match inner(numparams, param, tjs_obj) {
                        Ok(data) => {
                            if !result.is_null() {
                                let p = Box::into_raw(data);
                                let arg = ttstr::from(&format!("return new {}(\"{}{}\");", #new, #classname_prefix, p.addr()));
                                unsafe {
                                    TVPExecuteScript(&arg, result);
                                }
                            }
                            TJS_S_OK
                        }
                        Err(e) => e,
                    }
                }
                let fname = tjs_w!(#fnn);
                unsafe {
                    TJSNativeClassRegisterNCM(
                        classobj,
                        fname,
                        TJSCreateNativeClassConstructor(Some(#ident)) as *mut _,
                        name,
                        tTJSNativeInstanceType_nitMethod,
                        TJS_STATICMEMBER,
                    );
                }
            }
        }).collect();
        quote! {
            #(#constructors)*
        }
    } else {
        quote! {}
    };
    let invalidate = input
        .items
        .iter()
        .filter_map(|s| match s {
            ImplItem::Fn(s) => {
                if s.sig.ident == "invalidate" {
                    let attr = FnTjsAttributes::parse(&s.attrs).unwrap();
                    if attr.skip {
                        return None;
                    }
                    Some(quote! { s.invalidate() })
                } else {
                    None
                }
            }
            _ => None,
        })
        .next()
        .unwrap_or_default();
    let static_member_streams: Vec<_> = input
        .items
        .iter()
        .filter_map(|s| match s {
            ImplItem::Fn(s) => {
                let attrs = FnTjsAttributes::parse(&s.attrs).unwrap();
                if !attrs.static_member {
                    return None;
                }
                let ident = s.sig.ident.clone();
                let mut fnn = LitStr::new(&ident.to_string(), ident.span());
                if let Some(n) = attrs.rename {
                    fnn = n;
                } else if let Some(case) = attrs.case {
                    fnn = LitStr::new(&fnn.value().to_case(case), fnn.span());
                }
                Some(quote! {
                    let fname = tjs_w!(#fnn);
                    let val = #self_ty::#ident();
                    unsafe { (*(classobj as *mut iTJSDispatch2)).prop_set(
                        TJS_MEMBERENSURE as u32,
                        fname,
                        std::ptr::null_mut(),
                        &val,
                        classobj as *mut iTJSDispatch2,
                    ) };
                })
            }
            _ => None,
        })
        .collect();
    let methods_streams: Vec<_> = find_methods(&input.items, &self_ty)
        .into_iter()
        .map(|s| {
            let attrs = FnTjsAttributes::parse(&s.attrs).unwrap();
            let mut bident = Ident::new(&s.sig.ident.to_string(), s.sig.ident.span());
            let ident = Ident::new(
                &format!("ncm_{}", s.sig.ident.to_string()),
                s.sig.ident.span(),
            );
            if let Some(n) = attrs.rename {
                bident = Ident::new(&n.value(), n.span());
            } else if let Some(case) = attrs.case {
                bident = Ident::new(&bident.to_string().to_case(case), bident.span());
            }
            let fnn = LitStr::new(&bident.to_string(), bident.span());
            let oident = s.sig.ident.clone();
            let is_result = match &s.sig.output {
                ReturnType::Default => false,
                ReturnType::Type(_, ty) => is_result_type(&ty),
            };
            let result = if is_result {
                quote!(
                    let re = match re {
                        Ok(re) => re,
                        Err(e) => {
                            throw_exception_message!("Failed to call method from object: {}", e);
                        }
                    };
                )
            } else {
                quote!()
            };
            let return_stream = if attrs.return_this {
                quote!((*result).assign(tjs_obj);)
            } else {
                gen_assign_result(&s.sig.output)
            };
            let function_serde = attrs.serde;
            let typed_args = s.sig.inputs.iter().skip(1).map(|arg| match arg {
                FnArg::Receiver(_) => panic!("params can not have a self argument."),
                FnArg::Typed(t) => t,
            });
            let (min_args, streams, args) = gen_fn_params(typed_args, function_serde);
            quote! {
                unsafe extern "C-unwind" fn #ident(
                    result: *mut tTJSVariant,
                    numparams: tjs_int,
                    param: *mut *mut tTJSVariant,
                    tjs_obj: *mut iTJSDispatch2,
                ) -> tjs_error {
                    if tjs_obj.is_null() {
                        return TJS_E_NATIVECLASSCRASH;
                    }
                    let mut _this: *mut iTJSNativeInstance = std::ptr::null_mut();
                    let hr =
                        unsafe { (*tjs_obj).native_instance_support(0x00000002, #classid_name, &mut _this) };
                    if TJS_FAILED(hr) {
                        return TJS_E_NATIVECLASSCRASH;
                    }
                    if _this.is_null() {
                        return TJS_E_NATIVECLASSCRASH;
                    }
                    let self_ = unsafe { &mut *(_this as *mut NativeInstatce) };
                    if numparams < (#min_args as tjs_int) {
                        return TJS_E_BADPARAMCOUNT;
                    }
                    if numparams > 0 && param.is_null() {
                        throw_null_access();
                    }
                    #(#streams)*
                    let re = match self_.inner.as_mut() {
                        Some(s) => {
                            s.#oident(#(#args)*)
                        }
                        None => {
                            throw_exception_message!("Data is invalidated.");
                        }
                    };
                    #result
                    if !result.is_null() {
                        unsafe { #return_stream }
                    }
                    TJS_S_OK
                }
                let fname = tjs_w!(#fnn);
                unsafe {
                    TJSNativeClassRegisterNCM(
                        classobj,
                        fname,
                        TJSCreateNativeClassMethod(Some(#ident)) as *mut _,
                        name,
                        tTJSNativeInstanceType_nitMethod,
                        0,
                    );
                }
            }
        })
        .collect();
    let static_method_streams: Vec<_> = input
        .items
        .iter()
        .filter_map(|item| match item {
            ImplItem::Fn(s) => {
                let attrs = FnTjsAttributes::parse(&s.attrs).unwrap();
                let is_explicit = attrs.static_method;
                let is_auto = !is_explicit
                    && !attrs.skip
                    && !attrs.static_member
                    && !attrs.constructor
                    && !attrs.get_prop
                    && !attrs.method
                    && !s
                        .sig
                        .inputs
                        .iter()
                        .any(|arg| matches!(arg, FnArg::Receiver(_)))
                    && !returns_self_or_result_self(&s.sig.output, &self_ty);
                if !is_explicit && !is_auto {
                    return None;
                }
                let mut bident = Ident::new(&s.sig.ident.to_string(), s.sig.ident.span());
                let ident = Ident::new(
                    &format!("ncm_{}", s.sig.ident.to_string()),
                    s.sig.ident.span(),
                );
                if let Some(n) = attrs.rename {
                    bident = Ident::new(&n.value(), n.span());
                } else if let Some(case) = attrs.case {
                    bident = Ident::new(&bident.to_string().to_case(case), bident.span());
                }
                let fnn = LitStr::new(&bident.to_string(), bident.span());
                let oident = s.sig.ident.clone();
                let is_result = match &s.sig.output {
                    ReturnType::Default => false,
                    ReturnType::Type(_, ty) => is_result_type(ty),
                };
                let result = if is_result {
                    quote!(
                        let re = match re {
                            Ok(re) => re,
                            Err(e) => {
                                throw_exception_message!("Failed to call static method: {}", e);
                            }
                        };
                    )
                } else {
                    quote!()
                };
                let return_stream = gen_assign_result(&s.sig.output);
                let function_serde = attrs.serde;
                let typed_args = s.sig.inputs.iter().map(|arg| match arg {
                    FnArg::Typed(t) => t,
                    FnArg::Receiver(_) => panic!("static_method can not have a self argument."),
                });
                let (min_args, streams, args) = gen_fn_params(typed_args, function_serde);
                Some(quote! {
                    unsafe extern "C-unwind" fn #ident(
                        result: *mut tTJSVariant,
                        numparams: tjs_int,
                        param: *mut *mut tTJSVariant,
                        tjs_obj: *mut iTJSDispatch2,
                    ) -> tjs_error {
                        if numparams < (#min_args as tjs_int) {
                            return TJS_E_BADPARAMCOUNT;
                        }
                        if numparams > 0 && param.is_null() {
                            throw_null_access();
                        }
                        #(#streams)*
                        let re = #self_ty::#oident(#(#args)*);
                        #result
                        if !result.is_null() {
                            unsafe { #return_stream }
                        }
                        TJS_S_OK
                    }
                    let fname = tjs_w!(#fnn);
                    unsafe {
                        TJSNativeClassRegisterNCM(
                            classobj,
                            fname,
                            TJSCreateNativeClassMethod(Some(#ident)) as *mut _,
                            name,
                            tTJSNativeInstanceType_nitMethod,
                            TJS_STATICMEMBER,
                        );
                    }
                })
            }
            _ => None,
        })
        .collect();
    let prop_streams: Vec<_> = find_get_prop_func(&input.items, &self_ty).into_iter().map(|s| {
        let attrs = FnTjsAttributes::parse(&s.attrs).unwrap();
        let mut bident = Ident::new(s.sig.ident.to_string().trim_start_matches("get_"), s.sig.ident.span());
        let ident = Ident::new(&format!("ncm_{}", s.sig.ident.to_string()), s.sig.ident.span());
        if let Some(n) = attrs.rename {
            bident = Ident::new(&n.value(), n.span());
        } else if let Some(case) = attrs.case {
            bident = Ident::new(&bident.to_string().to_case(case), bident.span());
        }
        let fnn = LitStr::new(&bident.to_string(), bident.span());
        let oident = s.sig.ident.clone();
        let output_type = match &s.sig.output {
            ReturnType::Default => panic!("get_prop mut return something."),
            ReturnType::Type(_, ty) => ty,
        };
        let result = if is_result_type(&output_type) {
            quote!(
                let re = match re {
                    Ok(re) => re,
                    Err(e) => {
                        throw_exception_message!("Failed to get prop from object: {}", e);
                    }
                };
            )
        } else {
            quote!()
        };
        let return_stream = gen_assign_result(&s.sig.output);
        let getter_args: Vec<_> = s
            .sig
            .inputs
            .iter()
            .skip(1)
            .map(|arg| match arg {
                FnArg::Typed(t) if arg_is_this(&t.attrs).unwrap() => quote!(tjs_obj,),
                _ => panic!("get_prop can only have self and #[tjs(this)] parameters"),
            })
            .collect();
        let getter_stream = quote! {
            unsafe extern "C-unwind" fn #ident(
                result: *mut tTJSVariant,
                tjs_obj: *mut iTJSDispatch2,
            ) -> tjs_error {
                if tjs_obj.is_null() {
                    return TJS_E_NATIVECLASSCRASH;
                }
                let mut _this: *mut iTJSNativeInstance = std::ptr::null_mut();
                let hr =
                    unsafe { (*tjs_obj).native_instance_support(0x00000002, #classid_name, &mut _this) };
                if TJS_FAILED(hr) {
                    return TJS_E_NATIVECLASSCRASH;
                }
                if _this.is_null() {
                    return TJS_E_NATIVECLASSCRASH;
                }
                let self_ = unsafe { &mut *(_this as *mut NativeInstatce) };
                let re = match self_.inner.as_mut() {
                    Some(s) => {
                        s.#oident(#(#getter_args)*)
                    }
                    None => {
                        throw_exception_message!("Data is invalidated.");
                    }
                };
                #result
                if !result.is_null() {
                    unsafe { #return_stream }
                }
                TJS_S_OK
            }
        };
        let (set_ident, set_prop_stream) = if let Some(setter_fn) = find_setter_for_getter(&input.items, &s.sig.ident.to_string()) {
            let name_str = s.sig.ident.to_string();
            let prop_name = name_str.strip_prefix("get_").unwrap_or(&name_str);
            let set_ident = Ident::new(&format!("ncm_set_{}", prop_name), setter_fn.sig.ident.span());
            let value_arg = setter_fn
                .sig
                .inputs
                .iter()
                .skip(1)
                .find_map(|arg| match arg {
                    FnArg::Typed(t) if !arg_is_this(&t.attrs).unwrap() => Some(t),
                    _ => None,
                })
                .expect("Setter must have a value parameter");
            let value_name = match value_arg.pat.as_ref() {
                syn::Pat::Ident(idt) => idt.ident.clone(),
                _ => panic!("Unsupported parameter pattern in setter"),
            };
            let setter_args: Vec<_> = setter_fn
                .sig
                .inputs
                .iter()
                .skip(1)
                .map(|arg| match arg {
                    FnArg::Typed(t) if arg_is_this(&t.attrs).unwrap() => quote!(tjs_obj,),
                    FnArg::Typed(_) => quote!(#value_name,),
                    FnArg::Receiver(_) => panic!("Setter can not have multiple self arguments"),
                })
                .collect();
            let soident = setter_fn.sig.ident.clone();
            let setter_output_type = &setter_fn.sig.output;
            let setter_is_result = match setter_output_type {
                ReturnType::Default => false,
                ReturnType::Type(_, ty) => is_result_type(ty),
            };
            let (setter_invoke, setter_check) = if setter_is_result {
                let invoke = quote! {
                    let re = match self_.inner.as_mut() {
                        Some(s) => {
                            s.#soident(#(#setter_args)*)
                        }
                        None => {
                            throw_exception_message!("Data is invalidated.");
                        }
                    };
                };
                let check = quote! {
                    match re {
                        Ok(_) => {},
                        Err(e) => {
                            throw_exception_message!("Failed to set prop on object: {}", e);
                        }
                    };
                };
                (invoke, check)
            } else {
                let invoke = quote! {
                    match self_.inner.as_mut() {
                        Some(s) => {
                            s.#soident(#(#setter_args)*);
                        }
                        None => {
                            throw_exception_message!("Data is invalidated.");
                        }
                    };
                };
                (invoke, quote!())
            };
            let setter_stream = quote! {
                unsafe extern "C-unwind" fn #set_ident(
                    param: *const tTJSVariant,
                    tjs_obj: *mut iTJSDispatch2,
                ) -> tjs_error {
                    if tjs_obj.is_null() {
                        return TJS_E_NATIVECLASSCRASH;
                    }
                    let mut _this: *mut iTJSNativeInstance = std::ptr::null_mut();
                    let hr =
                        unsafe { (*tjs_obj).native_instance_support(0x00000002, #classid_name, &mut _this) };
                    if TJS_FAILED(hr) {
                        return TJS_E_NATIVECLASSCRASH;
                    }
                    if _this.is_null() {
                        return TJS_E_NATIVECLASSCRASH;
                    }
                    let self_ = unsafe { &mut *(_this as *mut NativeInstatce) };
                    if param.is_null() {
                        return TJS_E_BADPARAMCOUNT;
                    }
                    let p = unsafe { &mut *(param as *mut tTJSVariant) };
                    let #value_name = match TjsParam::to_param(p) {
                        Ok(t) => t,
                        Err(e) => {
                            throw_exception_message!("Failed to convert param: {}", e);
                        }
                    };
                    #setter_invoke
                    #setter_check
                    TJS_S_OK
                }
            };
            (set_ident, setter_stream)
        } else {
            let name_str = s.sig.ident.to_string();
            let prop_name = name_str.strip_prefix("get_").unwrap_or(&name_str);
            let set_ident = Ident::new(&format!("ncm_set_{}", prop_name), s.sig.ident.span());
            let stream = quote! {
                unsafe extern "C-unwind" fn #set_ident(
                    param: *const tTJSVariant,
                    tjs_obj: *mut iTJSDispatch2,
                ) -> tjs_error {
                    TJS_E_ACCESSDENYED
                }
            };
            (set_ident, stream)
        };
        quote! {
            #getter_stream
            #set_prop_stream
            let fname = tjs_w!(#fnn);
            unsafe {
                TJSNativeClassRegisterNCM(
                    classobj,
                    fname,
                    TJSCreateNativeClassProperty(Some(#ident), Some(#set_ident)) as *mut _,
                    name,
                    tTJSNativeInstanceType_nitProperty,
                    0,
                );
            }
        }
    }).collect();
    let mut emitted_input = input.clone();
    for item in &mut emitted_input.items {
        if let ImplItem::Fn(function) = item {
            for arg in &mut function.sig.inputs {
                if let FnArg::Typed(arg) = arg {
                    arg.attrs.retain(|attr| !attr.path().is_ident("tjs"));
                }
            }
        }
    }
    let stream = quote! {
        #emitted_input
        static mut #classid_name: i32 = -1;
        const _: () = {
            #[repr(C)]
            struct NativeInstatce {
                base: #runtime_crate::tp_stub::iTJSNativeInstance,
                inner: Option<Box<#self_ty>>,
            }
            impl NativeInstatce {
                unsafe extern "C-unwind" fn new() -> *mut #runtime_crate::tp_stub::iTJSNativeInstance {
                    use #runtime_crate::{tp_stub::*, *};
                    static VTABLE: iTJSNativeInstance__bindgen_vtable = iTJSNativeInstance__bindgen_vtable {
                        iTJSNativeInstance_Construct: NativeInstatce::construct,
                        iTJSNativeInstance_Invalidate: NativeInstatce::invalidate,
                        iTJSNativeInstance_Destruct: NativeInstatce::destruct,
                    };
                    let boxed = Box::new(Self {
                        base: iTJSNativeInstance { vtable_: &VTABLE },
                        inner: None,
                    });
                    Box::into_raw(boxed) as *mut iTJSNativeInstance
                }
                fn constructor(
                    numparams: #runtime_crate::tp_stub::tjs_int,
                    param: *mut *mut #runtime_crate::tp_stub::tTJSVariant,
                    tjs_obj: *mut #runtime_crate::tp_stub::iTJSDispatch2,
                ) -> Result<Box<#self_ty>, i32> {
                    use #runtime_crate::{tp_stub::*, *};
                    #main_constructor
                }
                unsafe extern "C-unwind" fn construct(
                    this: *mut #runtime_crate::tp_stub::iTJSNativeInstance,
                    numparams: #runtime_crate::tp_stub::tjs_int,
                    param: *mut *mut #runtime_crate::tp_stub::tTJSVariant,
                    tjs_obj: *mut #runtime_crate::tp_stub::iTJSDispatch2,
                ) -> #runtime_crate::tp_stub::tjs_error {
                    use #runtime_crate::{tp_stub::*, *};
                    unsafe { TVPPluginGlobalRefCount += 1 };
                    let self_ = unsafe { &mut *(this as *mut NativeInstatce) };
                    let hr = match Self::constructor(numparams, param, tjs_obj) {
                        Ok(data) => {
                            self_.inner = Some(data);
                            0
                        }
                        Err(err) => {
                            err
                        }
                    };
                    if TJS_FAILED(hr) {
                        // Workround fix leak when error returned from construct
                        unsafe { Self::destruct(this) };
                    }
                    hr
                }
                unsafe extern "C-unwind" fn invalidate(this: *mut #runtime_crate::tp_stub::iTJSNativeInstance) {
                    let self_ = unsafe { &mut *(this as *mut NativeInstatce) };
                    if let Some(s) = self_.inner.as_mut() {
                        #invalidate
                    }
                    self_.inner.take();
                }
                unsafe extern "C-unwind" fn destruct(this: *mut #runtime_crate::tp_stub::iTJSNativeInstance) {
                    use #runtime_crate::tp_stub::*;
                    let _box = unsafe { Box::from_raw(this as *mut NativeInstatce) };
                    unsafe { TVPPluginGlobalRefCount -= 1 };
                }
            }
            impl #runtime_crate::Tjs2Class for #self_ty {
                fn create_native_class() -> (i32, *mut #runtime_crate::tp_stub::iTJSDispatch2) {
                    use #runtime_crate::{tp_stub::*, *};
                    let classname = ttstr::from(#class_name);
                    let classobj =
                        unsafe { TJSCreateNativeClassForPlugin(&classname as *const _, Some(NativeInstatce::new)) }
                            as *mut tTJSNativeClass;
                    let name = classname.c_str();
                    let classid = unsafe { TJSRegisterNativeClass(name) };
                    unsafe { #classid_name = classid };
                    unsafe { TJSNativeClassSetClassID(classobj, classid); }
                    unsafe extern "C-unwind" fn ncm_construct(
                        _result: *mut tTJSVariant,
                        numparams: tjs_int,
                        param: *mut *mut tTJSVariant,
                        tjs_obj: *mut iTJSDispatch2,
                    ) -> tjs_error {
                        let mut _this: *mut iTJSNativeInstance = std::ptr::null_mut();
                        let hr =
                            unsafe { (*tjs_obj).native_instance_support(0x00000002, #classid_name, &mut _this) };
                        if TJS_FAILED(hr) {
                            return TJS_E_NATIVECLASSCRASH;
                        }
                        if _this.is_null() {
                            return TJS_E_NATIVECLASSCRASH;
                        }
                        unsafe { (*_this).construct(numparams, param, tjs_obj) }
                    }
                    unsafe extern "C-unwind" fn ncm_finalize(
                        _result: *mut tTJSVariant,
                        _numparams: tjs_int,
                        _param: *mut *mut tTJSVariant,
                        _tjs_obj: *mut iTJSDispatch2,
                    ) -> tjs_error {
                        TJS_S_OK
                    }
                    let fname = tjs_w!("finalize");
                    unsafe {
                        TJSNativeClassRegisterNCM(
                            classobj,
                            fname,
                            TJSCreateNativeClassMethod(Some(ncm_finalize)) as *mut _,
                            name,
                            tTJSNativeInstanceType_nitMethod,
                            0,
                        );
                        TJSNativeClassRegisterNCM(
                            classobj,
                            name,
                            TJSCreateNativeClassConstructor(Some(ncm_construct)) as *mut _,
                            name,
                            tTJSNativeInstanceType_nitMethod,
                            0,
                        );
                    }
                    #constructors
                    #(#static_member_streams)*
                    #(#methods_streams)*
                    #(#static_method_streams)*
                    #(#prop_streams)*
                    (classid, classobj as *mut iTJSDispatch2)
                }

                fn create(obj: Self) -> *mut #runtime_crate::tp_stub::iTJSDispatch2 {
                    use #runtime_crate::{tp_stub::*, *};
                    let p = Box::into_raw(Box::new(obj));
                    let arg = ttstr::from(&format!(
                        "return new {}(\"{}{}\");",
                        #new,
                        #classname_prefix,
                        p.addr()
                    ));
                    let mut result = tTJSVariant::new();
                    unsafe {
                        TVPExecuteScript(&arg, &mut result);
                    }
                    result.as_object()
                }

                fn is_instance_of(obj: *mut #runtime_crate::tp_stub::iTJSDispatch2) -> bool {
                    use #runtime_crate::{tp_stub::*, *};
                    if obj.is_null() {
                        return false;
                    }
                    let classid = unsafe { #classid_name };
                    if classid < 0 {
                        return false;
                    }
                    let mut _this: *mut iTJSNativeInstance = std::ptr::null_mut();
                    let hr = unsafe {
                        (*obj).native_instance_support(
                            TJS_NIS_GETINSTANCE as u32,
                            classid,
                            &mut _this,
                        )
                    };
                    TJS_SUCCEEDED(hr) && !_this.is_null()
                }

                fn is_instance_of2(obj: &#runtime_crate::tp_stub::tTJSVariant) -> bool {
                    if !obj.is_object() {
                        return false;
                    }
                    Self::is_instance_of(obj.as_object_no_add_ref())
                }

                fn get_ref(
                    obj: *mut #runtime_crate::tp_stub::iTJSDispatch2,
                ) -> impl std::ops::Deref<Target = Self> + std::ops::DerefMut {
                    use #runtime_crate::{tp_stub::*, *};
                    if obj.is_null() {
                        panic!("iTJSDispatch2 pointer is null");
                    }
                    let classid = unsafe { #classid_name };
                    if classid < 0 {
                        panic!("Native class {} is not registered", #class_name);
                    }
                    let mut _this: *mut iTJSNativeInstance = std::ptr::null_mut();
                    let hr = unsafe {
                        (*obj).native_instance_support(
                            TJS_NIS_GETINSTANCE as u32,
                            classid,
                            &mut _this,
                        )
                    };
                    if TJS_FAILED(hr) || _this.is_null() {
                        panic!("Object is not an instance of {}", #class_name);
                    }
                    let self_ = unsafe { &mut *(_this as *mut NativeInstatce) };
                    let inner = self_
                        .inner
                        .as_mut()
                        .expect("Native instance is not initialized")
                        .as_mut() as *mut #self_ty;
                    unsafe { #runtime_crate::TjsClassRef::new(obj, inner) }
                }

                fn get_ref2(
                    obj: &mut #runtime_crate::tp_stub::tTJSVariant,
                ) -> impl std::ops::Deref<Target = Self> + std::ops::DerefMut {
                    if !obj.is_object() {
                        panic!("tTJSVariant is not an object");
                    }
                    Self::get_ref(obj.as_object_no_add_ref())
                }
            }
        };
    };
    stream.into()
}

#[proc_macro_attribute]
/// Expose a free Rust function as a TJS dispatch object.
///
/// The generated `create_<function>` function returns an
/// [`iTJSDispatch2`](krkrz_plugin_base::tp_stub::iTJSDispatch2) pointer which can be
/// registered with [`register_var`](krkrz_plugin_base::register_var). Function and
/// parameter options are written in `#[tjs(...)]`; `#[tjs(serde)]` uses the same
/// deserialization path as [`Tjs2Class`](krkrz_plugin_base::Tjs2Class).
///
/// ```ignore
/// use krkrz_plugin_base::{register_var, tjs, tjs2_function};
///
/// #[tjs2_function]
/// #[tjs(serde)]
/// fn add(left: i64, right: Option<i64>) -> i64 {
///     left + right.unwrap_or_default()
/// }
///
/// let add = create_add();
/// register_var!(add);
/// ```
pub fn tjs2_function(attrs: TokenStream, input: TokenStream) -> TokenStream {
    if !attrs.is_empty() {
        return Error::new(
            proc_macro2::Span::call_site(),
            "`tjs2_function` does not accept arguments; use `#[tjs(...)]`",
        )
        .into_compile_error()
        .into();
    }

    let input = parse_macro_input!(input as ItemFn);
    let runtime_crate = runtime_crate();
    if let Err(error) = validate_serde_attrs_fn(&input) {
        return error.into_compile_error().into();
    }
    let tjs_attrs = match FnTjsAttributes::parse(&input.attrs) {
        Ok(attrs) => attrs,
        Err(error) => return error.into_compile_error().into(),
    };

    let function_name = input.sig.ident.clone();
    let create_name = Ident::new(&format!("create_{}", function_name), function_name.span());
    let function_serde = tjs_attrs.serde;

    let mut min_args = 0;
    let mut param_idx = 0;
    let mut param_streams = Vec::new();
    let mut call_args = Vec::new();
    for arg in input.sig.inputs.iter() {
        let FnArg::Typed(arg) = arg else {
            return Error::new(arg.span(), "a TJS function can not have a receiver")
                .into_compile_error()
                .into();
        };
        if !matches!(arg.pat.as_ref(), syn::Pat::Ident(_)) {
            return Error::new(
                arg.pat.span(),
                "TJS function parameters must use identifier patterns",
            )
            .into_compile_error()
            .into();
        }
        let is_this = match arg_is_this(&arg.attrs) {
            Ok(is_this) => is_this,
            Err(error) => return error.into_compile_error().into(),
        };
        if is_this {
            call_args.push(quote!(objthis,));
        } else {
            if !is_option_type(&arg.ty) {
                min_args = param_idx + 1;
            }
            param_streams.push(gen_param_stream(arg, param_idx, function_serde));
            param_idx += 1;
            let syn::Pat::Ident(pattern) = arg.pat.as_ref() else {
                unreachable!("parameter patterns were validated above");
            };
            let name = pattern.ident.clone();
            call_args.push(quote!(#name,));
        }
    }

    let call_result = match &input.sig.output {
        ReturnType::Default => quote! {},
        ReturnType::Type(_, output) if is_result_type(output) => quote! {
            let re = match re {
                Ok(re) => re,
                Err(e) => {
                    throw_exception_message!("Failed to call function: {}", e);
                }
            };
        },
        ReturnType::Type(_, _) => quote! {},
    };
    let return_stream = if tjs_attrs.return_this {
        quote!((*result).assign(objthis);)
    } else {
        quote!((*result).assign(re);)
    };
    let function_call = if input.sig.unsafety.is_some() {
        quote!(unsafe { #function_name(#(#call_args)*) })
    } else {
        quote!(#function_name(#(#call_args)*))
    };

    // `#[tjs]` is consumed by this macro. Removing it from the emitted function
    // also removes parameter attributes which would otherwise be expanded again.
    let mut emitted_input = input.clone();
    emitted_input
        .attrs
        .retain(|attr| !attr.path().is_ident("tjs"));
    for arg in &mut emitted_input.sig.inputs {
        if let FnArg::Typed(arg) = arg {
            arg.attrs.retain(|attr| !attr.path().is_ident("tjs"));
        }
    }
    let visibility = input.vis.clone();

    let stream = quote! {
        #emitted_input

        #visibility fn #create_name() -> *mut #runtime_crate::tp_stub::iTJSDispatch2 {
            use #runtime_crate::{tp_stub::*, *};

            struct Wrapper {}

            impl TJSDispatch for Wrapper {
                fn func_call(
                    &mut self,
                    _flag: tjs_uint32,
                    membername: *const tjs_char,
                    _hint: *mut tjs_uint32,
                    result: *mut tTJSVariant,
                    numparams: tjs_int,
                    param: *mut *mut tTJSVariant,
                    objthis: *mut iTJSDispatch2,
                ) -> tjs_error {
                    if !membername.is_null() {
                        return TJS_E_MEMBERNOTFOUND;
                    }
                    if numparams < (#min_args as tjs_int) {
                        return TJS_E_BADPARAMCOUNT;
                    }
                    if numparams > 0 && param.is_null() {
                        throw_null_access();
                    }
                    #(#param_streams)*
                    let re = #function_call;
                    #call_result
                    if !result.is_null() {
                        unsafe { #return_stream }
                    }
                    TJS_S_OK
                }
                fn is_instance_of(
                    &mut self,
                    _flag: tjs_uint32,
                    membername: *const tjs_char,
                    _hint: *mut tjs_uint32,
                    classname: *const tjs_char,
                    _objthis: *mut iTJSDispatch2,
                ) -> tjs_error {
                    function_is_instance_of(membername, classname)
                }
                fn class_instance_info(
                    &mut self,
                    flag: tjs_uint32,
                    num: tjs_uint,
                    value: *mut tTJSVariant,
                ) -> tjs_error {
                    function_class_instance_info(flag, num, value)
                }
            }

            tTJSDispatch::new(Wrapper {})
        }
    };
    stream.into()
}

#[proc_macro_attribute]
/// This macro attribute do nothing. Check [Tjs2Class] instead.
pub fn tjs(_attrs: TokenStream, input: TokenStream) -> TokenStream {
    input
}

#[proc_macro]
/// Convert a string literal to *const u16. This function will add 0 automatically.
pub fn tjs_w(input: TokenStream) -> TokenStream {
    let s = parse_macro_input!(input as LitStr);
    let literal = s.value();
    let mut utf16 = literal.clone();
    if !utf16.ends_with('\0') {
        utf16.push('\0');
    }
    let streams: Vec<_> = utf16.encode_utf16().map(|s| quote!(#s,)).collect();
    let literal = LitStr::new(&literal, s.span());
    let stream = quote! {
        {
            const _: &str = #literal;
            &[#(#streams)*] as *const u16
        }
    };
    stream.into()
}

#[proc_macro]
/// Convert a string literal to &'static \[u16\]. This function will add 0 automatically.
pub fn tjs_ws(input: TokenStream) -> TokenStream {
    let s = parse_macro_input!(input as LitStr);
    let literal = s.value();
    let mut utf16 = literal.clone();
    if !utf16.ends_with('\0') {
        utf16.push('\0');
    }
    let streams: Vec<_> = utf16.encode_utf16().map(|s| quote!(#s,)).collect();
    let stream = quote! {
        &[#(#streams)*]
    };
    stream.into()
}
