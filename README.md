<div align="center">

<img src="docs/images/logo.webp" width="220" alt="SODcomplex logo" />

# SODcomplex

#### An open-source tool for making easy Spatial Optical Dioramas (SOD) for any place on this beautiful blue marble 🌍 that we call home

By [**<ins>Dr. Jonathan S. Lim</ins>**](https://www.arch.cam.ac.uk/staff/dr-jonathan-s-lim) (University of Cambridge) · [jl2695@cam.ac.uk](mailto:jl2695@cam.ac.uk)

<br />

[![Open in your browser](https://img.shields.io/badge/Open%20in%20your%20browser-2ea44f?style=for-the-badge&logo=googlechrome&logoColor=white)](https://jonlim20.github.io/SODcomplex/)
&nbsp;
[![Download for Windows](https://img.shields.io/badge/Download%20for%20Windows-0078D4?style=for-the-badge&logo=windows&logoColor=white)](https://github.com/JonLim20/SODcomplex/releases)

[![Latest release](https://img.shields.io/github/v/release/JonLim20/SODcomplex?label=latest&color=555)](https://github.com/JonLim20/SODcomplex/releases)
[![Licence: MIT](https://img.shields.io/badge/licence-MIT-555)](LICENSE)
![Free and open](https://img.shields.io/badge/free%20%26%20open-for%20everyone-555)

<sub>Open SODcomplex here, on your PC browser: <a href="https://jonlim20.github.io/SODcomplex/">jonlim20.github.io/SODcomplex</a> · A Windows desktop version is available here: <a href="https://github.com/JonLim20/SODcomplex/releases">Releases</a></sub>

</div>

<br />

3D models of landscapes are awesome. There is giddy satisfaction in recreating a place that is meaningful to you for others to enjoy. However, I have found that dioramas like these can be a hassle to create and to share. I made SODcomplex to address this, and I personally use it now for almost every project I undertake.

---

### Visualise any place on Earth

From within the app, you may easily grab and visualise open elevation models from anywhere in the world:

<p align="center">
  <img src="docs/images/get-data-to-3d.gif" width="800" alt="Picking a square on the map and turning it into a 3D diorama" />
</p>

Alternatively, drag and drop your own elevation model in any common raster format, even very high resolution LiDAR-derived rasters.

### Add the detail your data is missing

Low resolution elevation model? No problem! Zoom in to the scale that you want, and procedurally generate terrain details, like dunes, terracing, sediment accumulation, and fluvial erosion:

<p align="center">
  <img src="docs/images/terrain-details.gif" width="800" alt="A low resolution landscape before and after procedural terrain details" />
</p>

### Colour it, light it, bring landscapes to life

Terraform and move the heavens as you see fit. Control sun direction and elevation, and add life to your landscapes with procedurally generated colours and textures, 3D clouds, mist and haze, and also realistic reflective water. Terrain can also be coloured with satellite imagery from within the app, or with your own rasters (Just make sure they match the CRS of your elevation model!):

<p align="center">
  <img src="docs/images/colours-and-render.gif" width="800" alt="A plain diorama turning into a finished, coloured render" />
</p>

<p align="center">
  <img src="docs/images/before-after.jpg" width="100%" alt="Before and after adding terrain details, colours, and water effects" />
  <br />
  <em>Before and after adding terrain details, colours, and water effects</em>
</p>

<p align="center">
  <img src="docs/images/diagram-map.jpg" width="800" alt="A 3D diagram with a scale bar, north arrow, labels and a key" />
  <br />
  <em>Generate beautiful diagrams and maps with ray-traced lighting</em>
</p>

---

## What is SODcomplex?

SODcomplex is a lightweight GIS for rapid real-world terrain modelling and
for making compelling graphics and animations. Originally conceived as a UI version of the excellent R package [rayshader](https://www.rayshader.com/) rebuilt in Rust, I have expanded it to have many additional useful features. It is a powerful science communication tool that anyone can use,
especially students, educators, and researchers of all geographical information systems (GIS) skill levels. It's usable via your browser, and as standalone Windows program, a single executable with nothing to install. It is lightweight and only utilises the user's CPU, so is usable on most personal computers. It turns a raster elevation grid into:

- a shaded 2D map, made with sun shading, cast shadows, ambient occlusion, water, colour layers, contours, rasters, vector layers, a scale bar, a north arrow and a key
- a 3D diorama-- the terrain on a solid base, with water, mist, clouds, points, floating labels, and 3D objects (single models and procedurally spread forests, rocks, etc)
- manipulate the diorama with an easy-to-use interface, or as code within an in-app terminal
- procedurally generate terrain details and colours, to make lower resolution elevation models look exactly how you want
- allows for automatic terrain generation! Select a geographical area, and attach reference pictures if desired-- the app will generate a prompt for your LLM of choice to help process the scene for you
- pictures, high-quality ray-traced renders, turntable films (MP4, GIF or PNG frames), 3D models (OBJ, STL) and a self-contained interactive web page (Export as HTML) for sharing with others, as a standalone file or hosted on a website.

You may use your own spatial data in the form of rasters and vectors, but it also capable of downloading elevation data (30 m AWS Terrain Tiles, or GMRT for land and sea floor) and
satellite imagery (Sentinel-2 cloudless, USGS) for any square of the earth. A small R-like
code box mirrors every panel setting. Many of its function names follow R's *rayshader* package, so
recipes such as
`hm |> sphere_shade() |> add_shadow(ray_shade(hm), 0.5) |> plot_3d(hm, zscale = 30)` run as
written.

<p align="center">
  <img src="docs/images/diorama-islands.jpg" width="800" alt="A 3D diorama of green islands in reflective water, with clouds, mist and grey rock layers along its base" />
</p>

<p align="center">
  <img src="docs/images/diorama.jpg" width="800" alt="A 3D diorama of a mountain range with mist in its valleys and rock layers along its base" />
</p>

<p align="center">
  <img src="docs/images/diorama-valleys.jpg" width="800" alt="A 3D diorama of steep ridges and forested valleys with drifting mist and brown rock layers along its base" />
</p>

## Use it

| | |
|---|---|
| **In your browser** | <https://jonlim20.github.io/SODcomplex/> (nothing to install; the first visit downloads about 10 MB). |
| **On Windows** | download `SODcomplex.exe` from the [Releases](https://github.com/JonLim20/SODcomplex/releases) page and run it. It works offline. |

---

## Data and services: what you can use, and how to credit it

Everything SODcomplex downloads for you is free to use, **as long as you credit it**. Everything except the default satellite imagery may also be used **commercially**. You don't need to look the credits up yourself, SODcomplex writes them for you. **Crediting SODcomplex itself is not necessary, but would be very welcome:**

"Lim, J. (2026). _SODcomplex: Spatial Optical Diorama (Version 1.28)_ [Computer software]. https://github.com/JonLim20/SODcomplex"

### How to credit, in three steps

1. **Download data with *Get data*.** Each download is saved with a `<name>_attribution.txt` file beside it, holding the full citation and licence.
2. **Make your picture, film, web page or 3D model.** SODcomplex saves a `<name>_credits.txt` file beside it, listing every source used in it (in the browser version, the same credit appears in the **Output** panel instead).
3. **Copy that credit to wherever you share the result**: a figure caption, a slide, a video description, a poster or a web page.

### Can I use it commercially?

| Data you download | Used for | Non-commercial use | Commercial use | Credit to give |
|---|---|:---:|:---:|---|
| **AWS Terrain Tiles** (30 m) | Elevation, land | Yes | Yes | *Terrain Tiles, Registry of Open Data on AWS*, plus the national sources listed in the attribution file (SRTM, ASTER GDEM, ETOPO1, USGS 3DEP and others) |
| **GMRT** v4.5 | Elevation, land and sea floor | Yes | Yes | *Ryan et al. (2009), Geochem. Geophys. Geosyst. 10, Q03014, doi:10.1029/2008GC002332* · CC BY 4.0. Not for marine navigation. |
| **Sentinel-2 cloudless 2024** (the default imagery) | Satellite colours | Yes | **No** | *EOxCloudless https://cloudless.eox.at by EOX IT Services GmbH (Contains modified Copernicus Sentinel data 2024)* · CC BY-NC-SA 4.0 |
| **Sentinel-2 cloudless 2016** | Satellite colours | Yes | Yes | *EOxCloudless https://cloudless.eox.at by EOX IT Services GmbH (Contains modified Copernicus Sentinel data 2016 & 2017)* · CC BY 4.0 |
| **USGS orthoimagery** (USA only) | Aerial photo colours | Yes | Yes | *USDA, USGS The National Map: Orthoimagery* · US public domain; credit requested |

> [!IMPORTANT]
> **The default satellite imagery (Sentinel-2 cloudless 2024) is for non-commercial use only.** Anything you make with it must also be shared under the same licence (CC BY-NC-SA 4.0). For commercial work, choose **Sentinel-2 cloudless 2016** or **USGS orthoimagery** in *Get data* instead, or colour the terrain with SODcomplex's own procedural colours or your own imagery.

> [!NOTE]
> Your own elevation models, rasters and vectors keep their own licences: credit them as their providers ask. This is a plain-language summary, not legal advice; the attribution file saved with each download has the exact terms.

### Other services and built-in data

These are used inside the app; you only need to credit them where noted.

- **Downloader map tiles** (only shown on screen while you pick an area, never part of your work): OpenTopoMap (CC-BY-SA, © OpenStreetMap contributors), with EOX::Maps Terrain (data © OpenStreetMap contributors and others, rendering © EOX) as the backup map.
- **Place search**: OpenStreetMap Nominatim (© OpenStreetMap contributors, ODbL).
- **Scientific colour maps**: Fabio Crameri (https://www.fabiocrameri.ch/colourmaps/), version 7.0: the 35 maps' colour stops are built in. Free for any use.
- **Sample elevation**: Kayira, Ben MacDhui, Tasik Kenyir and Red Lake, supplied with the project; Suungaaciq from GMRT v4.5 (credit GMRT as above if you share work made with it).

## Best practices for use
If using your own spatial data, ensure they all have the same CRS. It is highly recommended that you use a projected CRS in meters. 
Everything the "Get data" tab downloads is in WGS 84 / UTM, using the UTM zone of the square's centre point. Northern-hemisphere areas use EPSG:326xx and southern ones use EPSG:327xx, where xx is the zone. 
The elevation and imagery GeoTIFFs share that CRS and line up exactly. Elevation is at 30 m and imagery is usually at 10 m. The EPSG code also appears in each file name and in the attribution text file saved with it. The web map tiles it downloads from are in Web Mercator, but SODcomplex reprojects them before saving.

---

## Documentation

<sub>Technical details for people building, studying or extending SODcomplex. You don't need any of this to use the app.</sub>

<details>
<summary><b>Quick start (building it yourself)</b></summary>

<br />

```text
1. Install Rust:      https://rustup.rs  (on Windows, the default MSVC toolchain)
2. Get the code:      git clone <this repository>, then cd into it
3. Build:             cargo build --release
4. Run:               target\release\sodcomplex.exe
```

Rename the executable `SODcomplex.exe` to share it. The first build downloads the dependencies
listed in `Cargo.lock` from crates.io and takes a few minutes. [docs/BUILDING.md](docs/BUILDING.md)
covers toolchains, tests, command-line options and packaging.

</details>

<details>
<summary><b>Guides</b></summary>

<br />

| Document | What it explains |
|---|---|
| [docs/BUILDING.md](docs/BUILDING.md) | Building, running, command-line options and test hooks, the tests, packaging a release, toolchain notes |
| [docs/HOW_IT_WORKS.md](docs/HOW_IT_WORKS.md) | The architecture: how data flows from a file to the 2D map, the 3D view and the exports; threads, caching, projects, presets, the panel ↔ code round trip |
| [docs/MODULES.md](docs/MODULES.md) | Every source file: what it holds and its main types and functions |
| [docs/RENDERING.md](docs/RENDERING.md) | The algorithms: 2D shading, water, clouds, colour layers, terrain details (the filter stack), the 3D renderer and its camera, high-quality renders, the HTML viewer |
| [docs/DATA_AND_FORMATS.md](docs/DATA_AND_FORMATS.md) | Files read and written: elevation, rasters, vectors, projects, the packed sample format, GeoTIFF output, attribution files, the web page; the downloader and its sources |
| [docs/SCRIPTING.md](docs/SCRIPTING.md) | The code box language: syntax, values, how a script turns into changes in the window, and how to add a command |
| [src/help.txt](src/help.txt) | The full command reference (shown by `help()` in the program) |

</details>

<details>
<summary><b>Repository layout</b></summary>

<br />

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
docs/images/              the pictures and animations shown in this README
```

</details>

<details>
<summary><b>External packages compiled into the program</b></summary>

<br />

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

</details>

<details>
<summary><b>Outside programs the finished program can call</b></summary>

<br />

| Program | When | Needed? |
|---|---|---|
| Windows' `curl.exe` (part of Windows 10/11) | Get data: downloading tiles, GMRT grids and place searches | Only for Get data |
| The computer's default viewer (`cmd /C start`) | "Open it after saving" | Optional |

</details>

<details>
<summary><b>Full data citations</b></summary>

<br />

- AWS Terrain Tiles: open data from SRTM, ASTER GDEM, ETOPO1 and others. Per-region credits: [tilezen/joerd attribution](https://github.com/tilezen/joerd/blob/master/docs/attribution.md).
- GMRT (Global Multi-Resolution Topography): Ryan et al. (2009), *Geochem. Geophys. Geosyst.*
  10, Q03014, doi:10.1029/2008GC002332. From the Lamont-Doherty Earth Observatory, under
  CC BY 4.0. Not for marine navigation.
- EOxCloudless (Sentinel-2 cloudless) by EOX IT Services GmbH, https://cloudless.eox.at
  (2024: CC BY-NC-SA 4.0, non-commercial only; 2016: CC BY 4.0), containing modified
  Copernicus Sentinel data.
- USGS The National Map orthoimagery: US public domain.

</details>

---

## Acknowledgements, and Inspiration

Deepest thanks to my brother Dr. Joseph Lim for helping me develop the web version, and assisting me with publishing this software on github. This software would not have been possible without the open source R package, rayshader. I drew heavy inspiration from the UI and processes of other software that I have used regularly: Planetside Software's [Terragen](https://planetside.co.uk/), BitetheByte's [World Creator](https://www.bitethebytes.com/products/world-creator) versions 2-4, ESRI's [ArcGIS Pro](https://www.arcgis.com/index.html), and also [Potree](https://github.com/potree/potree), which I have used in passing.

## AI use statement

I worked extensively with Anthropic's Claude Code to produce this software

## Licence

MIT. See [LICENSE](LICENSE).
