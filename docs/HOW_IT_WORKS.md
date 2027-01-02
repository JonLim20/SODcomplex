# How SODcomplex works

This document follows the program's data from an elevation file to the pictures on screen
and the files it saves. [MODULES.md](MODULES.md) describes each source file,
[RENDERING.md](RENDERING.md) the algorithms, and [DATA_AND_FORMATS.md](DATA_AND_FORMATS.md)
the files.

## 1. The big picture

```text
 elevation file / sample / download                         code box (R-like script)
            │                                                        │
            ▼                                                        ▼
   terrain::load ──► JApp::set_data ──► rederive ──► hm ◄──── script::Interp (worker thread)
                       (original grid)   │  detail, erosion,  │        │ produces Effects
                                         │  swap/flip, colour │        ▼
                                         │  layer displacement│   JApp::apply_state_effect
                                         ▼                    │   (panel takes on the
                              MapSettings (panel state) ──────┘    project's settings)
                                         │
                       pipeline::compute (map worker thread)
                                         │  colour → layers → raster → water → shadows
                                         ▼  → clouds → contours → vectors → bar/arrow/key
                                    map picture (Img) ─────► 2D Map tab
                                         │
                       render3d::build_scene (terrain mesh + base + shadow + water + clouds
                                         │  + scale bar + north arrow + points + labels)
                                         ▼
                       render3d::render (software rasterizer) ─────► 3D View tab
                                         │
              exports: PNG map, snapshot, high-quality render (hq.rs), turntable,
                       OBJ/STL (export.rs), web page (export_html.rs + viewer.html)
```

Everything visible comes from two pieces of state:

- **the elevation grid** (`Grid`: width × height `f32`, `NaN` where data is missing; row 0
  is north and x grows east);
- **the settings**: `MapSettings` (the 2D map recipe), `View3D` (the 3D scene) and `Camera`.

The side panel edits those settings directly. The code box edits them through a script. A
project file is a script that recreates them.

## 2. The window and its frame loop

`main.rs` reads the command line and starts eframe. It creates `app::JApp`, the single
struct holding all state. egui calls `JApp::update` every frame. Each frame it:

1. **pumps the workers** (`pump`). It collects finished results (map picture, cloud layers,
   script output, export messages) and submits new jobs when the settings changed since the
   last job. Each job is compared with the last one submitted, so nothing is recomputed when
   nothing changed.
2. **applies pending effects** from a script (`process_pending`), one at a time. Effects
   that save something (snapshots, models, films, web pages) wait until every background job
   is idle, so each `render_snapshot()` in a script shows the scene as the lines before it
   left it.
3. **ticks the downloader** (`fetch_tick`) and the **autosave** (`autosave_tick`).
4. **draws the UI**: the menu bar, the side panel (`side_panel`), the central area (the 2D
   Map, 3D View or Get data tab), the code box and output (`code_panel`), and any open
   windows (Export options, preset warning, reset confirmation, point editing).
5. in `--screenshot` mode, checks whether everything is idle and then saves the window
   (`screenshot_step`).

egui is an immediate-mode toolkit: the UI is rebuilt from the state every frame. A control
changes a field such as `self.map.sun_angle`, and the next `pump` notices that the recipe
differs and recomputes the map.

## 3. Elevation data: from file to `hm`

### Loading

`terrain::load(path)` reads GeoTIFF, ESRI ASCII grid, CSV/TXT grids and greyscale pictures
(see DATA_AND_FORMATS.md). It returns a `Loaded`: the grid, a name, a description, the cell
size in metres if known (`suggested_zscale`), and the map position (`GeoRef`: origin, cell
size, size, coordinate system).

New data reaches the window in one of these ways:

- **File → Open elevation file**, the panel's button, dropping a file on the window, or the
  downloader's "open" option. These go through `open_new_data`, which first **resets the
  project** (`reset_project`) and then calls `open_file`.
- **A sample preset** (`open_preset`): the project is reset (after a warning) and the
  preset's script runs. Its `use_heightmap(sample = ...)` loads the built-in data.
- **A project's own `use_heightmap()`** (`Effect::UseData`). This loads the data without a
  reset, because the project is setting itself up.

### `set_data` and `rederive`

`set_data` stores the grid as `original`. Grids larger than 1000 cells on a side
(`MAX_WORKING`) are scaled down first so everything stays interactive, with larger cells to match. It records the cell
size (`base_cell`), resets the exaggeration to 1 and calls `rederive`.

`rederive` builds the working grid from `original`, in this order:

1. **Detail** (the resolution slider): `original.scale(resolution)`.
2. **Terrain details** (`detail::apply_cell`): stripe clean-up, then, when filters are on, a
   finer grid and the filter stack (erosion, talus, sediment, terraces, ridges, distort,
   noise, dunes, smooth, sharpen, height curve, plateaus). See RENDERING.md.
