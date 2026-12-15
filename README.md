# Tauri + SvelteKit + TypeScript

This template should help get you started developing with Tauri, SvelteKit and TypeScript in Vite.

## Recommended IDE Setup

[VS Code](https://code.visualstudio.com/) + [Svelte](https://marketplace.visualstudio.com/items?itemName=svelte.svelte-vscode) + [Tauri](https://marketplace.visualstudio.com/items?itemName=tauri-apps.tauri-vscode) + [rust-analyzer](https://marketplace.visualstudio.com/items?itemName=rust-lang.rust-analyzer).

## Traitement des images

### Détection du flou

Le score de netteté est la **variance du Laplacien**, calculée par tuiles de 128 px sur l'image en niveaux de gris (en demi-résolution pour les grands scans) ; on garde le 90e percentile des tuiles, pour que les zones vides ne diluent pas le score. Score faible = image floue, score élevé = image nette (seuil par défaut 300).

### Presets de recadrage

Le recadrage détecte le contour de l'image utile et corrige l'inclinaison ou la perspective. Les presets sont définis dans [types.ts](src/lib/types.ts) :

| Preset | Méthode | Usage |
| --- | --- | --- |
| Photo sur carton | Cadres emboîtés (`photo`) | Preset de l'import. Trouve le tirage parmi carton, passe-partout et photo, ignore mires et annotations ; image entière si aucun cadre ne ressort |
| Vues stéréo / photos séparées | Cadres emboîtés (`photos`) | Une zone par tirage, les vues stéréo sont séparées quand les deux moitiés se ressemblent |
| Planche | Fond uniforme (`multi`) | Planche contact ou page d'album, voir plus bas |
| Document (couleur) | Segmentation par **saturation** (`foreground`) | Papier coloré sur fond blanc, ignore les marges blanches et la réglette |
| Stricte | Contours **Canny** serrés (seuils 75/200, aire min 35%) | Documents à bords nets et contrastés |

La méthode `photo` ([frame.rs](src-tauri/src/frame.rs)) estime l'inclinaison, cherche les segments droits horizontaux et verticaux, puis note chaque rectangle candidat selon la netteté de ses bords, l'uniformité de l'extérieur et la texture de l'intérieur. Elle descend ensuite dans les cadres emboîtés tant que le cadre intérieur est propre et entouré d'une bordure unie.

### Planches de photos (plusieurs zones)

Une image peut contenir plusieurs zones de recadrage (planche contact, page d'album). Le preset **Planche** détecte toutes les photos posées sur un fond uniforme (couleur estimée sur le bord de l'image). Dans la vue détail, les zones se sélectionnent en cliquant dedans ou via les boutons numérotés, et `+` / `Supprimer` en ajoutent ou en retirent. À l'export, chaque zone donne un fichier (`nom_1.jpg`, `nom_2.jpg`...).

### Recadrage YOLO

Le menu **Recadrage** de la barre d'outils permet d'importer un modèle YOLO au format ONNX et de l'utiliser pour le recadrage automatique (images sans zone) et dans la vue détail (bouton `YOLO`, puis "Appliquer aux autres images"). Les modèles importés sont copiés dans le dossier de données de l'application.

Un modèle Ultralytics `.pt` doit d'abord être exporté :

```bash
pip install ultralytics
yolo export model=mon_modele.pt format=onnx
```

Pour entraîner un modèle à partir des recadrages d'un projet `.cropy`, voir [scripts-yolo/README.md](scripts-yolo/README.md).

Sont pris en charge les modèles de détection, OBB (boîtes orientées, qui donnent l'angle) et de segmentation (seule la boîte est utilisée), y compris les sorties sans NMS de YOLOv10 et suivants. Par défaut seule la meilleure détection est gardée ; cochez **Plusieurs zones** pour garder toutes les détections (planches).

### Uniformiser

Le menu **Uniformiser** de la barre d'outils (ou celui de la vue détail, image par image) normalise chaque image pour rendre un lot homogène, utile avant un import dans un outil de recherche par similarité. Le papier (90e percentile de la luminance) est ramené à un gris clair fixe et les zones les plus sombres vers un gris foncé, avec un gain borné pour ne pas surcontraster une page pâle.

- **Couleur** : chaque canal est décalé pour que le papier devienne neutre (balance des blancs), puis la luminance est normalisée ; la teinte de l'encre est conservée sans être sursaturée. Pour un corpus entièrement en couleur.
- **N&B** : conversion en niveaux de gris puis normalisation. Pour un corpus qui mélange scans couleur et noir et blanc.
