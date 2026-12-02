fn main() {
    println!("cargo:rerun-if-changed=ui/translations");
    let config = slint_build::CompilerConfiguration::new()
        .with_bundled_translations("ui/translations")
        // Our .po have no msgctxt; default component-name context would miss every string.
        .with_default_translation_context(slint_build::DefaultTranslationContext::None);
    slint_build::compile_with_config("ui/app.slint", config).unwrap();
}
