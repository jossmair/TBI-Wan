fn main() {
    println!("cargo:rerun-if-env-changed=TBI_WAN_CLASSWIZ_HTML");
    let output = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    let classwiz = output.join("classwiz.html");
    if let Some(source) = std::env::var_os("TBI_WAN_CLASSWIZ_HTML") {
        println!("cargo:rerun-if-changed={}", std::path::Path::new(&source).display());
        std::fs::copy(source, &classwiz).expect("intégration de l’interface ClassWiz");
    } else {
        std::fs::write(&classwiz, []).expect("préparation des ressources ClassWiz");
    }
    let interface = slint_build::CompilerConfiguration::new()
        .embed_resources(slint_build::EmbedResourcesKind::EmbedFiles);
    slint_build::compile_with_config("ui/main.slint", interface)
        .expect("compilation de l’interface");
    #[cfg(windows)]
    {
        // The generated Slint UI can exceed the default main-thread stack in low-optimization builds.
        if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
            println!("cargo:rustc-link-arg-bin=tbi-wan=/STACK:33554432");
        }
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
