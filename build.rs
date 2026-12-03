fn main() {
    let interface = slint_build::CompilerConfiguration::new()
        .embed_resources(slint_build::EmbedResourcesKind::EmbedFiles);
    slint_build::compile_with_config("ui/main.slint", interface)
        .expect("compilation de l’interface");
    #[cfg(windows)]
    {
        let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
        let resource = out.join("tbi-wan.res");
        let manifest_dir = std::path::PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap());
        let icon = manifest_dir.join("assets/tbi-wan-v28.ico");
        let script = out.join("tbi-wan.rc");
        println!("cargo:rerun-if-changed=assets/tbi-wan-v28.ico");
        let icon_path = icon.display().to_string().replace('\\', "\\\\");
        std::fs::write(&script, format!("1 ICON \"{icon_path}\""))
            .expect("écriture de la ressource Windows");
        let result = std::process::Command::new("rc.exe")
            .args(["/nologo", "/fo"])
            .arg(&resource)
            .arg(&script)
            .status();
        if result.is_ok_and(|status| status.success()) {
            println!("cargo:rustc-link-arg-bin=tbi-wan={}", resource.display());
        } else {
            println!("cargo:warning=L’icône de l’exécutable requiert rc.exe du SDK Windows.");
        }
    }
}
