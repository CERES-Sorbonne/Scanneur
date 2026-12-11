# Scanneur — Plan de développement

Application de prétraitement par lots d'images scannées : crop automatique, correction
d'angle, binarisation, détection de flou, avec édition interactive et export.

## 1. Décisions techniques

| Sujet | Choix | Raison |
|-------|-------|--------|
| Enveloppe | **Tauri v2** | Accès natif aux dossiers (import/export) sans contrainte HTTPS/Firefox, binaire léger, look desktop |
| Frontend | **Vue 3 + TypeScript + Vite** | Réactivité pour gérer l'état de milliers d'images ; choisi pour la maintenabilité (autres outils internes en Vue) |
| Traitement image | **opencv.js (WASM) dans un pool de Web Workers** | Fidèle à l'article OpenCV.js cité, parallélisé pour traiter le lot sans figer l'UI |
| Détection flou | **Variance du Laplacien** (seuil ajustable) | Méthode standard, rapide, déjà dispo dans OpenCV |
| Accès disque | Plugins Tauri `dialog` (choix dossier) + `fs` (lecture/écriture) | Natif, multi-OS |

### Risques identifiés
- **Poids opencv.js** (~8-10 Mo WASM) → chargé une seule fois, partagé entre workers.
- **Volumétrie** (les maquettes montrent ~3000 images) → vignettes basse-résolution + **virtual scrolling** dans la grille ; le plein format n'est chargé qu'à la demande (vue détail) et à l'export.
- **Mémoire** → ne jamais garder toutes les images plein format en RAM ; travailler sur des miniatures pour l'aperçu, recharger depuis le disque pour l'export.

### Stratégie de performance (volumétrie)
- **Cache de miniatures persistant** : les vignettes (originale + transformée) sont générées une
  fois puis **écrites sur disque** dans le dossier cache de l'app (Tauri `appCacheDir`), clé =
  hash du chemin + date de modif du fichier. À la réouverture d'un dossier déjà vu, on relit le
  cache au lieu de tout régénérer.
- **Lazy-load au scroll** : seules les vignettes proches du viewport sont chargées en mémoire
  (IntersectionObserver + virtual scroll) ; les autres sont libérées.
- **Traitement par batch** : file d'attente à **concurrence limitée** (≈ taille du pool de
  workers), traitement par lots plutôt que tout en parallèle, avec **priorité aux images
  visibles** à l'écran. Reprise possible (statut par image persisté).

## 2. Pipeline de traitement (par image)

Inspiré de https://opencv.org/smart-document-scanning-with-live-ocr-using-opencv-js/

1. Niveaux de gris + flou gaussien
2. Détection de contours (Canny) → recherche du plus grand contour à 4 points = bords du document
3. Transformation de perspective (`warpPerspective`) → **corrige l'angle + recadre** sur les 4 coins
4. Binarisation (seuil adaptatif) → sortie noir & blanc nette
5. Réglages luminosité / contraste

Chaque étape est paramétrable par image (coins, seuil de binarisation, luminosité, contraste, mode couleur/N&B).

## 3. Modèle de données (par image)

```ts
interface ImageItem {
  id: string;
  path: string;            // chemin disque (source de vérité pour l'export plein format)
  filename: string;
  mtime: number;           // date de modif → clé de cache des miniatures
  thumbOriginalPath?: string;   // miniature originale en cache disque (lazy-load au scroll)
  thumbProcessedPath?: string;  // miniature transformée en cache disque
  blurScore: number;
  isBlurry: boolean;
  ignored: boolean;        // coche de l'étape flou (true par défaut si floue)
  selected: boolean;       // coche de sélection en haut à gauche (style maquette)
  corners: [Point, Point, Point, Point]; // coins détectés, éditables
  params: { binarize: number; brightness: number; contrast: number; bw: boolean };
  status: 'pending' | 'processing' | 'done' | 'error';
}
```

## 4. Vues / écrans

1. **Import** — bouton « Ouvrir un dossier » → liste les images, génère les miniatures.
2. **Triage flou** — affiche les images détectées floues, **cochées par défaut** (= ignorées) ; l'utilisateur décoche celles à garder.
3. **Grille** — vignettes transformées, **coche de sélection en haut à gauche**, barre de chargement par vignette pendant le traitement, **survol = aperçu de l'original**, clic = vue détail. Barre de menu avec bouton **Play** (export).
4. **Détail / éditeur** — original d'un côté, transformé de l'autre ; **poignées de crop déplaçables**, sliders binarisation / luminosité / contraste, navigation précédent / suivant. Barre de menu avec **Play**.
5. **Export** — Play → choix du dossier de sortie → écriture des images transformées plein format avec barre de progression.

Style : thème clair type gestionnaire d'images (sidebar dossiers, cf. maquettes de référence).

## 5. Phases de développement

