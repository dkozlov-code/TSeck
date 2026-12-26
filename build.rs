fn main() {
    println!("cargo:rerun-if-env-changed=TSCEK_VERSION");
    println!("cargo:rerun-if-changed=build.rs");

    let version = std::env::var("TSCEK_VERSION")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_string());

    println!("cargo:rustc-env=TSCEK_VERSION={version}");
}
