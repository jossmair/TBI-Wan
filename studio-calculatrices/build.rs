use std::{env, fs, path::PathBuf, process::Command};

use base64::{Engine, engine::general_purpose::STANDARD};

fn main() {
    println!("cargo:rerun-if-changed=web");
    println!("cargo:rerun-if-changed=src/moteur.rs");
    let output = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR"));
    let wasm = output.join("moteur.wasm");
    let status = Command::new(env::var_os("RUSTC").expect("RUSTC"))
        .args([
            "--target=wasm32-unknown-unknown",
            "--edition=2024",
            "--crate-type=cdylib",
            "-Copt-level=z",
            "-Cpanic=abort",
            "-Cstrip=symbols",
            "src/moteur.rs",
            "-o",
        ])
        .arg(&wasm)
        .status()
        .expect("démarrage de rustc");
    assert!(
        status.success(),
        "Compilation du moteur. Installez la cible avec rustup target add wasm32-unknown-unknown."
    );

    let mut css = String::new();
    for (family, weights, file) in [
        ("Inter", "100 900", "inter"),
        ("JetBrains Mono", "100 800", "jetbrains-mono"),
        ("Space Grotesk", "300 700", "space-grotesk"),
    ] {
        let font = fs::read(format!("web/fonts/{file}.woff2")).expect("lecture de la police");
        css.push_str(&format!(
            "@font-face{{font-family:'{family}';font-weight:{weights};font-display:swap;src:url(data:font/woff2;base64,{}) format('woff2');}}\n",
            STANDARD.encode(font)
        ));
    }
    css.push_str(&read("web/styles-utilitaires.css"));
    css.push_str(&read("web/interface.css"));
    css.push_str(&read("web/presentation.css"));

    let bridge = read("web/moteur.js").replace(
        "__MOTEUR_WASM__",
        &STANDARD.encode(fs::read(wasm).expect("lecture du moteur")),
    );
    let credits = [
        ("Tailwind CSS", "web/styles-utilitaires-LICENSE.txt"),
        ("Inter", "web/fonts/inter-LICENSE.txt"),
        ("JetBrains Mono", "web/fonts/jetbrains-mono-LICENSE.txt"),
        ("Space Grotesk", "web/fonts/space-grotesk-LICENSE.txt"),
    ]
    .map(|(name, file)| format!("{name}\n{}", read(file)))
    .join("\n\n")
    .replace('&', "&amp;")
    .replace('<', "&lt;")
    .replace('>', "&gt;");
    let html = read("web/interface.html")
        .replace("<!-- STYLES -->", &format!("<style>{css}</style>"))
        .replace("<!-- CREDITS -->", &credits)
        .replace(
            "__CLASSWIZ_REFERENCE_PNG__",
            &STANDARD.encode(include_bytes!("web/classwiz-reference.png")),
        )
        .replace(
            "<!-- SCRIPTS -->",
            &format!(
                "<script>{bridge}\n{}\n{}\n{}\n{}</script>",
                read("web/interface.js"),
                read("web/classwiz-menus.js"),
                read("web/classwiz-apps.js"),
                read("web/application.js")
            ),
        );
    fs::write(output.join("studio.html"), html).expect("assemblage du Studio");
}

fn read(path: &str) -> String {
    fs::read_to_string(path).unwrap_or_else(|error| panic!("lecture de {path} : {error}"))
}
