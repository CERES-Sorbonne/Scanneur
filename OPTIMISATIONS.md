# Optimisations

Historique des optimisations de performance et de stabilite, avec le probleme
vise et la solution. Cible : traiter des corpus volumineux (plusieurs centaines
a milliers d'images scannees) sans freeze ni crash.

## 1. Import leger (aucun traitement lourd a l'ouverture)

Probleme : a l'ouverture d'un dossier, on lancait une passe OpenCV automatique
sur toutes les images (detection de coins + flou). Sur 700 images, cela decodait
tout d'un coup et faisait freeze puis crasher l'application.

Solution : `loadFolder` ne fait plus que scanner les fichiers (chemin + date de
modif). Aucun decodage OpenCV a l'import. Les coins ne sont detectes qu'au
traitement, et le flou que sur action explicite.

Fichiers : `src/lib/store.ts` (`loadFolder`).

## 2. Detection de flou a la demande et allegee

Probleme : le score de flou etait calcule pour toutes les images,
automatiquement, via une passe qui faisait aussi la detection de coins (couteux).

Solution : la detection de flou est declenchee par un bouton dedie (`detectBlur`)
et utilise une op worker `blur` qui ne calcule que la variance du Laplacien (pas
de detection de contours). Les scores ne sont calcules qu'une fois (memorises sur
chaque image).

Fichiers : `src/lib/store.ts` (`detectBlur`), `src/lib/processing.ts`
(`blurItem`), `src/lib/processor.worker.ts` (op `blur`).

## 3. Decodage des images en Rust (correctif majeur du crash)

Probleme : le decodage des images dans le worker via `createImageBitmap` fuit la
memoire sur le moteur WebView de Linux (WebKitGTK). La fuite est proportionnelle
a la resolution source, d'ou des crashs apres quelques dizaines d'images (plus
tot sur les gros fichiers). Symptome caracteristique : CPU tres bas (l'app
attendait/saturait la memoire au lieu de calculer).

Solution : le decodage (et le sous-echantillonnage) est fait nativement en Rust
avec la crate `image`, via la commande `decode_rgba(path, max_dim)`. Elle renvoie
un petit en-tete (dimensions d'origine et de sortie) suivi des pixels RGBA bruts.
Le worker ne fait plus aucun decodage d'image : il construit directement un mat
OpenCV a partir des pixels et ne s'occupe que de la geometrie (detection de
coins, correction de perspective, ajustements). Plus aucun `createImageBitmap`
dans le chemin chaud.

Benefices annexes : prise en charge du TIFF (que `createImageBitmap` ne savait
pas decoder) et sous-echantillonnage cote natif, plus rapide.

Fichiers : `src-tauri/src/lib.rs` (`decode_rgba`), `src/lib/processing.ts`
(`decodeRgba`), `src/lib/processor.worker.ts` (`decode`).

## 4. Dependances Rust optimisees meme en dev (correctif majeur de lenteur)

Probleme : `npm run tauri dev` compile le code Rust sans optimisations. Le
decodage JPEG de la crate `image` y est environ 10 a 50 fois plus lent, rendant
le traitement tres lent malgre le decodage natif.

Solution : `[profile.dev.package."*"] opt-level = 3` dans `Cargo.toml`. Toutes les
dependances (dont `image`) sont compilees optimisees meme en dev, tandis que
notre propre code Rust reste debuggable. Le premier rebuild est plus long (les
dependances se recompilent une fois), puis tout est rapide.

Fichiers : `src-tauri/Cargo.toml`.

## 5. Detection des coins et warp en une seule passe

Probleme : traiter une image non recadree decodait l'image deux fois (une fois
pour detecter les coins, une fois pour appliquer la transformation).

Solution : l'op worker `process` accepte un `detectOpts` optionnel. Quand aucun
coin n'est connu, elle detecte les coins sur le mat deja decode, applique le warp
dans la foulee, et renvoie les coins detectes (stockes ensuite sur l'image pour
garder la vue detail coherente). Un seul decodage par image.

Gain : environ 30 a 40 % sur le traitement des images non encore recadrees.

Fichiers : `src/lib/processor.worker.ts` (op `process`), `src/lib/processing.ts`
(`processItem`), `src/lib/store.ts` (`processAll`).

## 6. Pool de workers borne et concurrence

- Pool de Web Workers borne (`src/lib/pool.ts`) : les workers sont crees
  paresseusement jusqu'a `POOL_SIZE`, chacun traite une requete a la fois, les
  appels au-dela patientent. Cela parallelise sans saturer.
- `POOL_SIZE = min(8, max(2, hardwareConcurrency))` pour exploiter les c
  oeurs disponibles maintenant que la memoire du decodage est geree par Rust.
- Concurrence pleine (`POOL_SIZE`) pour le flou et le traitement (travail en
  resolution de travail, ~1000 px, peu gourmand).
- Concurrence reduite (2) pour l'export, qui decode en pleine resolution et est
  donc plus gourmand en memoire.
- Durcissement : si un worker meurt, le pool le detecte, rejette sa requete en
  cours et recree un worker, pour ne pas se bloquer indefiniment.

Fichiers : `src/lib/pool.ts`, `src/lib/processing.ts`, `src/lib/store.ts`.

## 7. Canvas reutilise dans le worker

Probleme : creer une `OffscreenCanvas` par image epuise les contextes graphiques
sur de longues series.

Solution : un seul canvas est reutilise (redimensionne au besoin) pour l'encodage
du resultat dans le worker.

Fichiers : `src/lib/processor.worker.ts` (`scratchCtx`).

