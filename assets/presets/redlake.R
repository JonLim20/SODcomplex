# SODcomplex sample preset: Red Lake, Qikertaq
# Edit anything, then press Run (Ctrl+Enter). Type help() for every command.
# Elevation data (loaded only if the window shows something else)
use_heightmap(sample = "redlake", detail = 1, swap = FALSE, flip = FALSE,
  beta = "ridges strength=0.8 size=40 height=0.6 min_alt=397.393 min_alt_fuzzy=61.613; sharpen strength=0.5 radius=5 amount=1", beta_refine = 3)
hm = heightmap

# Colour layers in the panel (Surface colour), bottom first
add_colour_layer(name = "Rock", color = "#8a8378", opacity = 1, coverage = 1, color2 = "#61584a", color_scale = 70, color_contrast = 1.25, min_altitude = 248.615, min_alt_fuzzy = 145,
    breakup = 0.3, feature_scale = 22, roughness = 0.55, contrast = 0.2, seed = 1, variation = 0.15, warp = 0.36, clear = TRUE)
add_colour_layer(name = "Snow", color = "#f1f0ee", opacity = 1, coverage = 1, min_altitude = 430, min_alt_fuzzy = 100, favour = -0.3, favour_zone = 8,
    breakup = 0.65, feature_scale = 35, roughness = 0.78, contrast = 0.2, seed = 41, variation = 0.15)
add_colour_layer(name = "Forest", color = "#1f5a1a", opacity = 0.85, coverage = 0.95, color2 = "#427b3e", color_scale = 60, color_contrast = 1.8, min_altitude = 68, min_alt_fuzzy = 83, max_altitude = 373, max_alt_fuzzy = 85,
    breakup = 0.63, feature_scale = 35, roughness = 0.65, contrast = 0.2, seed = 35, variation = 0.15,
    displacement = 30, displacement_roughness = 0.7, displacement_size = 2)

# Colour layers that raise the ground: where they lie is decided on the ground before raising
hm_base = hm
hm = add_layer_displacement(hm, hm_base, cellsize = 5.544, name = "Rock", color = "#8a8378", opacity = 1, coverage = 1, color2 = "#61584a", color_scale = 70, color_contrast = 1.25, min_altitude = 248.615, min_alt_fuzzy = 145,
    breakup = 0.3, feature_scale = 22, roughness = 0.55, contrast = 0.2, seed = 1, variation = 0.15, warp = 0.36)
hm = add_layer_displacement(hm, hm_base, cellsize = 5.544, name = "Snow", color = "#f1f0ee", opacity = 1, coverage = 1, min_altitude = 430, min_alt_fuzzy = 100, favour = -0.3, favour_zone = 8,
    breakup = 0.65, feature_scale = 35, roughness = 0.78, contrast = 0.2, seed = 41, variation = 0.15)
hm = add_layer_displacement(hm, hm_base, cellsize = 5.544, name = "Forest", color = "#1f5a1a", opacity = 0.85, coverage = 0.95, color2 = "#427b3e", color_scale = 60, color_contrast = 1.8, min_altitude = 68, min_alt_fuzzy = 83, max_altitude = 373, max_alt_fuzzy = 85,
    breakup = 0.63, feature_scale = 35, roughness = 0.65, contrast = 0.2, seed = 35, variation = 0.15,
    displacement = 30, displacement_roughness = 0.7, displacement_size = 2)

map = hm |>
  sphere_shade(texture = "verdant", sunangle = 315, colorintensity = 1) |>
  add_colour_layer(hm_base, cellsize = 5.544, name = "Rock", color = "#8a8378", opacity = 1, coverage = 1, color2 = "#61584a", color_scale = 70, color_contrast = 1.25, min_altitude = 248.615, min_alt_fuzzy = 145,
    breakup = 0.3, feature_scale = 22, roughness = 0.55, contrast = 0.2, seed = 1, variation = 0.15, warp = 0.36) |>
  add_colour_layer(hm_base, cellsize = 5.544, name = "Snow", color = "#f1f0ee", opacity = 1, coverage = 1, min_altitude = 430, min_alt_fuzzy = 100, favour = -0.3, favour_zone = 8,
    breakup = 0.65, feature_scale = 35, roughness = 0.78, contrast = 0.2, seed = 41, variation = 0.15) |>
  add_colour_layer(hm_base, cellsize = 5.544, name = "Forest", color = "#1f5a1a", opacity = 0.85, coverage = 0.95, color2 = "#427b3e", color_scale = 60, color_contrast = 1.8, min_altitude = 68, min_alt_fuzzy = 83, max_altitude = 373, max_alt_fuzzy = 85,
    breakup = 0.63, feature_scale = 35, roughness = 0.65, contrast = 0.2, seed = 35, variation = 0.15,
    displacement = 30, displacement_roughness = 0.7, displacement_size = 2) |>
  add_water(water_below(hm, level = 77, min_area = 100), color = "imhof1") |>
  add_shadow(ray_shade(hm, sunaltitude = 45, sunangle = 315, zscale = 5.544, lambert = TRUE), 0.5) |>
  add_shadow(lamb_shade(hm, sunaltitude = 45, sunangle = 315, zscale = 5.544), 0.7)

plot_map(map)

map |> plot_3d(hm, zscale = 5.544, solid = TRUE, solidcolor = "#0a0500", solidlinecolor = "grey30",
        shadow = TRUE, shadow_darkness = 0.5,
        water = TRUE, waterdepth = 77, watercolor = "#6adb9e", wateralpha = 0.5,
        water_shader = TRUE, water_deep_color = "#128d5f", water_depth_scale = 0, water_foam = 1, water_waves = 0.65, water_wave_size = 6, water_glint = 0.56, water_sky = 0.86,
        water_wind = 0.61, water_caustics = 0.4, water_deep = TRUE,
        theta = 252.798, phi = 7.6, zoom = 0.197, fov = 50, background = "#87CEEB", pan = c(158.642, -55.215))

render_clouds(hm, zscale = 5.544, sun_altitude = 10, sun_angle = 315,
  start_altitude = 1350, end_altitude = 1450, cloud_cover = 0.4, layers = 30, frequency = 0.005, fractal_levels = 32, attenuation_coef = 1, seed = 630, time = 0,
  taper = 0.14, edge_sharpness = 0.15, wisps = 0.19, silver_lining = 0.2, density = 0.45)

# render_snapshot("my_map.png")
