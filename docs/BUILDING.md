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

## The web app

The same source builds for the browser as WebAssembly. Everything that differs between the
Windows program and the web app is in `src/platform.rs` (files, file dialogs, background work,
the clock, ZIP downloads); on Windows each of its functions is the plain std or rfd call. The
browser-only work is in `src/web.rs` (network downloads with `fetch`, MP4 encoding with the
browser's WebCodecs encoder, pauses that keep the page responsive) and `src/mp4.rs` (the MP4
file writer). `main.rs` has a Windows `main` and a web `main`, which starts eframe's
`WebRunner` on the canvas `#sodcomplex` in `web/index.html`.

What you need besides Rust: the WebAssembly target and the `wasm-bindgen` tool **of the same
version as the `wasm-bindgen` crate in `Cargo.lock`** (0.2.130 at the time of writing):

```text
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.130 --locked
```

(Or download the prebuilt tool from the wasm-bindgen project's GitHub releases; building it
needs a C compiler.) Then:

```text
set CARGO_PROFILE_RELEASE_STRIP=false
cargo build --release --target wasm32-unknown-unknown
wasm-bindgen --target web --no-typescript --remove-name-section --remove-producers-section ^
    --out-dir site target\wasm32-unknown-unknown\release\sodcomplex.wasm
copy web\index.html site\
copy assets\sodsymbol.png site\
```

`CARGO_PROFILE_RELEASE_STRIP=false` keeps the section wasm-bindgen reads to see which
WebAssembly features are used; `--remove-name-section` then makes the file small again.
wasm-bindgen also writes `site/snippets/` (the small JavaScript helper for the video encoder);
publish it with the rest. Serve the `site` folder with any static web server (a page opened as
`file://` can't load WebAssembly), for example `python -m http.server -d site`.

The result is `sodcomplex_bg.wasm` (about 10 MB, with every sample) and a small
`sodcomplex.js` that loads it. How the browser differs:

- files the person opens (picked or dropped) are kept in memory under `/web/<name>` and found
  by file name from any path in a project or script; every save is a download under its file
  name; several files saved together come as one ZIP; the autosave goes to the browser's
  local storage;
- the background workers run at the start of the next frame (a web page has one thread);
  rayon runs on that thread; films render a frame at a time with a pause between;
- Get data fetches tiles, GMRT and the place search with `fetch` (each source allows reads
  from other sites), stores them where the tile cache would be, and lays them out with the
  same code;
- labels use egui's built-in font (a page can't read the computer's fonts);
- the address takes `#preset=<key>`, `#code=<URL-encoded code>` (run once the start-up scene
  is ready) and `#test=getdata` (a 15 km elevation download, as `JT_FETCH_TEST`).

### Publishing on GitHub Pages

`.github/workflows/pages.yml` (on the `web` branch) does the steps above on GitHub's Linux
runners on every push to `web` (it reads the wasm-bindgen version from `Cargo.lock`) and
deploys the `site` folder. Turn it on once:

1. Settings → Pages → Source: **GitHub Actions**;
2. Settings → Environments → github-pages → Deployment branches and tags: add `web`.

It can also be started by hand (Actions → Web app on GitHub Pages → Run workflow).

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
| `JT_TAB=fetch` | Start on the Get data view |
| `JT_FETCH_TEST=<folder>` | Download a small test square into the folder and open it (checks the downloader end to end) |
| `JT_POINT_TEST=<file.geojson>` | Make a point layer in that file and add points to it without clicking (checks the "New point layer" tool) |
| `JT_EXPORT_WINDOW=<kind>` | Open that Export options window at start-up: `Map`, `Snapshot`, `HighQuality`, `Turntable`, `Html`, `Obj` or `Stl` |
| `JT_OPEN=beta` | With `--screenshot`: open the Terrain details section |
| `JT_OPEN=objects` | With `--screenshot`: open the 3D objects section, with the first object chosen |
| `JT_PREVIEW=1` | Open the Export preview window at start-up |
| `JT_TRACE=1` | Print start-up progress to the console |

Optional runtime extra: turntable films saved as **MP4** are encoded by calling R
(`Rscript`) with the `av` package. GIFs and PNG frames need nothing extra.

## Tests

```text
cargo test                       # the unit tests (about 20; around ten seconds)
cargo test -- --ignored          # only the ignored ones: slow reports, online checks, generators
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

## Packaging a release

1. `cargo build --release`
2. Copy `target\release\sodcomplex.exe` to `SODcomplex\SODcomplex.exe` and add a README for
   users.
3. Zip the `SODcomplex` folder, keeping forward-slash paths such as
   `SODcomplex/SODcomplex.exe`.

The program keeps nothing beside itself. It writes:

- autosaves to `Documents\SODcomplex\autosave_sodcomplex.R`;
- downloaded map tiles to a cache folder, `%TEMP%\sodcomplex_tiles`;
- everything else only where the person chooses.
