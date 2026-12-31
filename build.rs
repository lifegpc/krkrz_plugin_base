use bindgen::callbacks::{IntKind, ParseCallbacks};

#[derive(Debug)]
struct MyCallback {}

impl ParseCallbacks for MyCallback {
    fn int_macro(&self, name: &str, _value: i64) -> Option<IntKind> {
        if name.starts_with("TJS_OP_") || name.starts_with("TJS_BS_") {
            return Some(IntKind::U32);
        }
        if name.starts_with("TJS_") && name.ends_with("MEMBER") {
            return Some(IntKind::U32);
        }
        None
    }
}

fn main() {
    // let out_dir = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let bindings = bindgen::Builder::default()
        .clang_args(&["-x", "c++", "--std=c++17"])
        // .generate_inline_functions(true)
        // .wrap_static_fns(true)
        // .wrap_static_fns_path(&out_dir.join("a"))
        .header("src/tp_stub/tp_stub.h") // 包含宏的头文件
        .generate_comments(true)
        .allowlist_file(".*tp_stub\\.h")
        .blocklist_function("tTJSDispatch_.*")
        .blocklist_function(".*_origin")
        .blocklist_type("tTJS(NativeInstance|Dispatch)")
        .derive_default(true)
        .no_default("(tTJS(String|Variant|VariantString|VariantOctet|VariantClosure)|i(TVP|TJS).*)")
        .no_copy("(tTJS(VariantString|VariantClosure)|i(TVP|TJS).*)")
        .override_abi(
            bindgen::Abi::System,
            "(tTVPXP3ArchiveExtractionFilter|tTVPWindowMessageReceiver)",
        )
        .override_abi(
            bindgen::Abi::CUnwind,
            "(tTVP[^WX].*|[^t].*|t[^T].*|tT[^V].*|tTV[^P].*)",
        )
        .vtable_generation(true)
        .default_macro_constant_type(bindgen::MacroTypeVariation::Signed)
        .parse_callbacks(Box::new(MyCallback {}))
        .generate()
        .expect("bindgen failed");
    let generated = bindings
        .to_string()
        .replace("extern \"C\"", "extern \"C-unwind\"")
        .replace("extern \"system\"", "extern \"system-unwind\"");
    std::fs::write(
        std::env::var("OUT_DIR").unwrap() + "/generated.rs",
        generated,
    )
    .expect("write failed");
    cc::Build::new()
        .cpp(true)
        .flag_if_supported("-std=c++17")
        .flag_if_supported("/std:c++17")
        .flag_if_supported("/utf-8")
        // .file(&cpp_path)
        .include("src/tp_stub")
        .file("src/tp_stub/tp_stub.cpp")
        .file("src/tp_stub/tp_stub_wrapping.cpp")
        .compile("tp_stub");
    println!("cargo:rerun-if-changed=src/tp_stub/tp_stub.h");
    println!("cargo:rerun-if-changed=src/tp_stub/tp_stub.cpp");
    println!("cargo:rerun-if-changed=src/tp_stub/tp_stub_wrapping.cpp");
}
