# TBI-Wan

*Libérez vos tableaux !*

Tableau blanc interactif de bureau en Rust et Slint. L’application fonctionne hors ligne avec une interface blanche, une palette latérale rétrofuturiste et des onglets pour travailler sur plusieurs cours.

## Télécharger la version stable 0.31.5

- [Installateur Windows x64](https://github.com/jossmair/TBI-Wan/releases/download/v0.31.5/TBI-Wan-0.31.5-Windows-x64-Setup.exe)
- [Version portable Windows x64](https://github.com/jossmair/TBI-Wan/releases/download/v0.31.5/TBI-Wan-0.31.5-Windows-x64-portable.zip)
- [Fiche et documentation](https://jossmair.github.io/salle-des-boss/logiciels/tbi-wan/)

## Utiliser le tableau

Sous Windows x64, installer TBI-Wan ou extraire la version portable, puis lancer `TBI-Wan.exe`. Le premier tableau s’ouvre sur un fond blanc, dans une fenêtre maximisée. Les onglets et les commandes de fenêtre partagent la bande blanche. La palette rassemble les fichiers, la navigation, les outils, les encres et les épaisseurs. Faire glisser sa poignée vers un bord pour l’y ancrer, ou cliquer dessus pour changer de côté.

- Les tracés, formes et textes restent des objets sélectionnables, déplaçables et effaçables dans le format `.tbiwan`.
- En mode Sélection, faire glisser l’objet pour le déplacer et la poignée **↻** pour le faire pivoter autour de son coin supérieur gauche. Le cadre et ses poignées suivent l’objet pendant la rotation, y compris pour plusieurs objets sélectionnés. Glisser sur une zone vide permet de sélectionner plusieurs objets, puis de les grouper ou de les verrouiller. Maintenir **Maj** permet de tracer cette sélection au-dessus d’un objet. Les poignées d’angle redimensionnent l’objet en conservant ses proportions. La petite palette permet de copier, dupliquer, mettre au premier plan, mettre à l’arrière-plan, supprimer et éditer l’objet. **Ctrl+C** puis **Ctrl+V** permettent aussi de copier un objet entre pages ou onglets.
- Avec l’outil Texte, cliquer pour écrire directement ou tracer un rectangle à la souris pour fixer la largeur et la hauteur initiales. Un cadre léger repère la zone de saisie. **Entrée** ou un clic à côté valide la création. En mode Sélection, un double-clic ou **F2** modifie le texte sur place, avec **Ctrl+Entrée** ou un clic à côté pour valider. **Échap** annule.
- Le bouton **Formes** donne accès aux segments, aux flèches en pointillé et à l’insertion de tableaux. Choisir le nombre de lignes et de colonnes, puis tracer le tableau. Choisir la couleur et le motif de remplissage dans le volet, ou sélectionner la dernière pastille pour laisser l’intérieur transparent. Les couleurs et l’épaisseur de tracé se règlent entre les boutons d’annulation et les outils de dessin.
- Dans la palette, le bouton **Miniatures des pages** déplie et replie le volet. Faire glisser une miniature change l’ordre des pages. Deux boutons insèrent une page blanche avant ou après la page active. **Suivant** crée une page blanche quand le tableau est sur sa dernière page.
- Les poignées de la règle, de l’équerre, du rapporteur et du compas servent à déplacer, pivoter et redimensionner les instruments. En mode Sélection, saisir le corps de l’instrument le déplace aussi. Le stylo peut suivre un bord gradué. Sur le compas, la poignée **↔** règle l’ouverture, la mine trace un arc en la faisant glisser et le bouton **○** trace le cercle entier.
- L’icône **Minuteur** de la palette ouvre le compte à rebours. Dans les réglages, faire glisser une icône de la liste pour changer sa position. La roue dentée donne aussi accès à la visibilité des icônes, au côté de la palette, au lissage du stylo et à l’affichage initial des miniatures. Les réglages sont conservés dans **TBI-Wan.conf**, à côté de l’exécutable. Au premier lancement, TBI-Wan reprend les préférences enregistrées dans AppData si le fichier portable est absent.
- Dans **Réglages → Couleurs**, choisir une pastille à modifier ou ajouter une couleur par son code hexadécimal. Sous Windows, **Choisir…** ouvre aussi un sélecteur visuel. La palette peut contenir jusqu’à 16 couleurs, également proposées pour le remplissage des formes.
- Les onglets en haut de la fenêtre permettent de passer d’un cours à l’autre et **+** crée un tableau. Chaque tableau conserve ses pages et son historique. Le menu de la palette donne accès aux pages, aux fonds pédagogiques, à l’export et au rapport d’ouverture.
- **Ouvrir** accepte les fichiers `.flipchart` d’ActivInspire. On peut aussi déposer un fichier sur la fenêtre. Le rapport d’ouverture indique les pages reconstruites, les pages en aperçu et les objets non reconnus. Le menu de la palette propose **Enregistrer en Flipchart…** avec le raccourci **Ctrl+Maj+S**.
- Le clic droit ouvre les commandes de la page ou de l’objet sélectionné. Sous Windows, **Ctrl+V** colle une capture du presse-papiers. **Ctrl+I** insère une image PNG, JPEG ou BMP comme objet sur la page active. **Ouvrir** peut aussi charger un PNG ou un JPEG comme fond dans un onglet. **Réglages → Général** donne accès à l’import PDF en pages annotables, à l’export PDF et aux outils de présentation.
- Dans le volet **Calques**, faire glisser une ligne pour modifier la superposition. Le premier calque de la liste est au premier plan, le dernier à l’arrière-plan. **Ctrl+Z** annule le déplacement.
- Les cellules d’un tableau s’éditent par double-clic en mode Sélection. Après une sélection multiple, le clic droit propose **Aligner et répartir…**.
- Sur une image, le double-clic en mode Sélection lance l’OCR local de Windows. L’application remplace les zones reconnues par un fond estimé et ajoute des blocs de texte éditables. **Ctrl+Z** restaure l’image originale.
- Sur un PDF importé, **Ctrl+F** cherche dans le texte d’origine et passe à la page correspondante. L’export PDF conserve les flux vectoriels, le texte et les liens de ses pages. Les objets ajoutés dans le tableau s’exportent par-dessus.
- Le bouton **Raccourcis** affiche les commandes clavier. `Ctrl+S` enregistre le tableau et `Ctrl+Z` annule la dernière modification.

## Développer

Dans la version Windows distribuée, le bouton **Calculatrice** affiche ou masque la ClassWiz dans le tableau. La calculatrice utilise WebView2 Runtime et conserve sa saisie quand on la masque.

Pour compiler cette version, construire d’abord `studio-calculatrices` avec sa documentation de compilation. Avant de compiler TBI-Wan, renseigner `TBI_WAN_CLASSWIZ_HTML` avec le chemin absolu du fichier `studio.html` produit dans le dossier `out` de la compilation du Studio. Le binaire TBI-Wan embarque ce fichier. Une compilation sans ce paramètre utilise le panneau de calcul Slint.

Installer Rust et, sous Windows, les outils de compilation MSVC avec le SDK Windows.

```powershell
cargo run --release
cargo test
```

Pour construire l’exécutable Windows avec le runtime C lié statiquement, utiliser `cargo rustc --release -- -C target-feature=+crt-static`.

Les icônes, leurs planches de référence et le logo TBI-Wan se trouvent dans `assets/icons/academy`. Les images de l’interface sont filtrées à la résolution de l’écran par `src/artwork.rs`. Les onze fonds PNG sont dans `assets/fonds`. Les neuf fonds pédagogiques sont reproductibles depuis le moteur de rendu.

```powershell
cargo run --release -- --export-fonds assets/fonds
```

Le fond **Orbite** provient d’ImageGen intégré. Voici la consigne de génération.

```text
Clean 16:9 horizontal WHITEBOARD BACKGROUND asset for a white and electric blue future classroom whiteboard called TBI-Wan. Pure white (#ffffff), flat uniform negative space covering 90% of the entire image. Place a single small elegant original industrial digital whiteboard with subtly luminous cyan edge and a stylus angled diagonally with a thin blue illuminated line, precisely in the extreme bottom-right corner; the motif occupies only about 23% of width and 29% of height, with visible breathing room from right and bottom edges. A few faint straight blue light traces, blueprint detail and small pale gray technical registration ticks are permitted in bottom-right corner only. White porcelain and pale metallic finish, crisp graphite/blue fine drafting lines, blue energy glow confined tight to stylus, lightly isometric, restrained modern industrial design with quiet confidence. This is a ready-to-use writing page with a decorative lower-right illustration. No words, no logo, no existing movie props or franchise symbols, no ghosts, no dark backgrounds, no gradients over the empty white area, no panels, no mockup UI.
```

### Visuels de la version 0.2

Consigne ImageGen intégrée pour le fond Navigation stellaire.

```text
Use case: stylized-concept. A very wide 16:9 premium whiteboard page background for TBI-Wan, a classroom whiteboard with an original cinematic space-opera aesthetic. Extremely clean bright pure white writing area covering 82% of the frame. All artwork concentrated in the bottom right and extreme bottom edge: miniature highly designed ivory retro-futurist starship cockpit console with beautiful black grooves, brushed white ceramic modular panels, original navy-blue holographic star map hovering above it, giant pale-blue planet visible partly inside the stylized hologram, three slender blue illumination traces in perspective, small warm amber lights, subtle grounding shadow. Fine navy technical diagram and edge registration details concentrated around the artwork. Bold dramatic luminosity limited only to the lower right; the rest of the sheet remains plain pure white all the way to the edges. Beautifully engineered, crisp believable hard-surface industrial design. No writing or UI labels, no recognizable characters or spacecraft, no logos, no franchise markings, no black scene. One ready-to-use 16:9 board background, no mockup UI.
```

Consigne ImageGen intégrée pour les seize icônes.

```text
Use case: ui-mockup. Generate one coherent square 1536 by 1536 transparent-background sprite sheet of sixteen separate readable whiteboard TOOL ICONS, in an exact four columns by four rows align-to-grid, center of each equal-size cell, 19% padding inside each cell. Transparent background required, no borders or grid lines, captions or typography. Icons must be clean front-on 2D SILHOUETTES with strong simple matte midnight graphite-indigo outlines, an electric cyan luminous detail on each, sparse pale ice-blue highlights, reminiscent of original sci-fi starship HUD instrument buttons. Keep glyphs bold, easy to read at 24px, avoid realistic product renders, texture, decoration, shadows. Strict order left to right then top to bottom. Row 1: simple selection cursor arrow, diagonal blue glowing stylus pen with nib, broad angled highlighter, rubber eraser. Row 2: capital T for text insertion, diagonal segment between two endpoint dots, diagonal northeast plain arrow, outline rectangular shape. Row 3: outline elliptical shape, triangular drafting set square, diagonal ruler with ticks, drafting compass with two legs. Row 4: semicircular drafting protractor with tick marks, left curved undo arrow, right curved redo arrow, open folder with an upward energy glint. Every icon distinct and large, centered, ample isolated transparent space in each cell. Do not depict existing franchise logos or characters.
```

### Visuels de la version 0.4

Palette d’outils

```text
A matched 4×4 sprite sheet for a professional interactive whiteboard's compact toolbar. Genuine transparent background between the glyphs. Exactly 16 distinct icons in equal-size grid cells, exact rows and columns, centered glyphs filling about 74% of their own cell. Original cinematic classic space-opera prop design: weathered ivory ceramic armor plates, mechanical graphite contours, rhythmic black inset slots and vents, tiny warm amber indicators and small electric-blue luminous cores, like original late-1970s space-fantasy cockpit instruments seen in a bright white starship, never any recognizable franchise logo, vehicle or character. Make glyphs front-facing, strong silhouette, readable at 24px, clean designed industrial pictograms, neutral steel shadow (no drop shadows), pale ivory and dark charcoal high contrast. No text, numbers, banners, panels, artificial grid, background, or decorative marks between the icons. Exact order left to right, top to bottom. Row 1: triangular pointer cursor, diagonal luminous pen stylus with precise nib, broad wedge highlighter, angled two-tone eraser. Row 2: capital T for text insertion, diagonal segment between two bright endpoint dots, diagonal northeast plain arrow, outline rectangular shape. Row 3: outline elliptical shape, triangular drafting set square, diagonal ruler with ticks, drafting compass with two legs. Row 4: semicircular drafting protractor with tick marks, left curved undo arrow, right curved redo arrow, open document folder. Distinct tool glyph only. Pixel-aligned four columns and four rows with generous transparent gutters.
```

Commandes

```text
Exactly sixteen individual UI icons as one strictly even four-column four-row sprite sheet, TRUE transparency, one isolated icon per cell, no tiles or grid. All for TBI-Wan, a clean white scientific classroom board with cinematic vintage space-fantasy visual identity. Use graphic front-on silhouettes from an original ivory starship control panel, dark navy-graphite contours, weathered white ceramic surfaces, precise gunmetal edges, tiny yellow-orange status LEDs and thin sapphire-blue luminous slits. Not flat neon and not decorated with type. Legible at 20px. Strong outlines and similar weights in all symbols. Keep icons centered in each equal cell with generous clear gutters and no existing franchise characters or logo. Exact list left to right, top to bottom. Row 1: save disk icon, outgoing export from tray icon, pencil over a short name field icon, stacked pages icon. Row 2: flat layers stacked icon, left chevron arrow, right chevron arrow, fullscreen four-corners icon. Row 3: plus sign, close X sign, accepted checkmark, tiny keyboard. Row 4: image/landscape background icon, duplicate overlapping cards, trash bin, drag grip six dots. Each icon fits its own equal-size quadrant cell, nothing crossing cell boundaries.
```

Logo

```text
Design a production ready original brand logo on TRUE transparent background for interactive classroom whiteboard software. Exact prominent text 'TBI-Wan' with a visible hyphen, matching case, no other writing. Horizontal compact logo lockup with independent square symbol on the left occupying about one fifth of composition, and immediately to its right the clean dark wordmark TBI-Wan. The symbol is a dark indigo/graphite angular ceramic frame with cut corners, enclosing a bright ivory whiteboard surface and a single luminous cobalt-blue diagonal smart stylus making a short light streak. Tiny restrained warm amber instrument LED. The lettering is purpose-built technical condensed wide sans-serif, sharp wedge cuts and elegant precise spacing, dark midnight charcoal for perfect legibility on white. Evoke classic cinematic space opera industrial signage through mechanical details, compact fusion of digital pen and board, no official marks, no copy of franchise title typography, no characters or ships. High contrast, beautifully clean graphic vector-like silhouette, minimal shading entirely inside the symbol, sharp edge, no drop shadow, no coin, no backdrop. Landscape composition about 3:1. Fill frame with the badge and lettering with clear transparent margin. The badge must work at tiny 24-pixel size.
```

### Visuels de la version 0.5

Consigne ImageGen intégrée pour les commandes d’ordre des objets et de fenêtre.

```text
Create an icon strip of exactly four individual toolbar glyphs isolated with true alpha on a transparent background. Four equal columns single row with generous transparent gutters, simple clean distinct readable at 18px. Match the input's retro space opera beige ceramic and dark navy metal with electric blue luminous insets, flat front-facing bold silhouettes, no existing logos or markings. The four icons show, left to right: bring selected object to front (two stacked cards and a small arrow up); send selected object to back (two stacked cards and small arrow down); maximize window (one outline rectangle with upper bar); restore window size (two offset outline rectangles). No text or background. One row, exactly four icons.
```

### Visuels de la version 0.6

Consigne ImageGen intégrée pour les boutons d’insertion de pages et les formes de la palette.

```text
Create one sprite sheet of exactly 12 separate retro space opera toolbar icons in a strict 4-column × 3-row grid with true transparent background. Match reference icons: cinematic original cream ceramic, deep navy outlines, recognizable silhouettes with sapphire electric-blue accent similar to the reference, no lettering or franchise marks. Every icon isolated, centered in its cell, generous equal gutters and visually legible at 20px. Exact order left to right then top to bottom. Row 1: a single vertical document rectangle with a small electric-blue plus aligned ABOVE its top edge (insert blank page before), a single vertical document rectangle with a small electric-blue plus BELOW its bottom edge (insert blank page after), a simple diagonal zigzag polyline, an open elbow curve. Row 2: rounded rectangle outline, simple diamond outline, pentagon outline, hexagon outline. Row 3: five-point star outline, outline right block arrow, triangle outline, and two overlapping basic shapes (outline circle and square combined as a shapes palette icon). Do not add a legend or grid, leave all other space transparent.
```

## Compatibilité Flipchart

L’import ZIP/PENPAD v10 reconstitue les blocs de texte au format riche reconnu et les images indexées d’origine en objets séparés. Un double-clic en mode Sélection ou la touche **F2** permet de modifier le texte d’un bloc. Les polices, caractéristiques de mise en forme et positions complexes peuvent varier.

L’import Bamboo suit l’ordre enregistré des pages et de leurs calques. Il reconstruit les images à partir des fichiers graphiques d’origine. Les textes, les annotations et les formes à sommets reconnues restent des objets séparés. Le rapport d’ouverture signale les supports redondants reconstitués, les objets manquants et les pages qui nécessitent un aperçu de secours.

L’ouverture et la conversion s’effectuent localement. Le rapport reste consultable depuis la palette et est conservé dans la sauvegarde TBI-Wan. La structure de l’archive Bamboo et de son index est documentée par le [plug-in ActivLearning](https://github.com/ActivLearning/flipchartparser).

L’enregistrement Flipchart produit une archive Bamboo. Lors d’un réenregistrement, les pages Bamboo intactes sont reprises avec leurs objets natifs. L’ajout de tracés et de textes dans la zone de la page peut conserver les objets existants dans leur format d’origine. Les images JPEG et PNG gardent leurs octets d’origine. Segments, formes fermées, arcs du compas et polygones importés sont enregistrés en vecteurs. Le texte peut conserver sa rotation, sa police, ses caractères gras, italiques ou soulignés et son alignement. Certains objets et les fonds générés sont représentés par des images dans la partie Bamboo. Une copie intégrée conserve leur édition dans TBI-Wan. Si un autre logiciel modifie l’archive, TBI-Wan relit les objets Bamboo mis à jour.

Les instruments utilisent des tracés mis à l’échelle de l’écran. Les premières études visuelles et les consignes ImageGen sont décrites dans [assets/instruments/SOURCES.md](assets/instruments/SOURCES.md).

## Fidélité des Flipcharts en version 0.12

L’importeur Bamboo consulte le catalogue du document pour retrouver les images réutilisées sur plusieurs pages. Chaque occurrence conserve sa position et ses dimensions et reste sélectionnable séparément. Lorsqu’un Flipchart ouvert est enregistré au format Flipchart dans son état initial, TBI-Wan écrit les octets du fichier ouvert. Après modification, l’export .flipchart contient aussi une copie intégrale du fichier importé, accessible par **Commandes → Extraire le Flipchart d’origine…**. Elle contient également les pages et objets supprimés depuis l’ouverture. Les cours au format historique PenPad récupèrent les blocs de texte indépendants avec leurs positions. Les objets vidéo MP4 Bamboo conservent leur affiche et leur média. En mode Sélection, le bouton de lecture ouvre le lecteur local.

## Périmètre de la version 0.12

Les actions, animations, sons, vidéos autres que les MP4 pris en charge, formes natives non reconnues et outils interactifs spécifiques d’ActivInspire demandent une conversion complémentaire. Les formats Notebook, IWB, PDF et OpenBoard sont refusés explicitement à l’ouverture. L’IA locale, l’éditeur d’équations et les intégrations sont à venir.

Le code source est distribué sous GPL-3.0-only. Voir `LICENSE`.


## Téléchargement Windows

Retrouvez l'installateur, le ZIP portable et les sources correspondantes dans les [versions GitHub](https://github.com/jossmair/TBI-Wan/releases).
Le logiciel est en finition. L'installation classique et le mode portable conservent les réglages et la récupération de session à côté de l'exécutable.

La calculatrice intégrée nécessite le runtime Microsoft Edge WebView2. Les documents et réglages restent locaux.

TBI-Wan est distribué sous GPL-3.0-only. Le composant Studio Calculatrices et ses ressources ont leurs propres avis et licences, conservés séparément dans [NOTICE-LICENCES.txt](NOTICE-LICENCES.txt). Voir [BUILD-WINDOWS.md](BUILD-WINDOWS.md) pour reproduire la compilation.