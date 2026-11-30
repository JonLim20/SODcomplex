# SODcomplex sample preset: Tasik Kenyir, Malaysia
# Edit anything, then press Run (Ctrl+Enter). Type help() for every command.
# Elevation data (loaded only if the window shows something else)
use_heightmap(sample = "tasikkenyir", detail = 1, swap = FALSE, flip = FALSE,
  terrain = TRUE, clean = 0, refine = 3, roughness = 0.38, roughness_size = 8, ridged = 0.9, gullies = 1.1, terraces = 0, terrace_count = 12, strata_irregular = 0, detail_seed = 1,
  debris = 0, debris_size = 2, debris_seed = 1)
hm = heightmap


# Colour layers in the panel (Surface colour), bottom first
add_colour_layer(name = "Layer 2", color = "#fbeace", opacity = 0.47, coverage = 0.19,
    breakup = 0.5, feature_scale = 40, roughness = 0.55, contrast = 1, seed = 18, variation = 0.15, clear = TRUE)
add_colour_layer(name = "vegetation", color = "#376205", opacity = 1, coverage = 0.8, color2 = "#5a9525", color_scale = 60, color_contrast = 1, min_altitude = 200, min_alt_fuzzy = 55,
    breakup = 0.5, feature_scale = 40, roughness = 0.35, contrast = 0.2, seed = 1, variation = 0.15,
    displacement = 20, displacement_roughness = 0.83, displacement_size = 1.15)

# Colour layers that raise the ground: where they lie is decided on the ground before raising
hm_base = hm
hm = add_layer_displacement(hm, hm_base, cellsize = 15, name = "Layer 2", color = "#fbeace", opacity = 0.47, coverage = 0.19,
    breakup = 0.5, feature_scale = 40, roughness = 0.55, contrast = 1, seed = 18, variation = 0.15)
hm = add_layer_displacement(hm, hm_base, cellsize = 15, name = "vegetation", color = "#376205", opacity = 1, coverage = 0.8, color2 = "#5a9525", color_scale = 60, color_contrast = 1, min_altitude = 200, min_alt_fuzzy = 55,
    breakup = 0.5, feature_scale = 40, roughness = 0.35, contrast = 0.2, seed = 1, variation = 0.15,
    displacement = 20, displacement_roughness = 0.83, displacement_size = 1.15)

map = hm |>
  sphere_shade(texture = "desert", sunangle = 315, colorintensity = 1) |>
  add_colour_layer(hm_base, cellsize = 15, name = "Layer 2", color = "#fbeace", opacity = 0.47, coverage = 0.19,
    breakup = 0.5, feature_scale = 40, roughness = 0.55, contrast = 1, seed = 18, variation = 0.15) |>
  add_colour_layer(hm_base, cellsize = 15, name = "vegetation", color = "#376205", opacity = 1, coverage = 0.8, color2 = "#5a9525", color_scale = 60, color_contrast = 1, min_altitude = 200, min_alt_fuzzy = 55,
    breakup = 0.5, feature_scale = 40, roughness = 0.35, contrast = 0.2, seed = 1, variation = 0.15,
    displacement = 20, displacement_roughness = 0.83, displacement_size = 1.15) |>
  add_water(water_below(hm, level = 200, min_area = 100), color = "#fff4dd") |>
  add_shadow(ray_shade(hm, sunaltitude = 45, sunangle = 315, zscale = 7.5, lambert = TRUE), 0.5) |>
  add_shadow(lamb_shade(hm, sunaltitude = 45, sunangle = 315, zscale = 7.5), 0.7) |>
  add_shadow(cloud_shade(hm, zscale = 7.5, sun_altitude = 60, sun_angle = 315,
    start_altitude = 1000, end_altitude = 1100, cloud_cover = 0.39, layers = 15, frequency = 0.005, fractal_levels = 32, attenuation_coef = 1, seed = 1, time = 0,
    taper = 0.05), 0.3)

plot_map(map)

map |> plot_3d(hm, zscale = 7.5, solid = TRUE, solidcolor = "#312005", solidlinecolor = "grey30",
        shadow = TRUE, shadow_darkness = 0.5,
        water = TRUE, waterdepth = 200, watercolor = "#175e85", wateralpha = 0.5,
        water_shader = TRUE, water_deep_color = "#1375a0", water_depth_scale = 0, water_foam = 0.5, water_waves = 0.5, water_wave_size = 6, water_glint = 0.6, water_sky = 0.82,
        water_wind = 0.5, water_caustics = 0.4, water_deep = TRUE,
        theta = 67.467, phi = 14, zoom = 0.218, fov = 33.6, background = "#fffbee")

render_clouds(hm, zscale = 7.5, sun_altitude = 10, sun_angle = 315,
  start_altitude = 1000, end_altitude = 1100, cloud_cover = 0.39, layers = 15, frequency = 0.005, fractal_levels = 32, attenuation_coef = 1, seed = 1, time = 0,
  taper = 0.05)

# render_snapshot("my_map.png")
