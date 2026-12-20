# SODcomplex
#### A tool for making easy Spatial Optical Dioramas (SOD) for any place on this beautiful blue marble 🌍 that we call home
By Dr. Jonathan S. Lim (University of Cambridge), jl2695@cam.ac.uk

Open SODcomplex here, on your PC browser: https://jonlim20.github.io/SODcomplex/
A Windows desktop version is available here: https://github.com/JonLim20/SODcomplex/releases

3D models of landscapes are awesome. There is giddy satisfaction in recreating a place that is meaningful to you for others to enjoy. However, I have found that dioramas like these can be a hassle to create and to share. I made SODcomplex to address this. 
From within the app, you may easily grab and visualise open elevation models from anywhere in the world:

<img width="800" height="400" alt="gif1" src="https://github.com/user-attachments/assets/5ca62fec-f2a3-4298-965b-5fb468a713df" />

Alternatively, drag and drop your own elevation model in any common raster format, even very high resolution lidar data.

Low resolution elevation model? No problem! Zoom in to the scale that you want, and procedurally generate terrain details, like dunes, terracing, sediment accumulation, and fluvial erosion:

<img width="800" height="400" alt="gif2" src="https://github.com/user-attachments/assets/6f6b4116-347c-4c3c-ba52-e7756ac0f4f1" />

Terraform and move the heavens as you see fit. Control sun direction and elevation, and add life to your landscapes with procedurally generated colours and textures, 3D clouds, and also realistic reflective water. Terrain can also be coloured with satellite imagery from within the app, or with your own rasters (Just make sure they match the CRS of your elevation model!): 

<img width="800" height="400" alt="gif3" src="https://github.com/user-attachments/assets/4cdaac3d-163b-4767-bd89-dc1edb7df121" />

<img width="3220" height="900" alt="composite-before-after" src="https://github.com/user-attachments/assets/e2d3b240-be66-4882-b505-15f9bb49fcb7" />
Before and after adding terrain details, colours, and water effects
<img width="1600" height="900" alt="key" src="https://github.com/user-attachments/assets/6b137553-714c-4674-b262-c0f468cf03af" />
Generate beautiful diagrams and maps

SODcomplex is a lightweight GIS for rapid real-world terrain modelling and
for making compelling graphics and animations. Originally conceived as a UI version of the excellent R package [rayshader](https://www.rayshader.com/) rebuilt in Rust, I have expanded it to have many additional useful features. It is a powerful science communication tool that anyone can use, 
especially students, educators, and researchers of all geographical information systems (GIS) skill levels. It's usable via your browser, and as standalone Windows program, a single executable with nothing to install. It is lightweight and only utilises the user's CPU, so is usable on most personal computers. It turns a raster elevation grid into:

- a shaded 2D map, made with sun shading, cast shadows, ambient occlusion, water, colour
  layers, contours, rasters, vector layers, a scale bar, a north arrow and a key;
- a 3D diorama-- the terrain on a solid base, with water, clouds, points, floating labels, and
  3D objects (single models and procedurally spread forests, rocks, etc);
- manipulate the diorama with an easy-to-use interface, or as code within an in-app terminal
- procedurally generate terrain details and colours, to make lower resolution elevation models look exactly how you want
- allows for automatic terrain generation! Select a geographical area, and attach reference pictures if desired-- the app will generate a prompt for your LLM of choice to help process the scene for you
- pictures, high-quality ray-traced renders, turntable films (MP4, GIF or PNG frames), 3D
  models (OBJ, STL) and a self-contained interactive web page (Export as HTML) for sharing with others, as a standalone file or hosted on a website.

You may use your own spatial data in the form of rasters and vectors, but it also capable of downloading elevation data (30 m AWS Terrain Tiles, or GMRT for land and sea floor) and
satellite imagery (Sentinel-2 cloudless, USGS) for any square of the earth. A small R-like
code box mirrors every panel setting. Many of its function names follow R's *rayshader* package, so
recipes such as
`hm |> sphere_shade() |> add_shadow(ray_shade(hm), 0.5) |> plot_3d(hm, zscale = 30)` run as
written.


## Use it

- **In your browser:** <https://jonlim20.github.io/SODcomplex/> (nothing to install; the
  first visit downloads about 10 MB).
