# SODcomplex sample preset: Kayira (Starting Scene)
# The Kayira elevation data as it is (no terrain detail, no colour layers, no water), at true
# proportions (vertical exaggeration 1): a template to build on.
# Edit anything, then press Run (Ctrl+Enter). Type help() for every command.
# Elevation data (loaded only if the window shows something else)
use_heightmap(sample = "kayira", detail = 1, swap = FALSE, flip = FALSE)
hm = heightmap

map = hm |>
  sphere_shade(texture = "desert", sunangle = 300, colorintensity = 1) |>
  add_shadow(ray_shade(hm, sunaltitude = 40, sunangle = 300, zscale = 30, lambert = TRUE), 0.5) |>
  add_shadow(lamb_shade(hm, sunaltitude = 40, sunangle = 300, zscale = 30), 0.7)

plot_map(map)

map |> plot_3d(hm, zscale = 30, solid = TRUE, solidcolor = "#3a2a14", solidlinecolor = "grey30",
        shadow = TRUE, shadow_darkness = 0.5,
        theta = 20, phi = 24, zoom = 0.5, fov = 33.6, background = "#fffbee")

# render_snapshot("my_map.png")
