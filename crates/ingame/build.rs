//! The game asks for these functions by number, so the numbers have to be right.
fn main() {
    println!("cargo:rerun-if-changed=xinput.def");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let def = std::path::Path::new(&std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("xinput.def");
        let msvc = std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc");
        println!("cargo:rustc-cdylib-link-arg={}{}", if msvc { "/DEF:" } else { "" }, def.display());
    }
}
