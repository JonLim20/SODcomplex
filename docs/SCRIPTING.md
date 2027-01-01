# The code box language

The code box runs a small language that looks like R and uses the function names of R's
*rayshader* package, so most rayshader recipes run unchanged. It is implemented in
`src/script.rs`. `src/help.txt` is the user-facing reference for every command (shown by
`help()` or `help("topic")`).

## Syntax

```r
# a comment runs to the end of the line
hm = heightmap                       # assignment: =  or  <-
map = hm |>                          # pipe: |>  or  %>%  (the left side becomes the first argument)
  sphere_shade(texture = "desert", sunangle = 300) |>
  add_shadow(ray_shade(hm, sunaltitude = 40, zscale = 30), 0.5)
plot_map(map)
plot_3d(map, hm, zscale = 30, water = TRUE, waterdepth = 360, theta = 20, phi = 24)
render_snapshot("view.png")
x = (2 + 3) * 4 ^ 2 / -1             # numbers, + - * / ^, unary minus, brackets
v = c(1, 2, 3)                       # vectors
```

- **Statements** end at a new line or `;`. A line that ends in an operator (such as `|>`
  or `,`) or inside open brackets carries on to the next line.
- **Literals**: numbers (with exponents), `"text"` or `'text'`, `TRUE`/`T`, `FALSE`/`F`,
  `NULL`/`NA`.
- **Calls**: positional and named arguments, `f(a, b, name = value)`. Arguments are matched
  as in R. Each function lists its formal argument names in `formals()`; `bind()` places
  positional arguments into the formals still free, in order, and refuses unknown names
  with a helpful message.
- **Pipe**: `a |> f(b)` becomes `f(a, b)`, and `a |> f` becomes `f(a)`.
- There are no loops, conditions or user functions. The language describes a recipe, not a
  program.

## Values

| Value | Meaning |
|---|---|
| `Num`, `Str`, `Bool`, `Null` | the usual |
| `List` | a vector, `c(...)` |
| `Matrix` | an elevation (or shadow, or mask) grid, shared (`Arc<Grid>`) so passing it around is free |
| `Image` | a coloured map, shared (`Arc<Img>`) |

Arithmetic works element by element on matrices, and between a matrix and a number
(`arith`). Typing an expression on its own prints a short description in the output box
(`<matrix 500 x 500, values 342 .. 1349>`).

At start the interpreter defines `heightmap` (and `elevation`), the heights shown in the
window, and `pi`.

## How a script affects the window

The interpreter runs on the **script worker** thread with copies of the heights, the 3D
settings and the camera. It never touches the window. Commands do their computing (shading,
shadows, water, clouds...) right there, and record what the window should do as **effects**
in `Output.effects`. The window applies them in order afterwards (see HOW_IT_WORKS.md §6):

- `use_heightmap(...)` → `Effect::UseData`: the window loads that file or sample, but only
  if it shows something else, so running a project twice doesn't reload its data.
- `plot_map(map)` → `ShowMap`; `plot_3d(map, hm, ...)` → `Plot3D` with a complete `View3D`
  and `Camera`.
- `render_camera(...)` → `Camera`; `render_clouds(...)` → `Clouds`; `render_legend(...)` →
  `Legend`; `add_vector_layer(...)`, `add_raster_layer(...)` and `add_colour_layer(...)`
  without a map set those panel parts.
- `render_snapshot(...)`, `render_highquality(...)`, `render_movie(...)`, `save_obj(...)`,
  `save_3dprint(...)`, `save_html(...)` → saving effects. The window waits until earlier
  effects have finished before running each one.
- While shading, the interpreter notes what made each matrix (`Made`: ray_shade with which
  sun, water by which level...). When `add_shadow` or `add_water` use them, it fills in a
  `MapLook`. At the end of the run that becomes `Effect::MapLook`, so the panel takes on the
  project's 2D look (sun, shadows, water). Changing one setting afterwards then keeps the
  rest of the project's look rather than resetting to the panel's defaults.

Errors stop the run at the failing line and print `Error (line n): ...`. Effects before the
error still apply.

## From the panel to code

"Code from current settings" writes the panel's state as a script (`JApp::make_code`):

1. `use_heightmap(...)`: the data and its detail, swap, flip and terrain details settings
   (`data_code`);
2. the layers the panel keeps: vector layers (with their 3D points and labels), the raster
   and the colour layers (`project_head`);
3. the map recipe `map = hm |> ...` and `plot_map(map)`, `plot_3d(...)` with every 3D and
   camera setting, and `render_mist(...)`, `render_haze(...)` and `render_clouds(...)` when they are on (`pipeline::to_code`),
   and `picture_extras(...)` for the pictures' title, picture on top and vignette.

Saving a project writes exactly this script. Running it rebuilds the same panel state, so
code and panel stay two views of one thing.

## Adding a command

1. Add its formal argument names to `formals()` in `script.rs`, for example
   `"my_command" => &["hm", "strength", "zscale"]`.
2. Add a branch in `Interp::call`:

   ```rust
   "my_command" => {
       let hm = a.matrix("hm")?;              // required matrix argument
       let k = a.f("strength", 0.5)?;         // number with a default
       let out = my_module::do_it(&hm, k);
       Ok(Value::Matrix(Arc::new(out)))
   }
   ```

   `Bound` has typed getters (`f`, `text`, `boolean`, `matrix`, `image`...) that give
   readable errors. To change the window, push an `Effect` instead of, or as well as,
   returning a value.
3. If it needs a new effect, add it to `enum Effect` and handle it in
   `JApp::apply_state_effect` or `process_pending` in `app.rs` (saving effects).
4. Document it in `src/help.txt`.
5. If the panel can make the same thing, write it in `pipeline::to_code` (or `make_code`) so
   saved projects include it.

## Examples

The presets in `assets/presets/*.R` are complete projects. They're the best examples of
real scripts, from the plain starting scene (`kayira_start.R`) to projects with colour
layers and displacement (`kayira.R`, `benmacdhui.R`) and land with sea floor
(`suungaaciq.R`).
