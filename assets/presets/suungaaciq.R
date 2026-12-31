# SODcomplex sample preset: Suungaaciq, Alaska
# A 100 km square of Prince William Sound, land and sea floor (GMRT v4.5, about 60 m cells;
# Ryan et al. 2009, CC BY 4.0), with the sea filled to 30 m.
# It opens at 1000 x 1000 cells of 99.99 m, which is the zscale for true heights.
# Edit anything, then press Run (Ctrl+Enter). Type help() for every command.
# Elevation data (loaded only if the window shows something else)
use_heightmap(sample = "suungaaciq", detail = 1, swap = FALSE, flip = FALSE)
hm = heightmap

map = hm |>
  sphere_shade(texture = "imhof1", sunangle = 7.595, colorintensity = 1) |>
  add_shadow(ray_shade(hm, sunaltitude = 42.212, sunangle = 7.595, zscale = 99.99, lambert = TRUE), 0.5) |>
  add_shadow(lamb_shade(hm, sunaltitude = 42.212, sunangle = 7.595, zscale = 99.99), 0.7) |>
  add_shadow(ambient_shade(hm, sunbreaks = 24, maxsearch = 30, zscale = 99.99), 0)

plot_map(map)

map |> plot_3d(hm, zscale = 99.99, solid = TRUE, solidcolor = "#624924", solidlinecolor = "grey30",
        shadow = TRUE, shadow_darkness = 0.5,
        water = TRUE, waterdepth = 30, watercolor = "#36e5d0", wateralpha = 0.54,
        water_shader = TRUE, water_deep_color = "#080f10", water_depth_scale = 0, water_foam = 0.08, water_waves = 0.5, water_wave_size = 6, water_glint = 0.77, water_sky = 0.6,
        water_wind = 0.5, water_caustics = 0.4,
        theta = 90.133, phi = 40.8, zoom = 0.551, fov = 50, background = "#fffbee")

# render_snapshot("my_map.png")
