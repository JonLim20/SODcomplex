# SODcomplex

Spatial Optical Diorama (SOD) is a lightweight GIS for rapid real-world terrain modelling and
for making compelling graphics and animations. It's a standalone desktop program, a single
executable with nothing to install. It turns an elevation grid into:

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
a thread pool and the native file dialogs.

## Quick start

```text
1. Install Rust:      https://rustup.rs  (on Windows, the default MSVC toolchain)
2. Get the code:      git clone <this repository>, then cd into it
3. Build:             cargo build --release
4. Run:               target\release\jtech3d.exe
```

The executable is called `jtech3d.exe` (the crate's original internal name). Rename it to
`SODcomplex.exe` to share it. The first build downloads the dependencies listed in
`Cargo.lock` from crates.io and takes a few minutes. [docs/BUILDING.md](docs/BUILDING.md)
covers toolchains, tests, command-line options and packaging.

## Documentation

| Document | What it explains |
|---|---|
| [docs/BUILDING.md](docs/BUILDING.md) | Building, running, command-line options and test hooks, the tests, packaging a release, toolchain notes |
| [docs/HOW_IT_WORKS.md](docs/HOW_IT_WORKS.md) | The architecture: how data flows from a file to the 2D map, the 3D view and the exports; threads, caching, projects, presets, the panel ↔ code round trip |
| [docs/MODULES.md](docs/MODULES.md) | Every source file: what it holds and its main types and functions |
| [docs/RENDERING.md](docs/RENDERING.md) | The algorithms: 2D shading, water, clouds, colour layers, terrain detail and erosion, the 3D renderer and its camera, high-quality renders, the HTML viewer |
| [docs/DATA_AND_FORMATS.md](docs/DATA_AND_FORMATS.md) | Files read and written: elevation, rasters, vectors, projects, the packed sample format, GeoTIFF output, attribution files, the web page; the downloader and its sources |
| [docs/SCRIPTING.md](docs/SCRIPTING.md) | The code box language: syntax, values, how a script turns into changes in the window, and how to add a command |
| [src/help.txt](src/help.txt) | The full command reference (shown by `help()` in the program) |

## Repository layout

```text
Cargo.toml, Cargo.lock    the crate (named "jtech3d") and its exact dependency versions
src/                      all program code (Rust), plus help.txt and viewer.html, which
                          are compiled into the program with include_str!
assets/*.sodem.gz         the built-in sample elevation data in a compact format (see
                          DATA_AND_FORMATS.md), compiled in with include_bytes!
assets/presets/*.R        the sample presets: a whole project for each sample
assets/sodsymbol.png      the SODcomplex logo (256 px), compiled in as the window icon
                          and menu-bar mark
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
