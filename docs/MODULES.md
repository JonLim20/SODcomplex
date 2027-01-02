# The source files

All code is in `src/`. Each file starts with a `//!` comment describing it. This guide
gives the purpose of each file and where to look first. Sizes are approximate.

## The program and its window

### `main.rs` (≈80 lines)
Declares the modules, reads the command line (`--screenshot`, `--script`, files to open),
sets up the window (title "SODcomplex", 1440 × 900) and starts eframe with `app::JApp`.
In release builds it hides the console window.

### `app.rs` (≈4800 lines): the window
`JApp` holds all state:

- the elevation (`original`, `hm_base`, `hm`, `custom_hm`) and the settings (`map:
  MapSettings`, `view: View3D`, `cam: Camera`, `terrain: TerrainDetail`, `exag`,
  `resolution`, swap/flip);
- the pictures (`map_img`, `map_override`, `custom_tex`) and the 3D scenes
  (`scene_fine`, `scene_coarse`);
- the workers, the code box and output, the project path and autosave, and export
  settings.

Main functions:

| Function | Role |
|---|---|
| `new` | builds the workers, loads fonts and the logo texture, opens the first preset (or the files given), applies test hooks |
| `LOGO_PNG`, `logo_rgba`, `logo_icon` | the logo (`assets/sodsymbol.png`): the window icon (used by `main.rs`), the menu-bar mark, and the web page's small copy |
| `update` | the frame loop (HOW_IT_WORKS.md §2) |
| `set_data`, `rederive`, `rederive_soon`, `make_ground`, `apply_scale` | from loaded data to `hm` (§3), at once or in the background |
| `open_file`, `open_new_data`, `open_many`, `reset_project` | loading data; new data resets the project |
| `open_preset`, `preset_window`, `make_sample` | sample presets and built-in data |
| `about_window` | the About button's window: name, affiliation and the GitHub link (`ABOUT_NAME`, `ABOUT_AFFILIATION`, `GITHUB_URL`) |
| `run_code`, `apply_effects`, `apply_state_effect`, `process_pending` | running scripts and applying their effects |
| `make_code`, `data_code`, `project_head`, `save_project_to`, `autosave_tick` | projects as scripts |
| `pump`, `want_scene`, `ensure_scene`, `scene_hm`, `scene_tex` | background results, 3D scene building |
| `view3d`, `map_view`, `paint_on_map`, `hover_readout` | the 3D view and 2D map tabs, painting colour-layer masks, the readout |
| `side_panel` and its sections (`colour_layer_controls`, `vector_section`, `legend_controls`, ...) | the left panel |
| `reorder_box` | the layer box of Terrain details and colour layers: drag rows to reorder, click one to show its settings (`colour_sel`, `beta_sel`) |
| `limits_editor` | the "Where" limits (altitude, slope, facing with fuzzy zones) shared by terrain filters and forests |
| `start_snapshot`, `start_highquality`, `start_movie`, `save_obj`, `save_stl`, `save_html` | exports |
| `apply_reset`, `reset_dialog` | the "Defaults" buttons of each section |
| `screenshot_step` | `--screenshot` mode |

`app.rs` declares submodules that extend `JApp` in their own files (`export_ui`,
`fetch_ui`, `autoscene`, `wizard`, `objects_ui` and `points`):

### `export_ui.rs`: the Export menu
`ExportKind` (Map, Snapshot, HighQuality, Turntable, Html, Obj, Stl), each with a title,
description and options window (`export_window`), then `run_export` asks where to save.
It also holds the project and autosave helpers used by the File menu.

### `fetch_ui.rs`: the Get data view
A slippy map with tiles drawn from the cache, place search, the sampling square (preset
sizes, unlock up to 200 km), the source choices (30 m or GMRT elevation; Basemap:
topographic or satellite), the readout of cells and resolution, and the download buttons.
It runs jobs from `fetch.rs` on a thread and shows their progress.

