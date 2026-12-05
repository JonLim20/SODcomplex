# SODcomplex

Spatial Optical Diorama (SOD) is a lightweight GIS for rapid real-world terrain modelling and
for making compelling graphics and animations. **This is the `web` branch: the web app**, the
whole program running in a browser page and published on GitHub Pages. The same source also
builds the Windows program (`cargo build --release`), as on the `main` branch. It turns an
elevation grid into:

- a shaded 2D map, made with sun shading, cast shadows, ambient occlusion, water, colour
  layers, contours, rasters, vector layers, a scale bar, a north arrow and a key;
- a 3D diorama: the terrain on a solid base, with water, clouds, points and floating labels;
- pictures, high-quality ray-traced renders, turntable films (MP4, GIF or PNG frames), 3D
  models (OBJ, STL) and a self-contained interactive web page (Export as HTML).

It also downloads elevation data (30 m AWS Terrain Tiles, or GMRT for land and sea floor) and
satellite imagery (Sentinel-2 cloudless, USGS) for any square of the earth. A small R-like
code box mirrors every panel setting. Its function names follow R's *rayshader* package, so
recipes such as
`hm |> sphere_shade() |> add_shadow(ray_shade(hm), 0.5) |> plot_3d(hm, zscale = 30)` run as
written.

The program is written in Rust. Shading, the 3D software rasterizer, GeoTIFF
georeferencing and writing, the vector readers (GeoJSON, shapefile, KML, GPX), the script interpreter and the WebGL viewer are all its own code.
Its only libraries are the window toolkit (egui/eframe), image and TIFF codecs, compression,
a thread pool and the native file dialogs (and, for the web app, the browser bindings).

## The web app

Open the site (`https://<user>.github.io/<repository>/`) in Chrome, Edge, Firefox or Safari.
Everything the Windows program does works in it:

- Files you open (File → Open, the panel's buttons, or dropped on the page) stay in the
  browser; nothing is uploaded. Pick a project together with the data and paintings it uses,
  and a shapefile's .shp together with its .dbf and .prj: the page can only read the files it
  is given, and finds them by name.
- Every save is a download. Saves made of several files come as one ZIP: an OBJ with its .mtl
  and .png, PNG film frames, a website folder, or a project with its paintings. The browser may
  ask once to allow several downloads in a row.
- Get data downloads elevation, GMRT and imagery tiles straight from their servers (all of
  them allow it), lays them out and saves them as GeoTIFFs, as the Windows program does.
- MP4 films are made by the browser's own video encoder (the Windows program uses R).
- The autosave is kept in the browser's storage for the site; File → Open the last autosave
  brings it back.
- The address can open a preset and run code: `…/#preset=tasikkenyir`, or
  `…/#code=render_snapshot(%22view.png%22)` (the code URL-encoded).

Differences you may notice: a web page has one thread, so heavy settings and high-quality
renders pause the page while they work (films show their progress frame by frame). Labels use
the program's built-in font, because a web page can't read the computer's fonts.

### Publishing it on GitHub Pages

1. Settings → Pages → Build and deployment → Source: **GitHub Actions**.
2. Settings → Environments → **github-pages** → Deployment branches and tags → add **web**.
   GitHub only lets the default branch publish until then.
3. Push to the `web` branch. `.github/workflows/pages.yml` builds the web app (WebAssembly)
   and publishes it; the address is on the run's page and under Settings → Pages.

A workflow on `main` that publishes the repository's files to Pages (such as
`static.yml`) would replace the web app each time `main` is pushed, so keep Pages publishing
only from this branch.

## Quick start (the Windows program)

```text
1. Install Rust:      https://rustup.rs  (on Windows, the default MSVC toolchain)
2. Get the code:      git clone <this repository>, then cd into it
3. Build:             cargo build --release
4. Run:               target\release\sodcomplex.exe
```

