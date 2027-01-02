# Building, running and packaging SODcomplex

## What you need

- **Rust**, stable, 2021 edition, from <https://rustup.rs>. On Windows the default toolchain
  (`x86_64-pc-windows-msvc`) is the one to use. It needs the Microsoft C++ Build Tools, which
  rustup offers to install.
- An internet connection for the first build, so cargo can download the dependencies pinned
  in `Cargo.lock`.
- Nothing else. There are no C libraries, code generators or build scripts. The sample data
  and presets in `assets/`, the help text and the web viewer template are compiled into the
  executable with `include_bytes!` and `include_str!`, so the program runs as a single file.

The program is written for Windows 10/11. The code also compiles on macOS and Linux (egui
and the file dialogs are cross-platform), with two exceptions: the downloader calls Windows'
`curl.exe` to fetch tiles, and opening saved files uses the system's "open" command. The
fonts used for labels are found in `C:\Windows\Fonts` or the usual macOS/Linux font folders
(see `text.rs`), with a built-in bitmap font as the fallback.

## Build

```text
cargo build --release          # optimised: target\release\sodcomplex.exe
cargo build                    # quicker to build, still fast to run: target\debug\sodcomplex.exe
```

The debug profile uses `opt-level = 2` for the program and `opt-level = 3` for its
dependencies, because the software renderer and shading are too slow without optimisation.
The release profile uses fat LTO, one codegen unit, `panic = "abort"`, no debug symbols and
`strip = true`. It builds the dependencies for size (`opt-level = "s"`) and the program
itself for speed. In a release build `main.rs` sets `windows_subsystem = "windows"`, so no
console window opens behind the program.

### Toolchain note (Windows GNU)

On the `x86_64-pc-windows-gnu` toolchain, linking needs the MinGW import library
`libshlwapi.a`. One of the window toolkit's dependencies asks for it. Some GNU installs
don't include it, and the link then fails with `ld: cannot find -lshlwapi`. You can fix
this in any of three ways:

- use the MSVC toolchain (`rustup default stable-x86_64-pc-windows-msvc`);
- install a full MinGW-w64, for example from MSYS2;
- point the linker at a folder holding a `libshlwapi.a`:
  `set RUSTFLAGS=-L native=C:\path\to\folder`.

## Run

Double-click `sodcomplex.exe`, or start it from a terminal. It opens on the "Kayira (Starting
Scene)" preset.

Command-line options (all optional):

| Option | Effect |
|---|---|
| `<file> ...` | Open these files at start-up: elevation data first, then vector layers on top of it (the same as dropping them on the window) |
| `--script <file.R>` | Run this project or script after start-up, as if it were pasted into the code box and Run were pressed |
| `--screenshot <file.png>` | Wait until every background job has finished (the map, clouds, the script, its pending saves, a download), save a picture of the whole window, and quit. Used for automatic checks; the window stays in the background |

Environment variables used by the automatic checks:

| Variable | Effect |
|---|---|
| `JT_WIZARD="wizard;example redlake;tab 1;Light 2"` | With `--screenshot`: start on the start page and take these steps in turn (`splash`, `wizard`, `full`, `tab n`, `example key`, `make lat lon km name`, `undo`, `shade n`, `cover percent`, `sharp percent`, `rocksharp percent`, `title words`, `save file`, `open file`, `labels`, or a group of choices and its number; see `wiz_script`) |
| `JT_TAB=fetch` | Start on the Get data view |
| `JT_FETCH_TEST=<folder>` | Download a small test square into the folder and open it (checks the downloader end to end) |
| `JT_POINT_TEST=<file.geojson>` | Make a point layer in that file and add points to it without clicking (checks the "New point layer" tool) |
| `JT_EXPORT_WINDOW=<kind>` | Open that Export options window at start-up: `Map`, `Snapshot`, `HighQuality`, `Turntable`, `Html`, `Obj` or `Stl` |
| `JT_OPEN=beta` | With `--screenshot`: open the Terrain details section |
| `JT_OPEN=colours` | With `--screenshot`: open Surface colour at the colour layers |
| `JT_OPEN=mist` | With `--screenshot`: open the Mist and haze section |
| `JT_OPEN=scene` | With `--screenshot`: open Change 3D scene and camera at the base's settings |
| `JT_OPEN=objects` | With `--screenshot`: open the 3D objects section, with the first object chosen |
| `JT_ABOUT=1` | Open the About window at start-up |
| `JT_PREVIEW=1` | Open the Export preview window at start-up |
| `JT_TRACE=1` | Print start-up progress to the console, how long each picture of the 3D view took, and when the window's own work took over 15 ms |