### `wizard.rs`: the start page and Wizard Mode
`Mode` says what the window shows: the start page (`splash_view`), the full program, or Wizard
Mode (`wizard_view`), whose five steps press the full program's own settings. Each row of
choices is a `Group`: `Snap::choose` changes that group's settings and no others, and
`Snap::selected` finds which choice the settings are now. Entering Wizard Mode (`enter_wizard`)
keeps settings made by hand as an extra "Yours" choice per group (`keep_own`), and every change
made there pushes the project as it was (`Snap`, large parts shared) for Undo. `painted` holds
the samples' colour layers with their altitudes moved to the new place's heights, `water_level`
finds the sea or the largest lake, and `wiz_make` downloads a place without asking for files.
`remember_project` lists the projects saved last (the browser keeps its own copies), and
`wiz_open_project` opens one again. The pictures are in `assets/wizard/`.

### `autoscene.rs`: the Auto Generate Scene view
A form (the person's data: the open elevation, a colour raster, vector files, OBJ models and
reference photos; the look: colours, style, light, camera, height, and extras such as water,
trees, labels, key, scale bar and north arrow) that makes an info packet for any LLM: a
prompt describing the data (sizes, heights, location, raster bands, vector fields), the wishes,
the current project's code, two worked examples and `help.txt`, saved with preview pictures
(the elevation with a 0.1 position grid, the current colours, the raster, shrunken photos).
The LLM's reply is pasted back: `extract_code` picks the code block out, `script::check`
checks it without running it (commands, argument names, names used before they are made,
files that don't exist), and Build runs it as a fresh project, keeping the scene before so it
can be brought back. SODcomplex itself never contacts an LLM.

### `objects_ui.rs`: the 3D objects section
The "3D objects" panel section (add sample models or OBJ files, the list with each object's
position, height, turn, height above the ground and colour, "Add sample objects"), the
forests (`forests_ui`: each `Scatter`'s model, density, height and its variation, clumping,
seed, colour and "Where" limits through `app::limits_editor`; `scattered_objects` places them
on `hm_base`, leaves out ground under the 3D water and keeps the result until something
changes; `refresh_markers` hands the view the list plus the forests), and the
3D view's object tools: `object_mouse` (click to place, drag to move, using
`render3d::pick_ground`) and `object_overlay` (rings on the objects, the chosen one in
orange, using `render3d::screen_point`).

### `points.rs`: new point layers
Vector layers → New point layer: clicks on the map or model add named, classed points to a
GeoJSON file.

## Data

### `grid.rs`
`Grid` (heights, `NaN` = missing; `get`, `sample` bilinear, `min_max`, `resized`,
`filled`, `transposed`, `flip_vertical`...) and `Img` (linear RGBA; `sample_uv`,
`resized`, `to_srgba8`). Colour helpers: `parse_color` (names, `greyNN`, `#hex`), sRGB ↔
linear, CIE Lab, `darken_color`, HSV, and picture loading and adjustment (`load_picture`,
`adjust_picture`).

### `terrain.rs`
Elevation file readers (`load`), the built-in samples (`SAMPLES`, `builtin`, the SODEM1
`pack`/`unpack`), the sample presets (`PRESETS`, each an `include_str!` of
`assets/presets/*.R`), `sample_info`, and older procedural practice terrains (`sample`).

### `vector.rs` (≈3000 lines)
Coordinate systems (`Crs`, `GeoRef`, `reproject`, UTM and Web Mercator); readers for
GeoJSON, shapefiles, KML and GPX (`load`); `VectorStyle` (colours by value or class,
symbols, line widths, labels, 3D points and labels); drawing layers onto the map
(`draw_layers`); 3D `markers`; legends (`legend_spec`, `draw_legend`, `legend_image`);
palettes including Crameri's maps; writing the code for a layer.

