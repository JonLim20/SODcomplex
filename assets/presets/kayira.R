# SODcomplex sample preset: Kayira, Zambia
# Edit anything, then press Run (Ctrl+Enter). Type help() for every command.
# Elevation data (loaded only if the window shows something else)
use_heightmap(sample = "kayira", detail = 1, swap = FALSE, flip = FALSE,
  beta = "erosion strength=0.6 depth=1 width=2; ridges strength=0.23 size=30 height=0.37", beta_refine = 3)
hm = heightmap

# Colour layers in the panel (Surface colour), bottom first
add_colour_layer(name = "Woodland", color = "#4f6b2a", opacity = 0.85, coverage = 0.75, color2 = "#6f7f3a", color_scale = 80, color_contrast = 1.4, min_altitude = 372, min_alt_fuzzy = 12, max_altitude = 1150, max_alt_fuzzy = 120, max_slope = 32, max_slope_fuzzy = 10,
    breakup = 0.6, feature_scale = 60, roughness = 0.6, contrast = 0.6, seed = 7, variation = 0.25, warp = 0.4,
    displacement = 12, displacement_roughness = 0.9, displacement_size = 1.5, clear = TRUE)
add_colour_layer(name = "trees", color = "#0b622c", opacity = 1, coverage = 0.13, max_altitude = 566, max_alt_fuzzy = 81.064,
    breakup = 0.5, feature_scale = 40, roughness = 0.55, contrast = 1, seed = 18, variation = 0.15,
    displacement = 30, displacement_roughness = 0.7, displacement_size = 2)

# Colour layers that raise the ground: where they lie is decided on the ground before raising
hm_base = hm
hm = add_layer_displacement(hm, hm_base, cellsize = 10, name = "Woodland", color = "#4f6b2a", opacity = 0.85, coverage = 0.75, color2 = "#6f7f3a", color_scale = 80, color_contrast = 1.4, min_altitude = 372, min_alt_fuzzy = 12, max_altitude = 1150, max_alt_fuzzy = 120, max_slope = 32, max_slope_fuzzy = 10,
    breakup = 0.6, feature_scale = 60, roughness = 0.6, contrast = 0.6, seed = 7, variation = 0.25, warp = 0.4,
    displacement = 12, displacement_roughness = 0.9, displacement_size = 1.5)
hm = add_layer_displacement(hm, hm_base, cellsize = 10, name = "trees", color = "#0b622c", opacity = 1, coverage = 0.13, max_altitude = 566, max_alt_fuzzy = 81.064,
    breakup = 0.5, feature_scale = 40, roughness = 0.55, contrast = 1, seed = 18, variation = 0.15,
    displacement = 30, displacement_roughness = 0.7, displacement_size = 2)

map = hm |>
  sphere_shade(texture = "desert", sunangle = 300, colorintensity = 1) |>
  add_colour_layer(hm_base, cellsize = 10, name = "Woodland", color = "#4f6b2a", opacity = 0.85, coverage = 0.75, color2 = "#6f7f3a", color_scale = 80, color_contrast = 1.4, min_altitude = 372, min_alt_fuzzy = 12, max_altitude = 1150, max_alt_fuzzy = 120, max_slope = 32, max_slope_fuzzy = 10,
    breakup = 0.6, feature_scale = 60, roughness = 0.6, contrast = 0.6, seed = 7, variation = 0.25, warp = 0.4,
    displacement = 12, displacement_roughness = 0.9, displacement_size = 1.5) |>
  add_colour_layer(hm_base, cellsize = 10, name = "trees", color = "#0b622c", opacity = 1, coverage = 0.13, max_altitude = 566, max_alt_fuzzy = 81.064,
    breakup = 0.5, feature_scale = 40, roughness = 0.55, contrast = 1, seed = 18, variation = 0.15,
    displacement = 30, displacement_roughness = 0.7, displacement_size = 2) |>
  add_water(water_below(hm, level = 360, min_area = 100), color = "imhof1") |>
  add_shadow(ray_shade(hm, sunaltitude = 40, sunangle = 300, zscale = 6.667, lambert = TRUE), 0.5) |>
  add_shadow(lamb_shade(hm, sunaltitude = 40, sunangle = 300, zscale = 6.667), 0.7)

plot_map(map)

map |> plot_3d(hm, zscale = 6.667, solid = TRUE, solidcolor = "#3a2a14", solidlinecolor = "grey30",
        shadow = TRUE, shadow_darkness = 0.5,
        water = TRUE, waterdepth = 360, watercolor = "#3f7f8f", wateralpha = 0.6,
        water_shader = TRUE, water_deep_color = "#0e4a66", water_depth_scale = 0, water_foam = 0.4, water_waves = 0.5, water_wave_size = 6, water_glint = 0.6, water_sky = 0.7,
        water_wind = 0.5, water_caustics = 0.3, water_deep = TRUE,
        theta = 19.2, phi = 28.2, zoom = 0.5, fov = 33.6, background = "#fffbee")

# render_snapshot("my_map.png")
