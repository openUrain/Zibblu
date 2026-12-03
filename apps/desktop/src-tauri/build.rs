fn main() {
    println!("cargo:rustc-check-cfg=cfg(full_client)");
    let target = std::env::var("CARGO_CFG_TARGET_OS");
    if matches!(target.as_deref(), Ok("windows" | "linux" | "android")) {
        println!("cargo:rustc-cfg=full_client");
    }
    if target.as_deref() == Ok("ios") {
        // Xcode links the static library with ZibbluNative.swift. The unused
        // dylib from the shared crate types does not link the Swift bridge.
        println!("cargo:rustc-link-arg-cdylib=-Wl,-undefined,dynamic_lookup,-no_fixup_chains");
    }
    tauri_build::build();
}
