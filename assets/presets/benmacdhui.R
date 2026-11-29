# SODcomplex sample preset: Ben MacDhui, Scotland
# Edit anything, then press Run (Ctrl+Enter). Type help() for every command.
# Elevation data (loaded only if the window shows something else)
use_heightmap(sample = "benmacdhui", detail = 1, swap = FALSE, flip = FALSE,
  terrain = TRUE, clean = 0, refine = 9, roughness = 2, roughness_size = 27, ridged = 0.7, gullies = 0.27, terraces = 0, terrace_count = 12, strata_irregular = 0, detail_seed = 1,
  debris = 0, debris_size = 2, debris_seed = 1,
  erosion = 0.12, fluvial = 0.3, softness = 0.5, downcutting = 0.23, base_level = 0, thermal = 0.3)
hm = heightmap

# Colour layers in the panel (Surface colour), bottom first
add_colour_layer(name = "geo", color = "#aea79c", opacity = 1, coverage = 0.55, color2 = "#8d8579", color_scale = 22, color_contrast = 1,
    breakup = 0.33, feature_scale = 40, roughness = 0.55, contrast = 1, seed = 35, variation = 0.15, clear = TRUE)
add_colour_layer(name = "gravel", color = "#8a8378", opacity = 0.75, coverage = 0.43, favour = -1, favour_zone = 8,
    breakup = 0, feature_scale = 40, roughness = 0.55, contrast = 1, seed = 52, variation = 0.15)
add_colour_layer(name = "dirt", color = "#987c37", opacity = 1, coverage = 1, color2 = "#987c37", color_scale = 95, color_contrast = 1, max_slope = 24.5, max_slope_fuzzy = 10, favour = -0.15, favour_zone = 8,
    breakup = 0.5, feature_scale = 120, roughness = 0.77, contrast = 0.2, seed = 18, variation = 0.15, warp = 0.64)
add_colour_layer(name = "grass", color = "#cff2a0", opacity = 1, coverage = 0.61, color2 = "#b7e484", color_scale = 95, color_contrast = 1, max_slope = 24.5, max_slope_fuzzy = 10, favour = -0.15, favour_zone = 8,
    breakup = 0.5, feature_scale = 120, roughness = 0.77, contrast = 0.2, seed = 18, variation = 0.15, warp = 0.64)
add_colour_layer(name = "HEATHER", color = "#de35f3", opacity = 0.45, coverage = 0.3, max_slope = 13, max_slope_fuzzy = 10, favour = -0.15, favour_zone = 8,
    breakup = 0.96, feature_scale = 220, roughness = 0.77, contrast = 0.41, seed = 96, variation = 0.6, warp = 0.64)
add_colour_layer(name = "trees", color = "#34480c", opacity = 1, coverage = 0.31, color2 = "#495f26", color_scale = 120, color_contrast = 1, max_slope = 24.5, max_slope_fuzzy = 10, favour = -0.3, favour_zone = 8,
    breakup = 0.6, feature_scale = 280, roughness = 0.62, contrast = 0.8, seed = 40, variation = 0.43, warp = 0.64,
    displacement = 70, displacement_roughness = 1, displacement_size = 2)

# Colour layers that raise the ground: where they lie is decided on the ground before raising
hm_base = hm
hm = add_layer_displacement(hm, hm_base, cellsize = 10, name = "geo", color = "#aea79c", opacity = 1, coverage = 0.55, color2 = "#8d8579", color_scale = 22, color_contrast = 1,
    breakup = 0.33, feature_scale = 40, roughness = 0.55, contrast = 1, seed = 35, variation = 0.15)
hm = add_layer_displacement(hm, hm_base, cellsize = 10, name = "gravel", color = "#8a8378", opacity = 0.75, coverage = 0.43, favour = -1, favour_zone = 8,
    breakup = 0, feature_scale = 40, roughness = 0.55, contrast = 1, seed = 52, variation = 0.15)
hm = add_layer_displacement(hm, hm_base, cellsize = 10, name = "dirt", color = "#987c37", opacity = 1, coverage = 1, color2 = "#987c37", color_scale = 95, color_contrast = 1, max_slope = 24.5, max_slope_fuzzy = 10, favour = -0.15, favour_zone = 8,
    breakup = 0.5, feature_scale = 120, roughness = 0.77, contrast = 0.2, seed = 18, variation = 0.15, warp = 0.64)
hm = add_layer_displacement(hm, hm_base, cellsize = 10, name = "grass", color = "#cff2a0", opacity = 1, coverage = 0.61, color2 = "#b7e484", color_scale = 95, color_contrast = 1, max_slope = 24.5, max_slope_fuzzy = 10, favour = -0.15, favour_zone = 8,
    breakup = 0.5, feature_scale = 120, roughness = 0.77, contrast = 0.2, seed = 18, variation = 0.15, warp = 0.64)
