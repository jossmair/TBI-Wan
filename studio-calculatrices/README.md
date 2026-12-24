# Calculatrice Collège

Le boîtier de la ClassWiz remplit la fenêtre. **Accueil** ouvre les applications. Les flèches font défiler les écrans, **OK** ou **EXE** valide et **Retour** remonte d’un niveau. Les entrées des menus sont aussi cliquables.

**CONFIG** règle les unités d’angle et les formats d’affichage. **FORMAT** convertit les résultats. **CATALOG** classe les fonctions par thème. **VARIABLE** permet de rappeler une valeur ou d’y affecter le résultat. **OUTILS** s’adapte à l’application active.

Les applications couvrent le calcul, les statistiques descriptives et la régression linéaire, le tableur, les tables de deux fonctions, les systèmes linéaires, le produit en croix, le tracé par commandes et Math Box. Le tracé par commandes prend en charge les déplacements, les rotations, le stylo et la répétition du script.

Ouvrir **Studio-Calculatrices-College.exe** dans le dossier `dist` de ChalkBusters. L’application s’exécute hors ligne sur Windows x64 avec Microsoft Edge WebView2 Runtime. Les polices, les styles et le moteur sont intégrés à l’exécutable. Faire glisser l’espace au-dessus de l’écran pour déplacer la fenêtre.

## Compiler

Depuis le dossier `studio-calculatrices`, avec Rust 1.92 ou ultérieur et les outils de compilation MSVC sous Windows.

```powershell
rustup target add wasm32-unknown-unknown
cargo test --locked
cargo build --release --locked
```

L’exécutable est produit dans `target/release`. `src/moteur.rs` contient l’évaluateur et les opérations arithmétiques. Le script de compilation le compile en WebAssembly et l’intègre avec l’interface HTML, CSS et JavaScript. `src/windows_app.rs` gère la fenêtre Windows et héberge l’interface avec WebView2.

Les styles utilitaires sont inclus dans le dossier `web`. Pour les régénérer après une modification des classes, créer un fichier d’entrée avec `@tailwind base;`, `@tailwind components;` et `@tailwind utilities;`, puis utiliser Tailwind CSS 3.4.17 avec `web/interface.html` et `web/interface.js` comme sources.

L’interface fournie indique la licence CC BY-NC-SA 4.0. Les mentions de licence des styles et des polices sont incluses dans `web` et dans les ressources embarquées.
