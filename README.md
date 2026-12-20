# SODcomplex
#### A tool for making easy Spatial Optical Dioramas (SOD) for any place on this beautiful blue marble 🌍 that we call home
#### By Dr. Jonathan S. Lim (University of Cambridge), jl2695@cam.ac.uk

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


SODcomplex is a lightweight GIS for rapid real-world terrain modelling and
for making compelling graphics and animations. Originally conceived as a UI version of the excellent R package [rayshader](https://www.rayshader.com/) rebuilt in Rust, I have expanded it to have many additional useful features. It is a powerful science communication tool that anyone can use, 
especially students, educators, and researchers of all geographical information systems (GIS) skill levels. It's usable via your browser, and as standalone Windows program, a single executable with nothing to install. It turns a raster elevation grid into:

- a shaded 2D map, made with sun shading, cast shadows, ambient occlusion, water, colour
  layers, contours, rasters, vector layers, a scale bar, a north arrow and a key;
- a 3D diorama-- the terrain on a solid base, with water, clouds, points, floating labels, and
  3D objects (single models and procedurally spread forests, rocks, etc);
- manipulate the diorama with an easy-to-use interface, or as code within an in-app terminal
- procedurally generate terrain details and colours, to make lower resolution elevation models look exactly how you want
- pictures, high-quality ray-traced renders, turntable films (MP4, GIF or PNG frames), 3D
  models (OBJ, STL) and a self-contained interactive web page (Export as HTML) for sharing with others, as a standalone file or hosted on a website.

You may use your own spatial data in the form of rasters and vectors, but it also capable of downloading elevation data (30 m AWS Terrain Tiles, or GMRT for land and sea floor) and
satellite imagery (Sentinel-2 cloudless, USGS) for any square of the earth. A small R-like
code box mirrors every panel setting. Many of its function names follow R's *rayshader* package, so
recipes such as
`hm |> sphere_shade() |> add_shadow(ray_shade(hm), 0.5) |> plot_3d(hm, zscale = 30)` run as
written.

As mentioned above the program is written in Rust. Shading, the 3D software rasterizer, GeoTIFF reading and
writing, the vector readers (GeoJSON, shapefile, KML, GPX).

## Use it

- **In your browser:** <https://jonlim20.github.io/SODcomplex/> (nothing to install; the
  first visit downloads about 10 MB).
- **On Windows:** download `SODcomplex.exe` from the
  [Releases](https://github.com/JonLim20/SODcomplex/releases) page and run it. It works
  offline.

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

## Data and services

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

## Inspiration, and how far it goes

SODcomplex is its own program, written from scratch in Rust; no code from the projects below
is copied into it. They shaped it to different degrees:

| Source | What it gave SODcomplex | How far |
|---|---|---|
| **rayshader** (R package by Tyler Morgan-Wall, GPL-3) | The core idea and the code box's command names and arguments: `sphere_shade`, `height_shade`, `ray_shade`, `lamb_shade`, `ambient_shade`, `detect_water`, `add_water`, `add_shadow`, `plot_map`, `plot_3d`, `render_snapshot`, `render_highquality`, `render_movie`, `render_clouds`, labels and points, with rayshader's default values | **Closest.** Its R and C++ sources and its compiled DLL were studied, and the 2D shading rules re-implemented in Rust so that recipes give the same results: ray_shade, lamb_shade, sphere_shade, height_shade and water detection were checked pixel by pixel against rayshader 0.41.2 in R. Some rules were then changed on purpose (fully shadowed cells, the Lambert normal). The 3D view, high-quality render, clouds' shapes, colour layers, terrain filters, objects and everything else go beyond rayshader and are SODcomplex's own |
| **rayrender** (rayshader's path tracer) | The idea of a slower, more realistic "high-quality render" | Name and purpose only. SODcomplex's renderer is not a path tracer: it traces sun and sky light over the height field with its own shadow and sky searches |
| **Terragen 4** (Planetside Software) | The parameter set of its Surface Layer and Distribution Shader (coverage, fractal breakup, altitude and slope limits with fuzzy zones), its cloud layers and its water shader (waves, roughness, reflections) | Ideas and parameter names only. Its plug-in's parameter lists were read from the unpacked installer; the arithmetic of colour layers, clouds and water is SODcomplex's own |
| **Classic Erosion for Terragen** | The settings of an erosion simulation (fluvial strength, softness, downcutting, talus) | Settings only; SODcomplex's erosion is its own method (priority-flood drainage and stream power) |
| **World Creator 3** | The idea of a stack of quick terrain filters, each limited to where it works | Idea only. Its installer was not unpacked or run; every filter is SODcomplex's own |
| **Potree** (web point-cloud viewer) | The look and feel of Export as HTML: a 3D scene in the browser with a side panel of settings | Inspiration for the layout only; the page and its WebGL 2 viewer are SODcomplex's own code |
| **TerraSlice workbench** (the person's earlier tool) | The Get data view's sources, square sizes and grid layout | Followed closely, streamlined, so its downloads and SODcomplex's line up |
| **blend_modes** (Python library) | The list of raster blend modes and their formulas (the W3C compositing formulas) | Formulas only |
| Published methods | Improved Perlin noise (Ken Perlin), Catmull-Rom splines, Schlick's Fresnel approximation, priority-flood depression filling, Howard Hinnant's civil-date algorithm, CIE Lab colour, the UTM projection formulas | Standard methods, implemented from their published descriptions |

## Licence

MIT. See [LICENSE](LICENSE).