### Phase 0 — Mise en place [FAIT]
- Init projet Tauri v2 + Svelte/TS/Vite, plugins `dialog` et `fs`.
- Intégration opencv.js (chargement WASM unique, `src/lib/cv.ts`).
- Squelette UI : layout 3 zones (sidebar / grille / menu), thème clair, bouton Play, ouverture dossier.

### Phase 1 — Import & modèle de données [FAIT]
- Sélection dossier (Tauri `dialog`), lecture des fichiers images (Tauri `fs`, `src/lib/files.ts`).
- Génération des miniatures + **cache disque persistant** (clé = hash chemin + mtime, `src/lib/thumbnails.ts`), store Svelte des `ImageItem` (`src/lib/store.svelte.ts`).
- Affichage grille simple avec lazy-load `<img>` (virtualisation et coches en Phase 3).

### Phase 2 — Moteur de traitement [FAIT]
- Worker opencv.js (`src/lib/processor.worker.ts`) : pipeline complet (gris/blur/Canny/contours -> coins, warpPerspective, luminosité/contraste, binarisation adaptative).
- Pool de workers borné (`src/lib/pool.ts`) + orchestration `src/lib/processing.ts` (cache des images traitées, `mapLimit` pour borner la lecture des fichiers).
- Détection de flou par variance du Laplacien (op worker `blur`), seuil dans `store.ts`.
- Orchestration store : rien de lourd à l'import (scan + miniatures lazy uniquement).
  `detectBlur` (bouton, score à la demande) et `processAll` (bouton Traiter) qui détecte
  les coins (op `detect`) puis warpe, seulement pour les images traitées.

### Phase 3 — Vue grille [FAIT]
- Grille virtualisée (`src/components/GalleryGrid.vue`, ne rend que les rangées visibles + overscan) + **lazy-load des miniatures au scroll** (`requestThumb` borné dans `store.ts`).
- Coche de sélection en haut à gauche (visible au survol / si cochée), surbrillance de la cellule sélectionnée.
- Barre de progression par vignette, affichage du transformé, survol → original.
- Reste à faire : priorité de traitement aux images visibles (différé).

### Phase 4 — Étape triage flou [FAIT]
- Écran dédié (`src/components/BlurTriage.vue`). La détection est **optionnelle** : le score
  de flou est calculé à l'import (`analyzeAll`) mais n'est appliqué que sur clic du bouton
  "Detecter les images floues" (`detectBlur`), qui ouvre le triage si des floues sont trouvées.
- Floues cochées par défaut (`ignored = isBlurry`), décochables pour être gardées ; seuil réglable (slider) recalcule le set en direct via `setBlurThreshold`.
- Bouton "Continuer vers la grille" + bouton toolbar "Images floues (N)" pour rouvrir ; `processAll` saute les `ignored`.

### Phase 5 — Vue détail / éditeur [FAIT]
- `src/components/DetailView.vue` : original (avec overlay SVG des 4 coins draggables) à gauche, aperçu traité à droite, recalcul live (debounce, latest-wins) via `processPreview` (rendu sans cache).
- Sliders luminosité / contraste / binarisation + toggle N&B, bouton "Pleine image".
- Navigation préc./suiv. + raccourcis clavier (flèches, Echap). Clic sur une vignette ouvre le détail.
- Le skew se corrige désormais manuellement via les coins. Reste : durcir l'auto-détection
  (mauvais ordre des coins / fallback minAreaRect) et rafraîchir la vignette de la grille
  après édition (pour l'instant mise à jour au prochain Traiter / à l'export).

### Phase 6 — Export [FAIT]
- Bouton Play (toolbar, visible en grille et en détail) → choix dossier sortie via dialog.
- Op worker `process` avec flag `full` (décode pleine résolution) ; `exportImage` renvoie les octets JPEG bruts.
- Écriture via commande Rust `write_file_bytes` (`std::fs`, tout disque), nom = base + `.jpg`.
- Progression `Export n/total` dans la toolbar ; saute les images ignorées et en erreur.

### Phase 7 — Finitions
- [FAIT] griser le bouton suivant / précédent quand il n'y a pas de suivant / précédents
- [FAIT] renommer "play" en "Exporter"
- [FAIT] renommer Traiter en "Traiter N images"
- [FAIT] message d'info (survol = original, clic = édition) en bandeau au-dessus de la grille
- [FAIT] supprimer la barre des dossiers à gauche
- [FAIT] griser le bouton exporter tant qu'on a pas lancé de traitement (`gallery.processed`)
- [FAIT] supprimer les cases à cocher de la vue grille (champ `selected` retiré du modèle)
- Reste : persistance des réglages (session/projet), gestion d'erreurs, packaging multi-OS.
  Raccourcis clavier déjà en place (flèches / Echap en vue détail).

## 6. Extensions possibles (plus tard)
- OCR (transformers.js / Tesseract) sur les images traitées.
- Pipeline lourd ré-implémenté en Rust si la perf opencv.js devient limitante.
- Presets de traitement réutilisables, traitement par lot avec réglages communs.
