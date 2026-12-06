fn main() {
    println!("cargo:rustc-check-cfg=cfg(full_client)");
    let platform = std::env::var("CARGO_CFG_TARGET_OS");
    if matches!(platform.as_deref(), Ok("windows" | "android"))
        || platform.as_deref() == Ok("linux")
            && std::env::var_os("CARGO_FEATURE_DESKTOP_SECRETS").is_some()
    {
        println!("cargo:rustc-cfg=full_client");
    }
}
