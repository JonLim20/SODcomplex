# The algorithms

All pictures are `Img`: linear-light RGBA in `f32`. Colours given as names or `#hex` are
sRGB and are decoded to linear on the way in (`grid::lin3`). They are encoded back to sRGB
only when shown or saved (`Img::to_srgba8`). Shadow and mask grids hold 0 (dark/none) to 1
(lit/full). Grid row 0 is north, and x grows east. Angles follow rayshader: the sun's
direction is a compass bearing (0 = north, 90 = east, clockwise), and its altitude is
degrees above the horizon.

## 1. Surface colour (shade.rs)

- **`calculate_normals(hm, zscale)`**: the surface normal of every cell from its neighbours,
  with heights divided by `zscale` so they share units with the cell spacing.
- **`sphere_shade`** (rayshader's signature look) maps each normal onto a hemispherical
  colour texture:
  - the texture radius is `(1 − n_z) × centre`, so flat ground takes the middle and steep
    slopes the rim;
  - the direction is the azimuth the slope faces minus the sun angle, so the "lit" side of
    the texture always faces the sun.
  - Textures are made by `create_texture(highlight, shadow, left, right, centre)` from five
    colours. Built-in sets are `imhof1–4`, `desert`, `bw` and `unicorn`. `colorintensity`
    sets the normal's zscale (1 / intensity).
- **`height_shade`**: elevation mapped through a palette. The palettes are interpolated colour
  stops, including Fabio Crameri's scientific colour maps.
- **`constant_shade`**: a single colour.

## 2. Light and shadow (shade.rs)

- **`lamb_shade`** (Lambert): the dot product of the surface normal and the sun direction,
  divided by its maximum, with negatives set to 0. Following rayshader's C++, the normal is
  the unrenormalised average of the two triangle normals at the cell (east/south and
  west/north).
- **`ray_shade`** (cast shadows): from every cell, rays march towards the sun one cell at a
  time.
  - Ten altitudes spread across the sun's disc (`sun_anglebreaks`, 0.533° wide by default;
    "sun size" widens it for softer edges).
  - A ray is blocked when the terrain rises above it. The search stops at the highest point
    of the map or at the farthest distance a ray could still be blocked.
  - The light value comes from rayshader's bisection over the sorted altitudes
    (`shadow_search`, reproduced exactly; a unit test compares it with rayshader).
  - With `lambert = TRUE` the result is multiplied by `lamb_shade`. Rows run in parallel.
- **`ambient_shade`** (ambient occlusion): `ray_shade` from `sunbreaks` compass directions,
  each with 17 sky altitudes (90·cos 5°…85°) and a short search distance, averaged. Open
  ground scores near 1, and valley floors and gullies lower.