For the web app, see [docs/BUILDING.md](docs/BUILDING.md) ("The web app"). Rename the
executable `SODcomplex.exe` to share it. The first build downloads the dependencies listed in
`Cargo.lock` from crates.io and takes a few minutes. [docs/BUILDING.md](docs/BUILDING.md)
covers toolchains, tests, command-line options and packaging.

## Documentation

| Document | What it explains |
|---|---|
| [docs/BUILDING.md](docs/BUILDING.md) | Building, running, command-line options and test hooks, the tests, packaging a release, toolchain notes |
| [docs/HOW_IT_WORKS.md](docs/HOW_IT_WORKS.md) | The architecture: how data flows from a file to the 2D map, the 3D view and the exports; threads, caching, projects, presets, the panel ↔ code round trip |
| [docs/MODULES.md](docs/MODULES.md) | Every source file: what it holds and its main types and functions |
| [docs/RENDERING.md](docs/RENDERING.md) | The algorithms: 2D shading, water, clouds, colour layers, terrain details (the filter stack), the 3D renderer and its camera, high-quality renders, the HTML viewer |
| [docs/DATA_AND_FORMATS.md](docs/DATA_AND_FORMATS.md) | Files read and written: elevation, rasters, vectors, projects, the packed sample format, GeoTIFF output, attribution files, the web page; the downloader and its sources |
| [docs/SCRIPTING.md](docs/SCRIPTING.md) | The code box language: syntax, values, how a script turns into changes in the window, and how to add a command |
| [src/help.txt](src/help.txt) | The full command reference (shown by `help()` in the program) |

## Repository layout

```text
Cargo.toml, Cargo.lock    the crate (named "sodcomplex") and its exact dependency versions
src/                      all program code (Rust), plus help.txt and viewer.html, which
                          are compiled into the program with include_str!
assets/*.sodem.gz         the built-in sample elevation data in a compact format (see
                          DATA_AND_FORMATS.md), compiled in with include_bytes!
assets/presets/*.R        the sample presets: a whole project for each sample
assets/sodsymbol.png      the SODcomplex logo (256 px), compiled in as the window icon
                          and menu-bar mark

web/index.html            the web app's page (a full-page canvas the program draws into)
.github/workflows/        pages.yml builds the web app and publishes it on GitHub Pages
docs/                     the documentation
```

## Built-in sample presets

| Preset | Data |
|---|---|
| Kayira (Starting Scene) | Kayira, Zambia: 500 × 500 cells of 30 m at true proportions. The plain template the program opens on |
| Kayira, Zambia | The same data, finished as an example project |
| Ben MacDhui, Scotland | 30 m, UTM |
| Tasik Kenyir, Malaysia | 30 m, UTM |
| Red Lake, Qikertaq | Kodiak Island, Alaska, Web Mercator |
| Suungaaciq, Alaska | Prince William Sound: 100 km of land and sea floor from GMRT v4.5 at about 60 m |

## Data credits

- AWS Terrain Tiles: open data from SRTM, ASTER GDEM, ETOPO1 and others.
- GMRT (Global Multi-Resolution Topography): Ryan et al. (2009), *Geochem. Geophys. Geosyst.*
  10, Q03014, doi:10.1029/2008GC002332. From the Lamont-Doherty Earth Observatory, under
  CC BY 4.0. Not for marine navigation.
- Sentinel-2 cloudless by EOX IT Services GmbH (2024: CC BY-NC-SA 4.0; 2016: CC BY 4.0),
  containing modified Copernicus Sentinel data.
- USGS The National Map orthoimagery: US public domain.
- Downloader map tiles: OpenTopoMap (CC-BY-SA, © OpenStreetMap contributors). Place search:
  OpenStreetMap Nominatim.
- Scientific colour maps: Fabio Crameri (https://www.fabiocrameri.ch/colourmaps/).

Every download writes an attribution file beside the data with the full citation.

## Licence

MIT. See [LICENSE](LICENSE).
