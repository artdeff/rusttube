# RustTube

Client YouTube natif, léger et rapide écrit en **Rust** avec **egui/eframe** (backend OpenGL `glow`), **libmpv** intégré (décodage matériel GPU), **yt-dlp**, **flux RSS** locaux et **SponsorBlock**.

Conçu pour consommer nettement moins de **RAM** et de **CPU** qu'un navigateur web classique (indicateur RAM en temps réel intégré dans la barre supérieure).

## Fonctionnalités

- **Interface inspirée de YouTube (Dark Mode)** : barre de recherche centrée, barre latérale pliable, grille responsive de miniatures, page de lecture avec vidéo similaire (« À suivre ») et mode Théâtre / Plein écran.
- **Lecteur vidéo intégré (`libmpv` + OpenGL)** :
  - Décodage matériel GPU (`hwdec=auto-safe`) activable/désactivable.
  - Contrôles complets : lecture/pause, barre de progression interactive avec tampon cache, volume/muet, vitesse (`0.5x` à `2x`).
  - **Sélecteur de qualité** à la volée (`Auto`, `4K`, `1440p`, `1080p`, `720p`, `480p`, `360p`) sans perdre la position de lecture.
  - **Mode Audio seul** (idéal pour la musique / podcasts et une consommation minimale).
- **SponsorBlock intégré** : saut automatique configurable par catégorie (`sponsor`, `selfpromo`, `interaction`, `intro`, `outro`, `preview`, `music_offtopic`, `filler`), segments colorés sur la barre de progression et bouton « Annuler » après un saut.
- **Abonnements 100 % locaux (sans compte Google)** :
  - Agrégation rapide via les flux RSS officiels de YouTube.
  - Ajout manuel par `@handle`, URL YouTube ou identifiant `UC...`.
  - Import multi-format : **YouTube Takeout (CSV)**, **OPML**, **FreeTube / NewPipe (JSON)**.
  - Export en **OPML** ou **JSON**.
- **Historique local** : sauvegarde automatique de la position de lecture (reprise exacte avec barre rouge sur les miniatures), filtrage interne, suppression individuelle ou totale.
- **Faible empreinte mémoire** : cache LRU borné pour les miniatures (redimensionnées avant upload GPU), chargement dynamique de `libmpv-2.dll`, zéro moteur JavaScript.

## Prérequis (Windows)

- **Rust** (`stable-x86_64-pc-windows-msvc`) + Visual Studio Build Tools (C++)
- **yt-dlp** dans le `PATH` (recommandé : `winget install yt-dlp.yt-dlp`)
- **`libmpv-2.dll`** placé dans `./libs/libmpv-2.dll` (ou à côté de `rusttube.exe` ou dans le `PATH`)

Un script PowerShell automatise le téléchargement de `libmpv-2.dll` et la vérification de `yt-dlp` :

```powershell
.\scripts\setup-windows.ps1
```

## Compilation et lancement

```powershell
cargo build --release
Copy-Item .\libs\libmpv-2.dll .\target\release\libmpv-2.dll
.\target\release\rusttube.exe
```

### Diagnostic headless (`--self-test`)

```powershell
.\target\release\rusttube.exe --self-test
```

Vérifie `libmpv`, `yt-dlp`, la recherche YouTube et l'API SponsorBlock.

## Raccourcis clavier

| Touche | Action |
|---|---|
| `/` | Focus sur la barre de recherche |
| `Espace` / `K` | Lecture / Pause |
| `←` / `→` | Reculer / Avancer de 5 s |
| `J` / `L` | Reculer / Avancer de 10 s |
| `↑` / `↓` | Augmenter / Diminuer le volume |
| `M` | Muet / Son |
| `F` / double-clic | Plein écran |
| `T` | Mode théâtre |
| `Échap` | Quitter le plein écran |

## Architecture

- `src/mpv_ffi.rs` : chargement dynamique (`libloading`) de `libmpv` API v2 sans dépendre de LLVM/bindgen.
- `src/player.rs` : contexte de rendu OpenGL `mpv` → FBO offscreen → blit dans `egui_glow`.
- `src/youtube.rs` : API InnerTube (recherche, accueil, chaînes, vidéos similaires), fallback `yt-dlp`, flux RSS YouTube et résolution de flux vidéo/audio.
- `src/sponsorblock.rs` : client asynchrone SponsorBlock.
- `src/storage.rs` : persistance JSON atomique (abonnements, historique, paramètres) + import/export CSV/OPML/JSON.
- `src/thumbnails.rs` : cache LRU asynchrone de miniatures redimensionnées.
- `src/ui/` : composants d'interface YouTube Dark Mode.

## Licence

MIT — voir [LICENSE](LICENSE).