3. **Swap rows and columns** (for R's matrix layout) and **flip north/south**.
4. **Upside down**: a negative exaggeration negates the heights.

The result is `hm_base`. `apply_scale` then sets the vertical scale:

```text
cell_size = base_cell / (resolution × refine)      metres per cell now
zscale    = cell_size / |exaggeration|             rayshader's zscale: height units per cell
```

So exaggeration 1 gives true proportions. `make_ground` raises the ground where
colour layers ask for displacement (for example woodland standing above the ground). It
produces `hm`, the grid everything is drawn from, and gives it a fresh `hm_id`. The map
cache uses that id to know when the ground changed.

## 4. The 2D map

`MapSettings` (in `pipeline.rs`) is the whole 2D recipe: surface colouring, colour layers,
raster, water, sun, cast shadows, slope shading, ambient occlusion, cloud shadows, contours,
vector layers, scale bar, north arrow and legend.

`pipeline::compute(hm, hm_id, settings, cache)` runs on the **map worker** thread:

```text
surface colour   sphere_shade (slope colours) | height_shade (palette) | constant_shade
colour layers    layers::apply (masks by height, slope, direction, fractal breakup)
raster           raster::blend, before the shadows if asked, then the layers above it (above_raster)
2D water         water_below (level) or detect_water (flat areas) → add_water
cast shadows     ray_shade (sun-disc samples, optional Lambert) → add_shadow
slope shading    lamb_shade → add_shadow
ambient occl.    ambient_shade → add_shadow
cloud shadows    clouds::cloud_field(...).ground_shadow → add_shadow
contours         contour_overlay[_interval] → add_overlay
raster           raster::blend, after the shadows if asked, then the layers above it
missing data     transparent
vector layers    drawn on an enlarged copy (up to ×4, ≤ 4096 px) for crisp lines
scale bar, north arrow, key
```

Every expensive step goes through `Cache`, keyed by its inputs (for example
`"ray {altitude} {angle} {zscale} {lambert} {sun size}"`). Moving the shadow-darkness slider
reuses the traced shadow and only blends it again. The cache empties when `hm_id` changes.

### Background workers

`pipeline::Worker<J, R>` is a background thread with a **one-slot mailbox**. `submit`
replaces any job that hasn't started, so dragging a slider never queues dozens of stale
maps; only the newest settings are computed. Results come back over a channel, and
`try_recv` keeps only the latest. The worker reports its current stage ("Tracing sun
shadows") for the status line. The workers are: **map** (pipeline::compute), **clouds**
(the 3D cloud layer pictures), **script** (the interpreter), **ground** (`make_ground`: terrain
details and the heights colour layers add, after a change in the panel), **scene**
(`make_scene`) and the 3D view's own (`liveview.rs`). Only what an export or a data change needs
at once is worked out on the window's own thread.

## 5. The 3D view

`want_scene` has two `render3d::Scene`s built in the background (`ensure_scene` at once, for
saving) whenever the map picture, the grid, the
`View3D`, the cloud layers or the base picture change:

- `scene_fine`, at up to 700 cells on the longer side, for the still view and saved pictures;
- `scene_coarse`, the light scene (`build_light_scene`): 180 cells, and neighbouring sheets of
  cloud and mist pressed together (at most 8 and 5 instead of dozens), for while the view moves.

`liveview::LiveView` keeps the picture up to date, so that the view moves smoothly on a computer
with few cores and no graphics card:

- while the view moves it draws the light scene at 20 % to 100 % of the view's size, whichever
  keeps a picture under about 34 ms on this computer (`next_size`). Lines and labels are scaled
  with it, so they keep their size on screen;
- once the view rests, the full scene is drawn on a worker thread, first without edge smoothing
  if the last one took over 0.4 s. Moving again sets a flag that stops it (`render_unless`).

`build_scene` turns the grid into triangles textured with the map picture. It adds the solid
base (sides, bottom and edge lines), the soft ground shadow, the water box (surface, walls,
shoreline lines, optional reflections), the floating cloud layers, the scale bar and north
arrow, the legend laid on the ground, and the 3D points (small spheres) and floating labels
of the vector layers. It also works out the framing: the centre and radius of the sphere
the camera fits.

`render3d::render(scene, camera, w, h, smoothing)` draws it with a **software rasterizer**:
z-buffer, perspective-correct textures, bands of rows in parallel (rayon), supersampling for
smooth edges, then lines and labels. The GPU only shows the finished picture, so a saved
snapshot is exactly what the screen shows, at any size. RENDERING.md gives the camera
mathematics.

The 3D view (`view3d`) renders at the panel's pixel size (at most 1800 px wide). Its mouse
controls:

- drag: turns `theta` (0.4°/px) and `phi` (0.3°/px);
- scroll: `zoom`;
- right-drag: the field of view;
- Ctrl + right-drag: moves `pan` across the ground.

`pick_ground` finds the ground under the mouse for the elevation readout and for placing
points.

## 6. The code box and projects

The code box runs a small R-like language (SCRIPTING.md). **Run** sends the code, the
current heights, the 3D settings and the camera to the **script worker**. The interpreter
(`script::Interp`) evaluates it and returns an `Output`: log lines plus a list of
`Effect`s. The script never touches the window directly. Effects include:

| Effect | What the window does |
|---|---|
| `UseData` | load the named file or sample, with its detail, swap, flip, upside-down and terrain details (only when the window shows something else) |
| `MapLook` | the panel takes on the project's 2D look (surface, sun, shadows, water, cloud shadows) |
| `ShowMap` | show a picture the script made in the 2D Map tab |
| `Plot3D` | show the script's texture and heights in 3D with its `View3D` and camera |
| `Camera`, `View`, `Clouds`, `Legend`, `ColourLayer`, `AddVectorLayer`, `SetRaster`, `BasePicture` | set that part of the panel |
| `Snapshot`, `SaveObj`, `SaveStl`, `SaveHtml`, `Movie` | save something, after earlier effects have settled |

When a script shows its own result (`plot_map`, `plot_3d`), the window displays the script's
picture (`map_override`, `custom_tex`, `custom_hm`). The toolbar then says "Showing the
result of your code", and "Back to panel settings" returns to the panel's own picture.

**The round trip.** "Code from current settings" (`make_code`) writes the panel's state as a
script. `data_code` gives the `use_heightmap(...)` line; `project_head` adds the vector,
raster and colour layers; `pipeline::to_code` writes the map recipe, `plot_3d(...)` with
the scene and camera, and the clouds. **A saved project is that script** (an `.R` file).
Opening a project runs it, which sets the panel back up. Autosave writes the same script
every few minutes when it changed: to the project's file once it has one, otherwise to
`Documents\SODcomplex\autosave_sodcomplex.R`.

**Presets** (`terrain::PRESETS`) are such scripts compiled into the program. Each uses a
built-in sample (`terrain::SAMPLES`). The first preset ("Kayira (Starting Scene)") opens at
start-up.

## 7. Exports

The Export menu opens an options window for each kind (`export_ui.rs`), then asks where to
save:

| Export | How |
|---|---|
| 2D map as PNG | the map picture at full resolution, with a DPI chunk (`export::save_png_dpi`) |
| 3D snapshot | `render3d::render_with_depth` at the chosen width; title, overlay and vignette (`hq::apply_extras`); optional depth of field (`hq::apply_dof`) |
| High-quality render | `hq::render_highquality` on a thread: ray-traced sun and sky light over the model and a lit ground (RENDERING.md) |
| Turntable | frames rendered around the model, saved as GIF (`hq::save_gif`), PNG frames, or MP4 (H.264, encoded in the program: `mp4::Mp4Writer`) |
| Export as HTML | `export_html::build_html`: one self-contained web page (RENDERING.md §8, DATA_AND_FORMATS.md) |
| OBJ / STL | `export::save_obj` (mesh + MTL + PNG texture), `export::save_stl` (closed solid at a print width in mm) |

**Picture size and the Export preview.** Snapshots, high-quality renders and turntables can
be any size. `JApp::snapshot_size` gives the width chosen and a height from the **shape**:

- the 3D view's own shape, 16:9, 3:2, 4:3 or square;
- ISO paper, portrait or landscape (√2);
- a height of its own.

"Preview…" opens `JApp::export_preview`, a resizable window. It renders the scene with the
same camera at the saved shape, adding the title, overlay, vignette and depth of field. The
projection frames by the shorter side, so the same camera at the same shape gives the same
framing, and what the preview shows is exactly what is saved. The camera can be turned,
zoomed and moved in the preview; it is the same camera as the 3D view. "Use this window's
shape" sets the picture's shape from the preview area. A high-quality render's traced light
appears only in the saved file.

## 8. The downloader (Get data)

`fetch_ui.rs` draws a slippy web map (OpenTopoMap tiles, place search through Nominatim). The
person places a square of 1–200 km. `fetch.rs` then:

1. lays the square out in the UTM zone of its centre as whole cells;
2. downloads elevation:
   - **AWS Terrain Tiles** (30 m; coarser above 120 km so a side stays ≤ 4000 cells), or
   - **GMRT** (one GeoTIFF from the GMRT GridServer, about 60 m, or 120 m above 120 km);
3. downloads imagery tiles if asked: Sentinel-2 cloudless 2024/2016 or USGS;
4. resamples everything into the UTM square through a 33 × 33 grid of reprojected control
   points (bilinear in between);
5. writes GeoTIFFs with their georeferencing, plus an `_attribution.txt` beside each.

Downloads run on their own thread and report progress. Tiles are fetched with Windows'
`curl.exe` (no network library is compiled in) and cached in `%TEMP%\sodcomplex_tiles`.

## 9. Threads at a glance

| Thread | Work |
|---|---|
| UI (main) | egui, applying effects, building 3D scenes, rendering the 3D view (itself parallel with rayon) |
| map worker | `pipeline::compute` |
| cloud worker | cloud layer pictures for 3D |
| script worker | the interpreter |
| export threads | high-quality renders and turntables (one at a time), their status shown in the toolbar |
| download thread | Get data jobs |
| rayon pool | parallel loops inside shading, rendering, erosion and resampling |