Turntable films saved as **MP4** are encoded inside the program (H.264 by the pure-Rust
`rusty_h264-encoder` crate, wrapped in an .mp4 by `mp4.rs`), on the desktop and in the browser
alike. Nothing extra needs to be installed.

## Tests

```text
cargo test                       # the unit tests (about 20; around ten seconds)
cargo test -- --ignored          # only the ignored ones: slow reports, online checks, generators
```

To see how long the slow steps take (shadows, colour layers, the 3D view), and that a change to
them leaves the pictures exactly as they were, keep the results from before the change and check
the ones after it against them (see `src/speed.rs`):

```text
JT_SPEED_KEEP=/tmp/before  cargo test --release speed -- --ignored --nocapture    # before (the folder must exist)
JT_SPEED_CHECK=/tmp/before cargo test --release speed -- --ignored --nocapture    # after
```

What the tests cover:

- **script.rs**: every built-in preset runs without errors (`every_preset_runs_cleanly`); a
  preset hands its 2D map settings to the panel; the presets use only the terrain filters, and
  an older project naming the earlier terrain detail still runs, with a note
  (`presets_use_the_terrain_filters`).
- **shade.rs**: ray_shade's sun search matches the bisection in rayshader's C++
  (`matches_rayshade_cpp_bisection`).
- **beta.rs**: the filter stack's text form round-trips; every filter changes the land and
  keeps it finite; limits keep a filter where they say; erosion only cuts down and keeps
  missing cells (`timing` and `ao_stats` are ignored reports).
- **objects.rs**: every sample model stands on the ground exactly 1 tall; OBJ files load and
  objects round-trip to code; the sample scene places every kind.
- **raster.rs**: the blend-mode formulas. **clouds.rs**: cloud noise is continuous across
  cells. **detail.rs**: terrain details give the same result each time.
- **render3d.rs**: a click on the 3D view finds the right ground even with a narrow field of
  view.
- **strata.rs**: the rock layers meet where the picture round the base starts and ends, change with
  the pattern number, and work on round and flat models.
- **vector.rs**: UTM round trips, GeoJSON and WKT reading, natural breaks, polygon coverage,
  the distance transform, and point layers that are made, saved and read back.
- **terrain.rs** (`pack_tests`): the packed samples unpack within 5 cm of the original
  GeoTIFFs. The originals (`assets/<sample>.tif.gz`) aren't part of this repository, so the
  test skips any that are missing.
- **fetch.rs**: download squares are whole cells in their UTM zone; the GeoTIFFs written can
  be read back and line up; every download gets its attribution file. `kayira_matches_the_workbench`
  and `gmrt_large_square` are ignored by default because they go online.
- **export_html.rs**: base64 matches the standard; the page holds the camera, framing and
  markers, needs no outside files, and carries a valid gzip stream.
  `write_sample_page` (ignored) writes `target/sample_scene.html` beside
  `target/sample_scene_app.png`, the program's own render of the same view, so the web
  viewer can be compared with the program by eye.

### Remaking the packed samples

The built-in elevation data is stored as `assets/<name>.sodem.gz` (see
DATA_AND_FORMATS.md). To add or replace a sample:

1. Put its GeoTIFF, gzip-compressed, at `assets/<name>.tif.gz`.
2. Add `("<name>", "Display name")` to `SAMPLES` in `terrain.rs`. Add an `include_bytes!`
   constant, a branch in `builtin()` and a line in `sample_info()`. Create an empty
   `assets/<name>.sodem.gz` so the first build compiles.
3. Run `cargo test make_compact_samples -- --ignored`. This writes the `.sodem.gz` for every
   original present.
4. To make it a preset, add `assets/presets/<name>.R` (a project using
   `use_heightmap(sample = "<name>")`) and a line in `PRESETS`.

## Web version

The same program also runs in a web browser, compiled to WebAssembly with
[trunk](https://trunkrs.dev). `index.html` and `Trunk.toml` at the top of the repository
describe the page, and `web/build.sh` builds the site into `dist/` in two versions:

- **threaded** (the top of the site): Web Workers share the program's memory, so the
  background jobs run off the page's own thread and use every CPU core, as on the desktop.
  Browsers allow shared memory only on "cross-origin isolated" pages. GitHub Pages can't send
  the two headers that need, so `web/coi-sw.js`, a small service worker, adds them: the first
  visit registers it and reloads once. This build needs a nightly toolchain, because the
  standard library is rebuilt with atomics.
- **single-threaded** (`st/`): for browsers where that doesn't work (no service workers, for
  example in some private windows). The page switches to it by itself. Here background jobs
  run on the page's own thread, so the page pauses while a big job works.

