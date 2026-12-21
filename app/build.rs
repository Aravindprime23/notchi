fn main() {
    println!("cargo:rerun-if-changed=res/notchi.rc");
    println!("cargo:rerun-if-changed=res/notchi.manifest");
    println!("cargo:rerun-if-changed=res/notchi.ico");
    // Solo los builds para Windows llevan icono, manifiesto (DPI Per-Monitor V2) y versión.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        // Falla con un mensaje claro si rc.exe no está disponible.
        embed_resource::compile("res/notchi.rc", embed_resource::NONE);
        // MSVC: resolver las DLL importadas que no son KnownDLLs (d2d1, dwrite,
        // dwmapi, winmm) solo desde System32, nunca desde la carpeta del exe.
        if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
            println!("cargo:rustc-link-arg-bins=/DEPENDENTLOADFLAG:0x800");
        }
    }
}