- **On Windows:** download `SODcomplex.exe` from the
  [Releases](https://github.com/JonLim20/SODcomplex/releases) page and run it. It works
  offline.

## Data and services, and how to credit data used in your scenes

If you use the in-app spatial data browser to get elevation or satellite data, every download writes an attribution file beside the data with the full citation.

- AWS Terrain Tiles: open data from SRTM, ASTER GDEM, ETOPO1 and others.
- GMRT (Global Multi-Resolution Topography): Ryan et al. (2009), *Geochem. Geophys. Geosyst.*
  10, Q03014, doi:10.1029/2008GC002332. From the Lamont-Doherty Earth Observatory, under
  CC BY 4.0. Not for marine navigation.
- EOxCloudless (Sentinel-2 cloudless) by EOX IT Services GmbH, https://cloudless.eox.at
  (2024: CC BY-NC-SA 4.0, non-commercial only; 2016: CC BY 4.0), containing modified
  Copernicus Sentinel data.
- USGS The National Map orthoimagery: US public domain.
- Downloader map tiles: OpenTopoMap (CC-BY-SA, © OpenStreetMap contributors), with EOX::Maps
  Terrain (data © OpenStreetMap contributors and others, rendering © EOX) as the backup map.
  Place search: OpenStreetMap Nominatim (© OpenStreetMap contributors, ODbL).
- Credits travel with your work: every Get data download has an `_attribution.txt` file, and
  pictures, videos, web pages and 3D models made from downloaded data get a `_credits.txt` file
  (shown in the Output panel in the browser). Give that credit wherever you share the result.
- Scientific colour maps: Fabio Crameri (https://www.fabiocrameri.ch/colourmaps/), version 7.0:
  the 35 maps' colour stops are built in.
- Sample elevation: Kayira, Ben MacDhui, Tasik Kenyir and Red Lake, supplied with the project;
  Suungaaciq from GMRT v4.5.

Every download writes an attribution file beside the data with the full citation.

## Quick start (building it yourself)

```text
1. Install Rust:      https://rustup.rs  (on Windows, the default MSVC toolchain)
2. Get the code:      git clone <this repository>, then cd into it
3. Build:             cargo build --release
4. Run:               target\release\sodcomplex.exe
```

Rename the executable `SODcomplex.exe` to share it. The first build downloads the dependencies
listed in `Cargo.lock` from crates.io and takes a few minutes. [docs/BUILDING.md](docs/BUILDING.md)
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
docs/                     the documentation
```

## External packages compiled into the program

These Rust crates (from crates.io, at the versions pinned in `Cargo.lock`) are the only
outside code in the executable. Each is used as a library through its public interface; none of
their code is copied into `src/`.

| Crate | Version | What SODcomplex uses it for |
|---|---|---|
| [eframe](https://crates.io/crates/eframe) / [egui](https://crates.io/crates/egui) | 0.29.1 | The window, every panel control and the menus (immediate-mode GUI). eframe brings its own dependencies: winit 0.30 (the window and input), glow 0.13 and egui_glow (OpenGL drawing of the interface), and egui's built-in fonts (Ubuntu Light, Hack), which SODcomplex also uses as the fallback font for labels |
| [rayon](https://crates.io/crates/rayon) | 1.12 | Running the shading, terrain filters, rasterizer and resampling on all processor cores |
| [ab_glyph](https://crates.io/crates/ab_glyph) | 0.2.32 | Drawing labels, titles and keys in TrueType fonts found on the computer |
| [rfd](https://crates.io/crates/rfd) | 0.15.4 | Windows' own Open and Save dialogs |
| [tiff](https://crates.io/crates/tiff) | 0.9.1 | Decoding GeoTIFF elevation and raster files (SODcomplex reads the geographic tags itself, and writes GeoTIFFs with its own code) |
| [png](https://crates.io/crates/png) | 0.18.1 | Writing PNGs with their print resolution (DPI) |
| [image](https://crates.io/crates/image) | 0.25.10 | Reading PNG, JPEG and GIF pictures, writing PNGs and animated GIFs (with its png, zune-jpeg and gif codecs) |
| [weezl](https://crates.io/crates/weezl) | 0.1.12 | LZW decompression, for TIFFs the tiff decoder refuses |
| [flate2](https://crates.io/crates/flate2) | 1.1.11 | gzip/deflate: the packed sample data, compressed TIFFs, and the HTML export's packed scene |

`Cargo.lock` also lists the crates these depend on in turn (about 400 in all, most of them
eframe's window, graphics and platform layers). Nothing else is linked in.

## Outside programs the finished program can call

| Program | When | Needed? |
|---|---|---|
| Windows' `curl.exe` (part of Windows 10/11) | Get data: downloading tiles, GMRT grids and place searches | Only for Get data |
| The computer's default viewer (`cmd /C start`) | "Open it after saving" | Optional |



## Inspiration

This software would not have been possible without the open source R package, rayshader. I drew heavy inspiration from the UI and processes of other software that I have used regularly and in passing: Planetside Software's Terragen, BitetheByte's World Creator versions 2-4, ESRI's ArcGIS Pro, and Potree

## AI use statement

I worked extensively with Anthropic's Claude Code to produce this software

## Licence

MIT. See [LICENSE](LICENSE).
