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
| `JT_TAB=fetch` | Start on the Get data view |
| `JT_FETCH_TEST=<folder>` | Download a small test square into the folder and open it (checks the downloader end to end) |
| `JT_POINT_TEST=<file.geojson>` | Make a point layer in that file and add points to it without clicking (checks the "New point layer" tool) |
| `JT_EXPORT_WINDOW=<kind>` | Open that Export options window at start-up: `Map`, `Snapshot`, `HighQuality`, `Turntable`, `Html`, `Obj` or `Stl` |
| `JT_OPEN=beta` | With `--screenshot`: open the Terrain details section |
| `JT_OPEN=colours` | With `--screenshot`: open Surface colour at the colour layers |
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

## Automatic builds (GitHub Actions)

- **CI** (`.github/workflows/ci.yml`) runs on every push to `main` and every pull request. On
  Windows it runs `cargo test` and builds the release `.exe`; the zipped `SODcomplex` folder
  can be downloaded from the run's page for 30 days. A second job checks that the code
  compiles for the web (`wasm32-unknown-unknown`). Until the web version is finished, compile errors
  only show as a warning and an error count in the run summary; set `WASM_MUST_PASS` to
  `"true"` in `ci.yml` once it compiles.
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