- **`ao_strength`**: rayshader's occlusion is faint (about 0.90–1 on 30 m data), so a
  strength above 1 deepens it. The occlusion `o = 1 − value` is softened over 3 × 3 cells,
  and each value becomes `(1 − o)·exp(−o·gain)`. The gain is set from the terrain so the
  most enclosed 1% of cells keep `1 − 0.4·(strength − 1)` of their light. The roll-off is
  smooth (never flat black) and open ground stays lit. The panel defaults to 2.5; code
  defaults to 1 (rayshader's values).
- **`add_shadow(img, shadow, max_darken)`**: each pixel is multiplied by
  `max_darken + s·(1 − max_darken)`, so `max_darken` is the darkest a shadow can make it.
- **`add_overlay`**: alpha compositing (contours, rasters drawn as overlays).

## 3. Water (shade.rs)

- **`water_below(hm, level, min_area)`**: 4-connected regions of cells at or below the level
  become water if they are larger than `min_area` cells (default: 1/400 of the map). Only
  ground that really lies below the level is flooded; rayshader's `pmax` trick also fills
  every flat area above it.
- **`detect_water`**: rayshader's flat-area detection. A cell counts as flat when
  `normal_z ≥ cutoff`. Connected flat patches larger than `min_area` become water,
  optionally only those below a height.
- **`add_water`**: paints water cells in the chosen water colour (named sets such as
  `imhof1`, or any colour).

## 4. Colour layers (layers.rs)

Colour layers are distribution shaders in the style of Terragen. Each layer has a colour (or
a texture of colour variation) laid where the ground allows. The mask (`mask`) is the
product of:

- **altitude and slope limits**, each fading in over its own fuzzy zone (`ramp`);
- **lean**: slopes facing away from a compass direction lose the layer;
- **favour hollows or rises**: height above or below the surrounding ground (a box blur
  over `favour_zone` cells), in standard deviations;
- a **painted mask** (the layer's paintbrush picture), and for a **child layer**, the mask of
  the layer under it;
- × **coverage**.

**Fractal breakup** then turns soft densities into patches with ragged edges. Fractal noise
(octaves from the feature scale and roughness, optionally warped by a slow noise) becomes a
threshold spread evenly over 0..1. A cell is covered where its density beats the threshold;
the contrast sets how sharp that edge is.

The layers are painted bottom first (`apply`). The panel lists the top layer first, so the
top of the list is painted on top. A raster that colours the surface (such as a satellite
image) has a row of its own in that list: layers with `above_raster` are painted after it, the
others before it. A layer can also **displace** the ground (`displace`):
it raises or lowers the heights where it lies, for example woodland canopy above the
terrain. Where layers lie is decided on the undisplaced ground (`hm_base`), so displacement
never feeds back into the masks.

## 5. Terrain details (detail.rs, beta.rs)

`detail::apply_cell` reshapes the terrain, deterministically: the same settings always give
the same heights, and a unit test checks this. It runs three steps:

1. **Clean up** (the Elevation data section's "Clean up stripes"): 3 × 3 median passes with a
   little smoothing. Fine stripes and whole-metre steps common in DEMs disappear, while real
   edges stay.
2. **Finer grid** (`beta_refine`): when filters are on, grids up to about 1600 cells a side
   may be made up to 12× finer with Catmull-Rom interpolation. The filters can then draw
   finer channels and dunes.
3. **The filter stack** (the "Terrain details" section, `beta.rs`): an ordered stack of quick
   filters, modelled on the filter stacks of landscape tools such as World Creator.

Each filter has a strength (0–1.5), two settings, a seed for patterned filters, and
**limits** like a colour layer's:

- a minimum and maximum altitude (elevation units);
- a minimum and maximum slope (degrees);
- the compass direction the ground faces, with a ± spread.

Each limit fades in over its own fuzzy zone (smoothstep), and the limits multiply into a
mask. Flat ground under about 2–10° has no facing, so it stays in. The result is
`h + (filtered − h)·strength·mask`. Missing cells are filled for the work and restored
afterwards.

Older projects may still name the settings of an earlier terrain detail system
(`terrain = TRUE`, `roughness`, `gullies`, `erosion`...). They still run: those settings are
accepted and ignored, with a note in Output.
| Filter | Method |
|---|---|
| erosion | Priority-flood drainage (pits filled to spill points, D8 receivers, flow accumulated from the highest cells down). Stream power is `√area × tan(slope)`, normalised by its 99.5th percentile. The cut is a narrow blur plus a wide blur (valley width) of that field, times depth × 6% of the relief |
| talus | Jacobi passes: material flows between 4-neighbours wherever their difference exceeds `tan(angle)·cell`, at 0.2 of the excess per pass, which conserves volume |
| sediment | Where the blurred surface is above the ground (hollows), it fills up towards it by `fill` |
| terraces | `t = (h−lo)/range·steps + wobble`; ledges from `frac(t)^(1+7·sharpness)` |
| ridges | Ridged multifractal noise (`(1−|n|)²` over 4 octaves) weighted by height, plus the crest's height above its blurred surroundings |
| warp | Domain warp: the heights resampled at positions pushed by two fBm fields |
| noise | fBm with amplitude `size·cell/4` and roughness-controlled gain |
| dunes | An asymmetric profile (78% windward rise, 22% slip face) along the downwind axis, with crests wandering by fBm, sized by `wavelength·cell·0.07`, faded out on slopes over about 6–18° |
| smooth / sharpen | A three-pass box blur (near Gaussian); sharpen adds `amount·(h − blur)` |
| curve | Gamma on the normalised height, blended with an S-curve by `contrast` |
| plateau | A soft knee flattening heights above a level by `flatness` |

Each filter is one or a few passes over the grid, run in parallel with rayon. On 1000 × 1000
cells each takes 9–220 ms, with erosion the slowest (`cargo test beta::tests::timing --
--ignored --nocapture`). In code the stack is one text:
`use_heightmap(..., beta = "erosion strength=1 depth=1.2 width=2; talus angle=38 min_slope=15 min_slope_fuzzy=20", beta_refine = 2)`.
The limit keys are `min_alt`, `max_alt`, `min_slope`, `max_slope`, `facing` and
`facing_spread`, each with a matching `_fuzzy` key.

## 6. Clouds (clouds.rs)

`cloud_field` builds a stack of density layers between a start and end altitude:

- **Density**: 3D fractal Perlin noise, sampled at (x, layer, z) with time as an offset, then
  rescaled so the `cloud_cover` share of the sky is cloud (rayshader's `render_clouds`).
- **SodComplex's shape additions**, all off by default:
  - taper towards the top (rounded crowns);
  - sharper edges;
  - wisps that fray the thin edges;
  - streaks (the pattern stretched along a direction, for cirrus);
  - a lead-in warp;
  - drift with time and a density multiplier.
- **3D**: `layer_images` turns each layer into an RGBA picture with light falling through the
  layers above (attenuation). In the 3D scene the layers are see-through quads at their
  altitudes.
- **2D**: `ground_shadow` marches from each ground cell towards the sun through the density
  layers, so the map darkens under the clouds (cloud shadows).

### Mist and haze (mist.rs)

- **Mist** (`mist::stack`) is 14 see-through sheets draped over the smoothed valley floors:
  - the floor is the lowest ground nearby (or the water), smoothed by no more than it was
    widened, so it never rises above the ground;
  - high, steep or raised ground holds less of it (`settle`);
  - each sheet fades where it nears the ground, so there is no hard line on the hillsides, and
    at the map's edge or a cut-out outline;
  - Perlin noise makes the banks and gaps (`patchiness`, `patch_size`) and an uneven top.
  - The result is kept in `memo.rs`, as both the fine and the quick scene need it.
  - See-through parts are drawn water first, then mist, then clouds and points (the other way
    round from below), as their triangles differ too much in size to sort by distance.
- **Haze** (`mist::HazeView`) mixes every pixel of the land, water, mist and clouds towards the
  haze colour by its distance along the line of sight, measured from the land's nearest corner
  to its farthest. Looking straight down that range is small, so it is never taken as less than
  0.8 of the land's width. The base's visible sides, bar, arrow, points and labels stay clear.

Both are part of `View3D`, so pictures, films, high-quality renders and the HTML export have
them too. The flat 2D map doesn't.

## 7. The 3D renderer (render3d.rs)

### Building the scene

`build_scene(hm, texture, view, clouds, base_picture, hq, max_cells)` makes a list of
vertices (position, uv), opaque and see-through triangles with a material each (texture,
repeated texture or flat colour; opacity; lit or not), lines and labels.

Scene coordinates are measured in **cells**:

```text
x = column − (w−1)/2     (east)
y = elevation / zscale   (up)
z = row − (h−1)/2        (south)
```

The parts of the scene:

- **Terrain**: a grid of every `step`-th cell (step = ⌈longer side / max_cells⌉, keeping the
  last row and column). Each cell whose four corners have data becomes two triangles,
  textured with the 2D map. The 3D view uses no lighting of its own: the map is already
  shaded, as in rayshader.
- **Base**: walls along the outline of the valid cells down to the base depth, and a bottom.
  A round or hexagonal `baseshape` masks the grid first, and the bottom then follows the
  outline triangle by triangle. Optional edge lines, and a picture wrapped around the walls.
- **Rock layers** (`strata.rs`, `View3D::strata`): made-up strata on the walls, painted into one
  picture that runs once around the base. A column is a place on the outline; the rows go from
  the ground there down to the bottom of the base, so the walls' texture coordinates are simply 0
  at the top and 1 at the bottom. Each dot's depth is a mix of its share of the way down
  ("Follow the land" = 1) and its level below the highest edge (0), plus folds, lean and small
  waves from Perlin noise at the dot's real place, so layers join at the corners. The depth
  picks a layer (uneven boundaries, a shade per layer, thin beds inside), then come streaks of
  grain, the rough deep rock, mineral veins (thin lines where a noise crosses zero), stones on a
  loose lattice, and the band under the ground, and last the plain base colour is mixed in
  ("Transparency", `fade`). The last two pictures are kept, so the quick and
  the full view share one, and half-height copies are used where a wall covers few pixels (mixed
  where one takes over from the next), so thin layers don't flicker. Borders are blended over at least one dot of the picture
  (`dot`), so they never show as steps, and each wall is split into six from top to bottom so the
  layers run straight across its triangles. While a slider is dragged the picture is painted at a
  quarter of the size (`quick`). "Sharpen rock" (`sharpen`) runs the satellite pictures' unsharp
  mask (`raster::unsharp`) over each of the half-height copies on its own, so it looks the same
  near and far; the plain picture is kept, so moving that slider doesn't paint it again. A picture on the sides takes the place of the rock layers.
- **Ground shadow**: a blurred mask of the model's footprint, coloured from the background
  darkened in CIE L\* by `shadow_darkness`, on a quad below the base.
- **Water**: a see-through box at the water level with a surface, walls where the terrain
  edge is below the water, and the shoreline. The shoreline is traced across the same
  triangles that draw the terrain, so it lies exactly on the visible surface. With the
  **water shader** on, the surface is a texture (`water_texture`):
  - deep and shallow colours by depth (or by distance from the shore);
  - foam near the shore;
  - wind patches and ripples (Perlin noise), sun glint and caustics.

  The water also reflects: the land above the water, mirrored in its plane, is drawn into a
  reflection picture at render time and mixed in by viewing angle (Fresnel), and the cloud
  layers are mirrored too.
- **Mist**: a mesh of up to 64 x 64 cells per sheet, left out where nothing shows.
- **Clouds**: one textured quad per layer.
- **Scale bar** (rayshader `render_scalebar`): alternating prisms beside the model with end
  labels; `shift_y` raises or lowers it. **North arrow** (`render_compass`): a bevelled disc
  with an arrow and "N"; `shift_x` slides it left or right. Both shifts are shares of the
  model's longer side.
  **Legend** on the ground: the key's picture laid flat beside the model.
- **Points**: UV spheres (fewer facets when there are thousands). **Floating labels**: a
  leader line from the ground or point up to the label's height, then the text as a
  billboard (with halo, background panel and border).
- **3D objects** (`objects.rs`): each model, 1 tall, is turned about the vertical axis and
  scaled to its height in metres. Across it is scaled by the cell size (metres per cell), and
  up by zscale like the terrain. It is set down at the lowest ground found at its centre and at
  eight points round its reach, so its base never floats on a slope. Its triangles are flat
  colours (the main part optionally recoloured), lit by the headlight in the 3D view and by
  the traced sun in high-quality renders.
- **Framing**: the bounding box of the terrain, base, shadow, markers and objects gives a
  centre and a radius. The camera always fits this sphere.

### Camera and projection

`Camera { theta, phi, zoom, fov, pan }`: `theta` turns around the vertical axis, `phi` tilts
(90 = straight down), `zoom` < 1 is closer, `fov` is the field of view (0 = orthographic),
and `pan` moves the centre across the ground (east, south) in cells.

```text
centre c = scene centre + (pan_x, 0, pan_z)
q  = p − c
x1 = q.x·cosθ − q.z·sinθ           z1 = q.x·sinθ + q.z·cosθ
y2 = q.y·cosφ − z1·sinφ            z2 = q.y·sinφ + z1·cosφ
half = min(width, height) / 2

perspective (fov > 0):  d = radius / sin(fov/2)       camera distance (fixed)
                        t = tan(fov/2) · zoom          zoom narrows the view
                        depth = d − z2
                        screen = (cx + x1·k, cy − y2·k),  k = half / (depth · t)
orthographic (fov = 0): s = half / (radius · zoom)
                        screen = (cx + x1·s, cy − y2·s)
```

The camera doesn't move closer when zooming; zoom narrows the view, as rgl's does, so
framing stays stable. The HTML viewer uses exactly these formulas, which is why its first
view matches the program.

### Rasterizing

`render_with_depth` projects every vertex once (in parallel), then:

1. sorts the triangles into bands of 32 rows;
2. draws the reflections into their own picture (when the water reflects);
3. fills opaque triangles band by band in parallel, using a z-buffer, perspective-correct
   texture coordinates and bilinear texture sampling;
4. draws see-through triangles far to near with blending (pixels under them are kept in display
   values meanwhile, and cloud and mist pictures are too, so dozens of sheets blend quickly);
5. draws lines with a depth tolerance (so they aren't lost in the surface they lie on),
   with widths, dashes, and a `through` value that lets them show through clouds;
6. draws labels last, nearest first. Floating labels hidden behind terrain are skipped.
   With "keep clear" on, a label is raised above the labels in its way, with a thin line
   from where it would have been, or left out if there's no room.

Supersampling (`ss`, 1–4) renders at a multiple of the size and averages down. The function
also returns per-pixel depth for depth of field. Lit materials (points, the scale bar) use
headlight shading: `0.45 + 0.55·max(|n_z|, 0.6·|n_y|)` of the normal in view space.

## 8. High-quality renders and extras (hq.rs)

`render_highquality` replaces the 3D view's flat texture with ray-traced light:

- the model and a ground around it are joined into one height field (the base is solid
  down to the ground);
- `ray_shade` over a sun disc of the chosen size gives soft sun shadows, including the
  model's shadow on the ground. `ambient_shade` with many directions gives sky light;
- each surface point gets `albedo × (sun colour × sun visibility × N·L × strength + sky
  colour × sky visibility × strength)`, plus cloud shadows;
- water absorbs light with depth, so the water colour shows through, and reflects a little
  sky;
- exposure is applied as `1 − e^(−c·exposure)`;
- the ground is a **shadow catcher**: it keeps the background colour wherever it is fully
  lit, so only the shadow shows, and it fades out before its edge.

The lit texture then goes through the normal rasterizer.

There are two looks (`HqSettings::match_view`):

- **Like the 3D view** (the default; `look = "view"` in code). The first render should look
  like the scene the person is working on, so the traced light only reshapes the map's own
  colours and light. Each cell is `map colour × (1 + relight × (ratio − 1))`. Here `ratio` is
  the traced sun and sky light divided by that of open, sunlit flat ground, per channel, clamped
  to 0-1.6. Open flat ground therefore keeps exactly its colour, and the sun and sky colours
  only tint the shade. Neither the exposure curve nor the cloud shadows are applied again
  (both are already in the map). The rest also follows the 3D view:
  - the water is the 3D view's water layer;
  - the ground shadow is on or off with the 3D view's, and runs from the background to the
    3D view's shadow colour;
  - the base, objects and points are lit from the camera (`HqScene::headlight`).

  `relight` is chosen when the render starts unless set: 0.25 when the map has its own sun
  shading, else 0.6. The test `like_the_3d_view_keeps_the_views_look` measures the mean colour
  difference from the 3D view's picture: 0.009 with no traced light, against 0.043 fully re-lit.
- **Fully re-lit** (`look = "relit"`): the steps listed above, unchanged.

In both looks the scene's framing (`Scene::center`, `radius`) is taken from the 3D view's own
scene. The render's ground lies at the foot of the base rather than at the 3D view's shadow
depth, and that used to shift the model in the picture.

Picture extras:

- `apply_dof`: depth of field from the depth buffer. The blur grows with distance from the
  focus, and bright spots bloom into bokeh discs.
- `apply_extras`: a title (any installed font), an overlay picture and a vignette.
- `save_gif`: an animated GIF.
- MP4 turntables: `mp4.rs` (`Mp4Writer`) turns each frame into 4:2:0 YUV (BT.709), encodes it
  as H.264 with the pure-Rust `rusty_h264-encoder` crate (constant quality, a keyframe every
  2 seconds) and writes the .mp4 itself, with the index at the front so it plays while loading.

## 9. The HTML viewer (export_html.rs + viewer.html)

**The exporter** builds a page that reproduces the 3D view in a browser with WebGL 2:

1. Builds the scene again at the chosen detail, **without points and labels** (the page draws
   those itself so they can be switched off), and takes it apart (`render3d::web_parts`):
   - **Vertices** used by the kept triangles.
   - **Triangles** grouped by material: opaque first, then see-through.
   - **Materials, lines and fixed labels.**
   - The ground **shadow**: a white picture whose opacity is the shadow, so it darkens any
     background.
2. The **terrain** isn't sent as triangles. Its heights on the same columns and rows are
   quantised to 16 bits, and the page rebuilds the mesh. Flat copies of the terrain's outline
   (the bottom of a round base, a round water surface) are sent as "planes" and rebuilt the
   same way. Everything else is deduplicated and sent as `Float32`/`Uint32` arrays.
3. All numbers are packed into one binary blob, gzip-compressed and base64-encoded inside a
   `<script>` tag. Pictures become JPEG (PNG where they have transparency) data URLs. The map
   picture is shrunk by box averaging to the chosen size.
4. A JSON block holds the camera, the framing (centre, radius), the materials, the groups,
   the points (centre, radius, colour, opacity), the floating labels (position, line, text
   style), the key's picture and the background.

**The page** (`viewer.html`, a template with `%%TITLE%%`, `%%BG%%`, `%%META%%` and
`%%DATA%%` filled in):

- **Decoding**: `atob`, then `DecompressionStream("gzip")` into an `ArrayBuffer`; typed-array
  views onto it.
- **Geometry**: rebuilds the terrain mesh and smooth vertex normals from the heights, the
  planes and the point spheres.
- **Camera**: the matrices are built from the formulas in §7. The view matrix's rows are the
  rotation's rows. The projection maps `x·half/(W/2)/t` and `y·half/(H/2)/t` with the
  perspective divide on the distance, or an orthographic projection for fov = 0.
- **Drawing**:
  - opaque groups first (pushed back with polygon offset so lines stay visible), then lines;
  - then see-through groups far to near, without depth writes: the ground shadow first, then
    water, clouds and see-through points.
  - **Water reflections** (when the scene's shaded water reflects): before the main pass,
    each frame draws the terrain into an off-screen picture the size of the canvas. It uses
    the view matrix mirrored about the water level (`y → 2·level − y`), discards fragments
    whose unmirrored height is below the water, and adds the cloud layers when they reflect.
    It is cleared to the sky colour with alpha 0, so alpha marks where something was
    mirrored. The water surface then samples it at its own screen position, mixed in with
    the same rules as the program (§7):
    - Schlick Fresnel (2% straight down);
    - the amount `water_sky × (0.3 + 0.7·√F) × (1 − 0.45·rough)`;
    - the lookup shifted by ripple noise × roughness × 5 px;
    - open sky at half strength;
    - rough water blurred towards the sky.

    The roughness (wave strength × the wind patches) comes baked into a small picture.
  - One shader handles textures, flat colours and vertex colours. It decodes sRGB to linear,
    applies the headlight for lit materials, adds the optional extra sunlight (smooth
    normals on the terrain, face normals elsewhere, `mix(1, 0.28 + 1.05·N·L, strength)`) and
    brightness, then re-encodes. With sunlight 0 and brightness 1, the colours pass through
    unchanged.
- **Labels**: drawn on a 2D canvas over the WebGL canvas, with the program's placement rules:
  - nearest first, anchored above the leader line;
  - raised to keep clear where asked;
  - halo, background panel and border;
  - a label or a leader-line segment hidden behind the ground isn't drawn. The page tests this
    by walking along the line of sight over the bilinearly sampled heights.
- **The key**: an image placed and scaled like the program's (position and margin relative
  to the shorter side).
- **Controls**:
  - drag to turn (0.4°/px, 0.3°/px);
  - wheel or pinch to zoom (clamped 0.05–4);
  - right-drag, Shift-drag or two fingers to pan, with the program's pan formula;
  - turn slowly at a chosen speed;
  - reset view;
  - sunlight strength, brightness, and background colour (the shadow's colour follows the
    background through the same CIE L\* darkening);
  - the **sun dial**, a canvas showing the sky from above with north at the top. The angle
    around the centre is the sun's direction (`atan2(dx, −dy)`, clockwise from north), and
    the distance from the centre is `90° − height` (rim = horizon, clamped to 2°; middle =
    overhead). Dragging it sets both; it turns sunlight up to 60% if it was off;
  - points and labels on or off;
  - **hiding the panel**: its ✕ (or the H key) hides it completely, leaving a small ☰ button in
    the corner that brings it back (or H). The page opens with the panel hidden when exported
    with "Show the settings panel" off (`"panel": false` in the page data), or when the
    address ends in `#nopanel`.