### `raster.rs`
Rasters that colour the surface: loading GeoTIFF bands or pictures, stretching (range,
percent clip, standard deviations, gamma), palettes, resampling onto the grid by map
position, sharpening pictures on the map (`sharpen`, an unsharp mask on brightness with a limit
on halos that loosens above 1), the blend modes (`blend`, W3C compositing formulas) and legends.

## The 2D map

### `pipeline.rs`
`MapSettings` (the 2D recipe), `Cache` (keyed results), `compute` (the recipe run in order;
HOW_IT_WORKS.md §4), `to_code` (the recipe as a script) and `Worker` (a background thread
that only works on the newest job).

### `shade.rs`
The rayshader layer functions:

- surface colour: `sphere_shade`, `height_shade`, `constant_shade`;
- light: `lamb_shade`, `ray_shade` (+ `shadow_search`, `sun_anglebreaks`), `ambient_shade`;
- water: `detect_water`, `water_below`, `add_water`;
- compositing: `add_shadow`, `add_overlay`;
- contours: `contour_overlay`, `contour_overlay_interval`;
- `smooth_heights`, `base_shape` (round and hexagonal bases), the colour textures
  (`create_texture`, built-in palettes) and the water colour sets.

### `layers.rs`
Colour layers (`ColourLayer`): masks by altitude, slope, lean, hollows and rises, painting
and parent layer, with fractal breakup (`mask`, `masks`); colouring (`apply`,
`colour_one`); ground displacement (`displace`); example stacks; their code.

### `detail.rs`
Terrain details (`TerrainDetail`: `clean`, the filter stack `beta` and the finer grid
`beta_refine`; `apply_cell`): the clean-up (`clean`), Catmull-Rom refinement (`refine`),
then the filter stack (`beta.rs`). It also writes the settings as code arguments
(`code_args`).

### `beta.rs`
The terrain filters ("Terrain details" in the panel). It holds:

- the filter kinds (`Kind`, `KINDS`, each with two `Param`s);
- the limits on where a filter works (`Limits`: altitude, slope, facing, each with a fuzzy
  zone, combined by `limits_mask`);
- `Filter`, and the ready-made stacks (`PRESETS`, `preset`);
- the text form used in code (`to_spec`, `parse_spec`);
- the shared helpers (blur, slopes, fBm, priority-flood `drainage`);
- the filters themselves (`run`) and the stack runner (`apply`).

The panel section is `JApp::terrain_beta_controls` in `app.rs`. The stack is stored in
`TerrainDetail.beta`, so it travels with `use_heightmap` and projects.

### `objects.rs`
3D objects on the terrain:

- `Object3D`: kind or OBJ file, name, position as a share of the map, height in metres, turn,
  offset, colour; `to_code` writes `add_object(...)`.
- `Mesh` and the built-in sample models (`SAMPLES`, `sample_mesh`): tree, pine, house, barn,
  wind turbine, lighthouse, radio mast and boulder, built from tubes, boxes, balls and
  triangles. They're normalised to stand on y = 0, 1 tall.
- `load_obj`: Wavefront OBJ files. `mesh_for`: the model of an object, with files cached.
- `visible_size`: a starting height that shows on a whole-landscape view.
- `sample_scene`: a test scene placed by height and slope.
- `Scatter` (forests, `scatter_objects()` in code): one model spread over a jittered lattice at a
  density per km², each spot kept with the chance its altitude, slope and facing limits
  (`beta::Limits` and `beta::limits_mask`) and a Perlin-noise clumping give it, heights varied
  and turns random from a repeatable hash of the seed and spot; `to_code`; at most `MAX_SCATTER`.
- `sample_mesh_detail` / `mesh_for_detail`: lighter trees, pines and boulders, which
  `render3d::build_scene` uses when there are more than 300 objects.

`render3d::build_scene` sets each object on the lowest ground under its footprint, scaled
across by the cell size and up by zscale, as lit flat-coloured triangles.