hm = add_layer_displacement(hm, hm_base, cellsize = 10, name = "HEATHER", color = "#de35f3", opacity = 0.45, coverage = 0.3, max_slope = 13, max_slope_fuzzy = 10, favour = -0.15, favour_zone = 8,
    breakup = 0.96, feature_scale = 220, roughness = 0.77, contrast = 0.41, seed = 96, variation = 0.6, warp = 0.64)
hm = add_layer_displacement(hm, hm_base, cellsize = 10, name = "trees", color = "#34480c", opacity = 1, coverage = 0.31, color2 = "#495f26", color_scale = 120, color_contrast = 1, max_slope = 24.5, max_slope_fuzzy = 10, favour = -0.3, favour_zone = 8,
    breakup = 0.6, feature_scale = 280, roughness = 0.62, contrast = 0.8, seed = 40, variation = 0.43, warp = 0.64,
    displacement = 70, displacement_roughness = 1, displacement_size = 2)

map = hm |>
  constant_shade(color = "#c8bfbf") |>
  add_colour_layer(hm_base, cellsize = 10, name = "geo", color = "#aea79c", opacity = 1, coverage = 0.55, color2 = "#8d8579", color_scale = 22, color_contrast = 1,
    breakup = 0.33, feature_scale = 40, roughness = 0.55, contrast = 1, seed = 35, variation = 0.15) |>
  add_colour_layer(hm_base, cellsize = 10, name = "gravel", color = "#8a8378", opacity = 0.75, coverage = 0.43, favour = -1, favour_zone = 8,
    breakup = 0, feature_scale = 40, roughness = 0.55, contrast = 1, seed = 52, variation = 0.15) |>
  add_colour_layer(hm_base, cellsize = 10, name = "dirt", color = "#987c37", opacity = 1, coverage = 1, color2 = "#987c37", color_scale = 95, color_contrast = 1, max_slope = 24.5, max_slope_fuzzy = 10, favour = -0.15, favour_zone = 8,
    breakup = 0.5, feature_scale = 120, roughness = 0.77, contrast = 0.2, seed = 18, variation = 0.15, warp = 0.64) |>
  add_colour_layer(hm_base, cellsize = 10, name = "grass", color = "#cff2a0", opacity = 1, coverage = 0.61, color2 = "#b7e484", color_scale = 95, color_contrast = 1, max_slope = 24.5, max_slope_fuzzy = 10, favour = -0.15, favour_zone = 8,
    breakup = 0.5, feature_scale = 120, roughness = 0.77, contrast = 0.2, seed = 18, variation = 0.15, warp = 0.64) |>
  add_colour_layer(hm_base, cellsize = 10, name = "HEATHER", color = "#de35f3", opacity = 0.45, coverage = 0.3, max_slope = 13, max_slope_fuzzy = 10, favour = -0.15, favour_zone = 8,
    breakup = 0.96, feature_scale = 220, roughness = 0.77, contrast = 0.41, seed = 96, variation = 0.6, warp = 0.64) |>
  add_colour_layer(hm_base, cellsize = 10, name = "trees", color = "#34480c", opacity = 1, coverage = 0.31, color2 = "#495f26", color_scale = 120, color_contrast = 1, max_slope = 24.5, max_slope_fuzzy = 10, favour = -0.3, favour_zone = 8,
    breakup = 0.6, feature_scale = 280, roughness = 0.62, contrast = 0.8, seed = 40, variation = 0.43, warp = 0.64,
    displacement = 70, displacement_roughness = 1, displacement_size = 2) |>
  add_water(water_below(hm, level = 409.142, min_area = 100), color = "#fff4dd") |>
  add_shadow(ray_shade(hm, sunaltitude = 41.978, sunangle = 27.408, zscale = 6.667, lambert = TRUE), 0.5) |>
  add_shadow(lamb_shade(hm, sunaltitude = 41.978, sunangle = 27.408, zscale = 6.667), 0.7) |>
  add_shadow(cloud_shade(hm, zscale = 6.667, sun_altitude = 90, sun_angle = 315, start_altitude = 1000, end_altitude = 1100, cloud_cover = 0.5, layers = 15, frequency = 0.005, fractal_levels = 16, attenuation_coef = 1, seed = 1, time = 0), 0)

plot_map(map)

map |> plot_3d(hm, zscale = 6.667, solid = TRUE, solidcolor = "#362712", solidlinecolor = "grey30",
        shadow = TRUE, shadow_darkness = 0.5,
        water = TRUE, waterdepth = 409.142, watercolor = "imhof1", wateralpha = 0.5, waterlinecolor = "#bfe6e3", waterlinealpha = 0.5,
        water_shader = TRUE, water_deep_color = "#0e4a66", water_depth_scale = 0, water_foam = 0.5, water_waves = 0.5, water_wave_size = 6, water_glint = 0.6, water_sky = 0.82,
        water_wind = 0.5, water_caustics = 0.4,
        theta = 317.332, phi = 17.6, zoom = 0.235, fov = 33.6, background = "#c8e2e0")

# render_snapshot("my_map.png")