```text
rustup target add wasm32-unknown-unknown
rustup toolchain install nightly --component rust-src --target wasm32-unknown-unknown
cargo install --locked trunk          # or download trunk from its GitHub releases
web/build.sh                          # the site, in dist/ (serve it with any static server)
trunk serve --release                 # quick single-threaded try-out at http://127.0.0.1:8080
```

The workflow `.github/workflows/pages.yml` runs `web/build.sh` and publishes the site on
GitHub Pages at every push to `main`. Turn it on once in the repository's Settings > Pages >
Build and deployment > Source: "GitHub Actions".

What differs in the browser:

- **Files.** The browser has no file system, so `vfs.rs` keeps every file in the browser's
  storage (IndexedDB), with the same functions as `std::fs`. Nothing is kept only in memory:
  each file written is stored at once (from the page's next frame, for files written on a
  worker), and every kept file is loaded again before the program starts (`vfs::load_kept`),
  except the fetched tiles under `/tmp/sodcomplex_tiles/`, which are loaded when a download
  needs them (`vfs::restore`). So a saved project that names a downloaded elevation or imagery
  file finds it after the tab is closed or reloaded. The page asks the browser to keep the
  storage (`navigator.storage.persist`), and warns before the tab closes while work is not yet
  autosaved or a file is still being stored.
  In Chrome and Edge the person can choose a save folder (File menu, Get data, Export): what
  would be downloaded is then written into that folder with the File System Access API, and
  the folder's handle is kept in IndexedDB so it is remembered next visit. Files the person opens (with a button or by dropping them on the
  page) go under `/uploads/`. Anything written under `/downloads/`, or to any path outside
  the four folders (`/uploads/`, `/downloads/`, `/local/`, `/tmp/`), such as
  `save_png(map, "map.png")` in code, is handed to the browser as a download. The autosave goes
  under `/local/` (off by default; when ticked, every minute in the browser). `dialog.rs` stands in for
  `rfd`: save dialogs answer with a `/downloads/` path at once, and open dialogs show the
  browser's file chooser. Because the browser hands the file over later, the app collects it
  on a later frame (`take_picked`) and does what the button would have done, matched on the
  dialog's title or first filter name (`JApp::picked`). A new open dialog needs a line there.
- **Threads** (`threads.rs`). In the threaded build, `pipeline::Worker` runs each worker on its
  own Web Worker, `vfs::spawn` runs exports on a task worker, and both use a rayon pool of one
  worker per core. The heavy steps the page itself waits for (terrain details, raised layers,
  building and drawing the 3D view) go through `threads::blocking`, which runs them on a
  second pool while the main thread waits. The browser doesn't let the main thread block, so
  locks shared with workers are taken with `PLock::plock` (it spins instead), and workers are
  woken with `threads::Signal`. Workers can't reach the page, so their downloads wait in
  `vfs` until the page hands them over on its next frame.
- **Get data in the browser:** the page fetches the tiles (or the GMRT grid) itself with the
  browser's `fetch` (`web::fetch_all`, from `fetch::wanted`) into the kept cache under
  `/tmp/`, then the usual download steps run over them in the background; `fetch_one` there
  only checks what arrived. Map tiles and the place search are fetched the same way. Each
  source must allow cross-origin requests (CORS); a source that refuses the page shows as
  "couldn't be fetched".
- **Not yet in the browser:** MP4 turntables (they need R), and opening exported files
  in a viewer. Turntable frames and website folders download one file at a time.

## Automatic builds (GitHub Actions)

- **CI** (`.github/workflows/ci.yml`) runs on every push to `main` and every pull request. On
  Windows it runs `cargo test` and builds the release `.exe`; the zipped `SODcomplex` folder
  can be downloaded from the run's page for 30 days. A second job checks that the code
  compiles for the web (`wasm32-unknown-unknown`) and fails if it doesn't
  (`WASM_MUST_PASS` in `ci.yml`).
- **Release** (`.github/workflows/release.yml`) runs when a tag starting with `v` is pushed,
  for example `git tag v1.28 && git push origin v1.28`, or by hand from the Actions tab with a
  tag name. It runs the tests, builds the `.exe`, and attaches `SODcomplex-<tag>-windows.zip`
  and `SODcomplex-<tag>.exe` to the GitHub Release for that tag, creating it if needed.

## Packaging a release by hand

1. `cargo build --release`
2. Copy `target\release\sodcomplex.exe` to `SODcomplex\SODcomplex.exe` and add a README for
   users.
3. Zip the `SODcomplex` folder, keeping forward-slash paths such as
   `SODcomplex/SODcomplex.exe`.

The program keeps nothing beside itself. It writes:

- autosaves to `Documents\SODcomplex\autosave_sodcomplex.R`;
- downloaded map tiles to a cache folder, `%TEMP%\sodcomplex_tiles`;
- everything else only where the person chooses.
