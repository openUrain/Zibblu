fn main() {
    println!("cargo:rustc-check-cfg=cfg(full_client)");
    if matches!(
        std::env::var("CARGO_CFG_TARGET_OS").as_deref(),
        Ok("windows" | "linux" | "android")
    ) {
        println!("cargo:rustc-cfg=full_client");
    }
    tauri_build::build();
}
