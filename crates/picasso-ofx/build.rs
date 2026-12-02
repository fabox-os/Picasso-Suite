fn main() {
    println!("cargo:rerun-if-changed=native/host.c");
    println!("cargo:rerun-if-changed=vendor/include");
    if std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() != Ok("wasm32") {
        cc::Build::new()
            .file("native/host.c")
            .include("vendor/include")
            .flag_if_supported("-std=c11")
            .compile("picasso_ofx_host");
    }
}
