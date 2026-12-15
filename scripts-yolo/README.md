# Entraîner un modèle YOLO de recadrage à partir d'un projet Cropy

Ces scripts transforment un projet Cropy (`.cropy`, ou l'ancien `.scanproj`) en dataset YOLO, entraînent un détecteur puis l'exportent en ONNX, prêt à être importé dans Cropy (menu **Recadrage**).

## Installation

Python 3.10 ou plus récent, idéalement avec un GPU NVIDIA.

```bash
python -m venv .venv
.venv/bin/pip install -r scripts-yolo/requirements.txt
```

Sans GPU l'entraînement fonctionne, mais il est beaucoup plus lent.

## 1. Annoter dans Cropy

1. Ouvrir le dossier d'images dans Cropy.
2. Pour chaque image, ajuster la ou les zones de recadrage dans la vue détail. Ouvrir une image dans la vue détail la marque comme **vue**. Dans la galerie, une sélection ou un dossier entier peut aussi être marqué comme vu ou non vu.
3. Une image sans zone est un exemple négatif : le modèle doit apprendre à ne rien y détecter (couverture, page blanche...). Une image ignorée compte aussi comme négative. Avec `--viewed-only` (voir plus bas), il faut qu'elles soient marquées comme vues pour être prises.
4. **Enregistrer le projet** (`.cropy`). Les scripts lisent le fichier sur disque, pas l'état de l'application.

Il n'est pas nécessaire de tout annoter : quelques dizaines à quelques centaines d'images bien relues suffisent pour un corpus homogène.

## 2. Construire le dataset

```bash
python scripts-yolo/cropy_to_yolo.py mon_projet.cropy --out work/ds_mon_corpus --viewed-only
```

- `--viewed-only` : ne garde que les images vues. À utiliser dès que le projet contient des zones proposées automatiquement (preset ou modèle précédent) et pas relues, sinon le modèle réapprend ses propres erreurs.
- Plusieurs projets peuvent être passés à la suite ; leurs images sont fusionnées.
- Validation : par défaut une image sur dix. Avec `--val-dirs dossierA,dossierB`, ce sont toutes les images de ces sous-dossiers qui servent à la validation. C'est plus fiable quand des images voisines se ressemblent beaucoup (pages d'un même livre).
- Les images sont réduites à 1600 px de côté (`--max-side`). Les zones sont converties en boîtes droites (enveloppe des quatre coins).
- Une image dont les zones n'ont jamais été calculées ni relues est ignorée.

Le script affiche un résumé : nombre d'images, de boîtes et d'images vides par partie.

## 3. Entraîner

```bash
python scripts-yolo/train.py work/ds_mon_corpus/data.yaml --name mon_corpus_n --no-mosaic --runs work/runs --out work/models
```

- `--model` : poids de départ.
  - `yolo11n.pt` (par défaut) : modèle nano, environ 11 Mo en ONNX et rapide sur CPU. Il suffit en général.
  - `yolo11s.pt` : modèle small, environ 38 Mo, à essayer si le nano rate des cas.
  - Un `.pt` déjà entraîné sur des données proches (par exemple un modèle précédent) : il converge plus vite et demande moins d'exemples, mais il doit être de la même taille que le modèle voulu.
  - Les poids `yolo11n.pt` et `yolo11s.pt` sont téléchargés automatiquement au premier usage.
- `--no-mosaic` : à utiliser quand chaque image n'a qu'une zone qui dépend de toute la page (bloc de texte d'une page de livre). La mosaïque d'Ultralytics colle quatre images ensemble et casse cette mise en page. Pour des planches à plusieurs photos, laisser la mosaïque active.
- `--epochs` (200 par défaut), `--patience` (50), `--batch` (8, à baisser si la mémoire GPU manque), `--imgsz` (1024).

À la fin, le meilleur modèle est copié dans `--out` en `.pt` et en `.onnx`. Les courbes et métriques sont dans `--runs/<name>/` (`results.csv`, `results.png`).

## 4. Vérifier

Les métriques de validation (mAP50, mAP50-95) sont affichées en fin d'entraînement, mais avec peu d'images de validation elles sont peu fiables. Il vaut mieux regarder les prédictions sur des images que le modèle n'a jamais vues :

```bash
python scripts-yolo/preview.py work/models/mon_corpus_n.pt /chemin/images/*.png --out preview.jpg
```

Le script tire 16 images au hasard (`--n`), dessine les boîtes avec leur confiance et produit une grille.

## 5. Utiliser dans Cropy

Menu **Recadrage** > importer le fichier `.onnx`. Si les résultats sont bons, appliquer le modèle au reste du corpus, relire les images douteuses, enregistrer le projet, puis relancer les étapes 2 et 3 avec `--viewed-only` : chaque passe ajoute des exemples relus et améliore le modèle.

## Exemples

Livre numérisé, une zone par page (bloc de texte ou de partition) :

```bash
python scripts-yolo/cropy_to_yolo.py marceau.cropy --out work/ds_marceau --viewed-only
python scripts-yolo/train.py work/ds_marceau/data.yaml --name marceau_n --no-mosaic
```

Photos sur fond, une ou plusieurs par image, validation sur des dossiers entiers :

```bash
python scripts-yolo/cropy_to_yolo.py photos.cropy pilote.cropy --out work/ds_photos --val-dirs Clustering_26.13,Clustering_26.19
python scripts-yolo/train.py work/ds_photos/data.yaml --name photos_n --epochs 150 --patience 40
```
