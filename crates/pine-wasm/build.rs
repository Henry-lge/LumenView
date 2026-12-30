fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_FAMILY").as_deref() == Ok("wasm") {
        // A script may take this much memory at most, then its worker stops.
        println!("cargo::rustc-link-arg-cdylib=--max-memory={}", 512 << 20);
        println!("cargo::rustc-link-arg-cdylib=-zstack-size={}", 16 << 20);
    }
}