## 8. Miniatures : cache disque persistant, lazy-load et virtual scroll

- Cache disque persistant des miniatures (`appCacheDir/thumbnails`), cle = hash
  du chemin + date de modif (et + coins + params pour la version traitee). A la
  reouverture d'un dossier deja vu, les vignettes originales sont relues du cache
  au lieu d'etre regenerees.
- Lazy-load au scroll : seules les miniatures proches du viewport sont generees,
  avec une concurrence bornee pour ne pas lire trop de fichiers a la fois.
- Virtual scrolling : la grille ne rend que les rangees visibles (plus un petit
  overscan), ce qui permet d'afficher des milliers d'images sans surcharge DOM.

Fichiers : `src/lib/thumbnails.ts`, `src/lib/store.ts` (`requestThumb`),
`src/components/GalleryGrid.vue`.

## 9. Cache des images traitees

Le resultat du traitement est mis en cache disque, cle = chemin + date de modif
+ coins + params. Reouvrir et relancer un traitement identique ne recalcule pas
les images deja traitees (elles ne repassent meme pas par le worker).

Fichiers : `src/lib/processing.ts` (`processItem`), `src/lib/thumbnails.ts`.

## 10. Resolution de travail vs pleine resolution

La detection, l'apercu et les vignettes travaillent en resolution reduite
(~1000 px) pour la vitesse. La pleine resolution n'est decodee que pour l'export
final, ou la qualite compte.

Fichiers : `src/lib/processing.ts` (`WORK_MAX`), `src-tauri/src/lib.rs`
(`decode_rgba` avec `max_dim`).

## 11. Tout le traitement d'image en Rust, opencv.js supprime

Probleme : opencv.js (15 Mo) etait charge sur le thread principal pour un simple
badge, puis une fois par worker (jusqu'a 8 instances WASM). Chaque operation
envoyait les pixels bruts par IPC au worker, et l'apercu (OpenCV) et l'export
(imageproc) etaient deux implementations distinctes.

Solution : detection (Canny, contours, Douglas-Peucker, rectangle minimal,
segmentation par saturation), rendu, flou, vignettes et scan du dossier sont des
commandes Rust (`src-tauri/src/detect.rs`, `render.rs`, `imaging.rs`). Le worker,
le pool et opencv.js sont supprimes. Apercu et export partagent `render::transform`.

Ecarts volontaires avec OpenCV, mesures sur des scans synthetiques a coins connus :
- Canny reecrit comme OpenCV (gradient L1, sans flou interne) : celui d'imageproc
  perdait les bords peu contrastes.
- Douglas-Peucker ferme decoupe entre deux points eloignes (celui d'imageproc
  gardait toujours le premier point du contour comme sommet).
- Le quadrilatere est rentre de la marge ajoutee par la dilatation (2 px par
  iteration a 1000 px, soit ~35 px en pleine resolution en Permissive).
- Le preset couleur est rejete si Otsu ne separe pas deux niveaux de saturation
  nettement distincts (sinon il recadrait du bruit sur une page grise).

Erreur max des coins (image de 4000 px), cascade : 7 px contre 12 a 33 px avant.

## 12. Image de travail en cache disque

Chaque fichier est decode en pleine resolution une seule fois : une image de
travail de 1000 px (JPEG q95) est ecrite dans le cache et sert ensuite a la
vignette, la detection, l'apercu et le traitement. L'analyse du flou, qui decode
deja l'original, l'ecrit au passage.

## 13. Cles de cache 64 bits, calculees apres la detection

Le cache des images traitees etait indexe avant la detection automatique (coins
`null`), puis les coins detectes etaient stockes : chaque appel suivant (export
en qualite de travail, retraitement, projet rouvert) ratait le cache et refaisait
tout. La cle est maintenant calculee avec les coins finaux, en FNV-1a 64 bits
(chemin + mtime + taille + parametres) au lieu d'un hash 32 bits.

## 14. Export : sens de la projection, encodeur SIMD, LUT, profil dev

- La projection passee a `warp_into` etait inversee : l'export pleine resolution
  sortait noir ou decale des que le cadre n'etait pas l'image entiere.
- Encodage JPEG via `jpeg-encoder` (SIMD) au lieu de l'encodeur de `image`, qui
  representait ~55 % du temps d'export.
- Luminosite/contraste par table de 256 valeurs (3x plus rapide), sautee si neutre.
- `[profile.dev] opt-level = 1` : le code generique des dependances (encodage,
  warp, filtres) est compile dans notre crate et suivait son niveau 0, d'ou un
  export ~7x plus lent en `tauri dev` qu'en release.
- Concurrence de l'export pleine resolution divisee par 2 (memoire).

## 15. Mesure du flou

Variance du Laplacien par tuiles de 128 px, 90e percentile, en demi-resolution
pour les grands scans (au lieu de l'image entiere a 1000 px). A 1000 px un flou
de 2 a 4 px etait invisible (score toujours au-dessus du seuil) ; a pleine
resolution le bruit du capteur faussait le score. Seuil par defaut : 300.
Les scores des projets v1 sont ignores a l'ouverture.

## Pistes restantes

- Le cache disque n'est jamais purge (une entree par combinaison coins/params).
- Binarisation N&B sans controle dans l'interface ; a l'export, preferer PNG ou
  TIFF G4 au JPEG pour du noir et blanc.
- Decodage JPEG reduit (DCT 1/2, 1/4) pour produire l'image de travail plus vite.
- Option "rectangle oriente" pour les scanners a plat (pas de perspective reelle).
