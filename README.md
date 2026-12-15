# Cropy

Application de bureau pour préparer des lots d'images scannées : recadrage automatique, redressement, détection du flou, uniformisation et export.

![Galerie : photos recadrées, groupées par dossier](docs/galerie.png)

![Vue détail : une planche découpée en quatre zones](docs/detail.png)

## Pourquoi

Cropy sert à nettoyer un corpus de numérisations (photos sur carton, planches, pages de livres, documents) avant de l'exploiter. C'est une bonne première étape avant [Panoptic](https://github.com/CERES-Sorbonne/Panoptic) : des images bien recadrées et homogènes donnent une recherche par similarité et des regroupements bien plus pertinents.

## Fonctionnalités

- **Recadrage automatique** avec correction de l'inclinaison et de la perspective, via des presets ou un modèle YOLO.
- **Plusieurs zones par image** (planches contact, pages d'album, vues stéréo) : une image exportée par zone.
- **Détection du flou** pour écarter les scans ratés.
- **Uniformisation** couleur ou noir et blanc pour rendre le lot homogène.
- **Projets** (`.cropy`) pour reprendre une session et suivre les images déjà relues.
- Pensé pour des milliers d'images : traitement natif en Rust, galerie virtualisée.

## Installation

Télécharger la dernière version dans les [Releases](https://github.com/CERES-Sorbonne/Scanneur/releases) (Linux, macOS, Windows).

## Utilisation

1. **Ouvrir un dossier** d'images.
2. Choisir un preset de **Recadrage** (ou un modèle YOLO) puis lancer le traitement.
3. Relire les images douteuses dans la vue détail et ajuster les zones.
4. **Exporter** vers un dossier, puis l'importer dans Panoptic par exemple.

Raccourcis de la vue détail : `←` `→` (ou `Q` `D`) image précédente / suivante, `1` à `5` presets, YOLO ou image entière, `Espace` effacer les zones, `Échap` fermer. Partout : `Ctrl+Z` / `Ctrl+Y` annuler / rétablir, `Ctrl+S` sauvegarder le projet.

## Presets de recadrage

| Preset | Pour |
| --- | --- |
| Photo sur carton | Un tirage posé sur un carton ou un passe-partout (preset par défaut) |
| Vues stéréo / photos séparées | Plusieurs tirages côte à côte |
| Planche | Plusieurs photos sur un fond uniforme |
| Document (couleur) | Papier coloré sur fond blanc |
| Stricte | Documents à bords nets et contrastés |

Détails des algorithmes (flou, presets, uniformisation) : [docs/traitement.md](docs/traitement.md).

## Modèles YOLO

Un modèle de détection, OBB ou segmentation au format ONNX s'importe depuis le menu **Recadrage**. Un modèle prêt à l'emploi est téléchargeable directement depuis ce menu.

Pour entraîner un modèle sur ses propres recadrages : [scripts-yolo/README.md](scripts-yolo/README.md).

## Développement

Tauri 2 (Rust) + Vue 3 + TypeScript.

```bash
npm install
npm run tauri dev     # lancer en développement
npm run tauri build   # produire l'installeur
```
