# Compilation Windows x64
Installer Rust stable avec toolchain MSVC et Windows SDK. Depuis cette racine, dans PowerShell :
    $env:TBI_WAN_CLASSWIZ_HTML = (Resolve-Path packaging/classwiz.html).Path
    cargo rustc --offline --release -j 2 -- -C target-feature=+crt-static -C opt-level=0 -C codegen-units=64 -C link-arg=/DEBUG:NONE
Le HTML integre correspond aux sources studio-calculatrices incluses. Voir NOTICE-LICENCES.txt. Le runtime WebView2 est necessaire pour cette fonction. Les ressources et bibliotheques conservent leurs licences respectives.
