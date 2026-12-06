fn main() {
    println!("cargo:rerun-if-changed=ui/translations");
    println!("cargo:rerun-if-changed=assets/AppIcon.ico");
    let config = slint_build::CompilerConfiguration::new()
        .with_bundled_translations("ui/translations")
        // Our .po have no msgctxt; default component-name context would miss every string.
        .with_default_translation_context(slint_build::DefaultTranslationContext::None);
    slint_build::compile_with_config("ui/app.slint", config).unwrap();

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/AppIcon.ico")
            .set("ProductName", "Demar VPN")
            .set("FileDescription", "Demar VPN")
            .set("OriginalFilename", "DemarVPN.exe")
            .set("InternalName", "DemarVPN")
            .set("CompanyName", "Demart Ltd");
        res.compile().unwrap();
    }
}