### `clouds.rs`
Perlin and fractal noise (`Perlin`, also used by layers and the terrain filters), `CloudParams`,
`cloud_field` (density layers), `layer_images` (the 3D cloud layer pictures with light
attenuation), `ground_shadow` (cloud shadows on the map) and `fill_between`.

### `mist.rs`
`Mist` and `Haze` (the settings, part of `View3D`), `stack` (the sheets of low mist over the
valley floors and water) and `HazeView` (how much a distance fades, for one camera).

### `scalebar.rs` and `text.rs`
The 2D scale bar and north arrow, and the 3D bar's settings. `text.rs` holds the label
fonts: TrueType fonts found on the system (`FONT_CHOICES`, drawn with `ab_glyph`) with a
5 × 7 bitmap font as the fallback, number formatting and nice lengths for scale bars.

## 3D and output

### `render3d.rs` (≈2100 lines)
`View3D` (every 3D setting), `Camera`, `Marker3D` (points and floating labels), `Scene` and
`build_scene` (the mesh, base, shadow, water and its shader texture, clouds, bar, arrow,
legend, markers and framing), `render`/`render_with_depth` (the software rasterizer),
`pick_ground` (mouse → ground), `depths` (base and shadow depths), and `web_parts` (the
scene taken apart for the HTML export).

### `liveview.rs`
`LiveView` keeps a picture of the 3D scene up to date (the 3D view and the export preview each
have one): a light, quick picture while the view moves, the full one from a worker thread once it
rests (HOW_IT_WORKS.md §5).

### `strata.rs`
The rock layers on the sides of the base: `Strata` (the settings), `PRESETS` (ready-made rocks)
and `picture`, which paints them once around the base (RENDERING.md, "Rock layers").

### `hq.rs`
`render_highquality` (ray-traced lighting), depth of field (`apply_dof`), titles,
overlays and vignettes (`apply_extras`), GIF writing (`save_gif`), and their settings.

### `mp4.rs`
MP4 video with nothing installed: `Mp4Writer` converts frames to YUV, encodes them as H.264
with the pure-Rust `rusty_h264-encoder` crate and writes the .mp4 boxes (moov first).

### `export.rs`
PNG with DPI, opening files in the system viewer, CSV, OBJ (+ MTL + texture), STL.

### `export_html.rs` and `viewer.html`
Export as HTML. `build_html` packs the scene (DATA_AND_FORMATS.md, "The exported web
page"), `save_html` writes one file, and `save_site` writes a website folder (`index.html`,
`.nojekyll`, `HOW_TO_PUT_ONLINE.txt`). `viewer.html` is the page template: CSS, the panel,
and the WebGL 2 viewer in plain JavaScript (RENDERING.md §9).

## The code box

### `script.rs` (≈2400 lines)
The language (SCRIPTING.md): `lex`, `Parser` (statements, `|>`, arithmetic, calls with
named arguments), `Value`, `Interp` (`eval`, and `call` with every command), `formals`
(argument names per command), `bind`, `Effect` and `MapLook` (what a script asks the window
to do), `data_key` (which data a project uses). Tests run every preset.

### `help.txt`
The command reference shown by `help()`, compiled in.

## Downloads

### `fetch.rs`
Web Mercator tile maths, the tile cache and `curl` fetching, `Square` (a square in a UTM
zone), the sources (`Source`: Terrarium, GMRT, Sentinel-2 2024/2016, USGS, topographic map),
`fetch_elevation`, `fetch_gmrt`, `fetch_imagery`, `find_place` (Nominatim), `write_geotiff`,
the attribution files (`citation`, `write_attribution`) and the job runner (`Job`, `run`,
`start`).

## Assets

- `assets/<sample>.sodem.gz`: the built-in elevation data. Changing it is described in
  BUILDING.md.
- `assets/presets/<preset>.R`: the sample projects. Editing a preset changes what it opens
  with, after a rebuild.
