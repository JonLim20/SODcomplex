# Data and file formats

## Elevation input (terrain.rs)

`terrain::load(path)` picks the reader by file extension:

| Extension | Reader | Notes |
|---|---|---|
| `.tif`, `.tiff` | `tiff_from` (the `tiff` crate) | Integer or float samples; the first band is used. GDAL_NODATA (tag 42113), or −9999 / −32768 (and 32767 in 16-bit data) when none is given, and NaN become missing. **GeoTIFF tags** are read: ModelPixelScale (33550), ModelTiepoint (33922), GeoKeyDirectory (34735) and GeoAsciiParams (geographic, UTM through EPSG 326xx/327xx, Web Mercator 3857) → a `GeoRef` |
| `.asc` | `load_asc` | ESRI ASCII grid: ncols, nrows, xll/yll corner or center, cellsize, NODATA_value |
| `.csv`, `.txt` | `load_text` | A grid of numbers separated by commas, semicolons, tabs or spaces. `NA` or `NaN` is missing. A header row of words is skipped |
| `.png`, `.jpg` | `load_picture` | Greyscale brightness as height (16-bit PNGs keep their full precision) |

A `.prj` file beside the data supplies the coordinate system when the file has none.

The cell size in metres drives true vertical proportions. Cell sizes below 0.1 are taken as
degrees and converted (× 111 320 m).

Grids above 1000 cells a side are scaled down on loading to keep everything interactive
(`MAX_WORKING`), and the metres per cell grow to match, so heights and scale bars stay true. Downloads from Get data stay within that limit or are reduced the same way.

### Map position (`vector::GeoRef`)

`{ x0, y0, dx, dy, w, h, crs }` gives the top-left corner of the top-left cell, the cell size
and the grid size in the file's coordinate system. `crs` is `Geographic`, `Utm { zone, north
}`, `WebMercator` or `Unknown`. `vector::reproject` converts between them, so vector layers, rasters and downloads line up with
the elevation data.

## Built-in samples: the SODEM1 format (`assets/*.sodem.gz`)

The samples are compiled into the executable, so they're stored compactly
(`terrain::pack` / `unpack`). Inside the gzip:

```text
"SODEM1"                              6 bytes, magic
width, height                         u32 LE each
georef kind                           u8: 0 none, 1 geographic, 2 UTM, 3 Web Mercator, 4 other
  if kind ≠ 0:  zone u8, north u8,
                x0, y0, dx, dy        f64 LE each
                georef width, height  u32 LE each
suggested zscale (cell size)          f32 LE (NaN = unknown)
description length, description       u32 LE, UTF-8
heights, row by row                   one varint per cell:
                                        0 = missing
                                        otherwise zigzag(d) + 1, where d is the height in
                                        decimetres minus the previous cell's (the first cell of a
                                        row: minus the first of the row above)
```

Heights are kept to the nearest 10 cm. Differences between neighbours are small, so they
pack into one or two bytes before gzip. The 30 m samples take about 0.1–0.5 MB each, and the
1667² GMRT sample about 3 MB.

## Rasters that colour the surface (raster.rs)

`.tif`/`.tiff` (any bands; one band gets a palette, three or four are a picture; LZW strips
the `tiff` crate refuses are decoded with `weezl`), and `.png`, `.jpg`, `.bmp`, `.gif`. A GeoTIFF is lined up with the elevation by map position
(reprojected cell by cell, then cached). A plain picture is stretched over the map. Options:

- the value range, percentage clip, standard deviations, gamma, brightness and contrast;
- a palette for single-band data;
- the W3C/`blend_modes` blending modes, applied before or after the shadows;
- a legend from the palette or from classes.

## Vector layers (vector.rs)

| Extension | Reader |
|---|---|
| `.geojson`, `.json` | GeoJSON: Point, MultiPoint, LineString, MultiLineString, Polygon, MultiPolygon, features with properties; a named `crs` is honoured, otherwise WGS84 |
| `.shp` (+ `.dbf`, `.prj`) | ESRI shapefile: points, polylines and polygons, with attributes from the `.dbf`; the `.prj` WKT gives the coordinate system |
| `.kml` | Placemarks with their geometry (WGS84) |
| `.gpx` | Waypoints, tracks and routes (WGS84) |

Features are reprojected to the elevation grid (`world_to_grid`). They're drawn on the map
(points, lines, polygons with fill, outline and soft edges; labels with halo) or raised into
3D (`markers`: spheres and floating labels). Colours can come from a single colour, the
unique values of a field, or a numeric field with classes (natural breaks).

**New point layer** (points.rs) writes clicked points to a GeoJSON file
(`write_points_geojson`) with `name` and `class` properties. It is an ordinary vector layer
afterwards.

## Projects (`.R`)

A project is a plain-text script in the code box language (SCRIPTING.md), written by
`make_code`. Painted colour-layer masks are kept as PNGs beside it (`<project>_paint_<n>.png`)
and referenced from it. Paths in a project are absolute, as on the computer that saved it.

## Downloads (fetch.rs)

### The square

A centre point and a size (1–200 km) make a square in the UTM zone of the centre. Its edges
are whole cells, and its corner is rounded to the cell size.

- **30 m source**: cells are 30 m, or `km·1000/4000` m above 120 km, so a side never exceeds
  4000 cells.
- **GMRT**: about 60 m up to 120 km, 120 m above, and at most 2500 cells a side.

Imagery uses three pixels per elevation cell (10 m at 30 m), coarser only for very large
squares.

### Sources

| Source | What | Address pattern |
|---|---|---|
| AWS Terrain Tiles | 256-px "terrarium" PNG tiles: height = R·256 + G + B/256 − 32768 m. Open data from SRTM, ASTER GDEM, ETOPO1, NED and others | `s3.amazonaws.com/elevation-tiles-prod/terrarium/{z}/{x}/{y}.png` |
| GMRT GridServer v4.5 | One GeoTIFF for a bounding box (with a 2% margin), `layer=topo`, resolution `max` (≤ 120 km) or `med` | `www.gmrt.org/services/GridServer?...&format=geotiff` |
| Sentinel-2 cloudless 2024 / 2016 (EOX) | Web Mercator JPEG tiles (2024 falls back to 2023 where missing) | `tiles.maps.eox.at/wmts/1.0.0/s2cloudless-2024_3857/default/g/{z}/{y}/{x}.jpg` |
| USGS The National Map | Orthoimagery tiles (USA) | `basemap.nationalmap.gov/arcgis/rest/services/USGSImageryOnly/MapServer/tile/{z}/{y}/{x}` |
| OpenTopoMap | The browsing map only (EOX terrain tiles as a fallback) | `{a,b,c}.tile.opentopomap.org/{z}/{x}/{y}.png` |
| Nominatim | Place search | `nominatim.openstreetmap.org/search` |

The start page's Wizard Mode picture (`assets/wizard/splash_wizard.jpg`) shows the Suungaaciq
sample, whose heights are from GMRT (Ryan et al. 2009, CC BY 4.0). Wizard Mode downloads
Sentinel-2 cloudless 2016 imagery (CC BY 4.0).

Tiles are fetched with Windows' `curl.exe`, without a window and with timeouts: 60 s per
tile, 600 s for a GMRT grid. They are cached in `%TEMP%\sodcomplex_tiles` and decoded with
the `image` crate.

**Resampling**: the square's cell centres are reprojected UTM → longitude/latitude → source
pixel through a 33 × 33 grid of exact control points, with bilinear interpolation in between
(within a small fraction of a pixel of exact, and much faster). The tiles are then sampled
bilinearly. GMRT's geographic grid is sampled at each cell centre the same way. Cells
outside the source get no-data.

### GeoTIFF output (`write_geotiff`)

Uncompressed, single strip:

- elevation as one band of 32-bit float with `GDAL_NODATA = -9999`;
- imagery as RGB 8-bit.

Georeferencing:

- ModelPixelScale (dx, dy, 0) and ModelTiepoint (0, 0, 0 → corner easting, northing);
- GeoKeys: GTModelType (1024) = projected, GTRasterType (1025) = PixelIsArea,
  ProjectedCSType (3072) = EPSG 326zz (north) or 327zz (south), ProjLinearUnits (3076) =
  metres.

QGIS, GDAL, R and the program itself read them lined up.

### Attribution files

Every download writes `<name>_attribution.txt` beside `<name>.tif`. It holds:

- what the file holds;
- the source and licence, and the download date (UTC);
- the square (size, centre, grid, UTM zone and EPSG code, top-left corner);
- the full citation its providers ask for.

## Exports

| Export | Format |
|---|---|
| Map / snapshot / render | PNG (sRGB 8-bit) with a pHYs chunk carrying the DPI |
| Turntable | GIF (≤ 800 px wide), numbered PNG frames, or MP4 (H.264, encoded in the program; no R or ffmpeg needed) |
| OBJ | `model.obj` (terrain grid, up to 1024 cells a side, with UVs), `model.mtl`, `model.png` (the map) |
| STL | Binary STL of a closed solid (surface, walls and bottom), scaled to the print width in mm |
| HTML | See below |

### The exported web page

Export as HTML writes either **one `.html` file** or a **website folder**:

```text
<scene>_3d/
  index.html               the whole scene (opens with a double-click; web hosts serve it
                           at the folder's address, so GitHub Pages gives no 404)
  .nojekyll                empty: tells GitHub Pages to serve the files as they are
  HOW_TO_PUT_ONLINE.txt    steps for GitHub Pages, Google Sites and other hosts
```

`index.html` is self-contained. It contains:

- `<script id="meta" type="application/json">`: the scene description:
  - `terrain`: the columns `xs` and rows `ys` used, the grid size, the centre offsets
    `ox`/`oy`, the height range `ylo` and `span`, and the byte offset of the heights;
  - `tex`: the pictures as data URLs, each with whether it repeats;
  - `mats`: the materials (texture index or −1, sRGB colour, opacity, lit);
  - `geom` and `groups`: the other geometry's arrays (byte offsets) and its triangle groups
    (material, see-through, first index, count, centre);
  - `planes`: terrain-shaped flat surfaces by material and height;
  - `lines`: by colour and opacity, with the offset and count of their points;
  - `fixed`: the fixed labels; `shadow`: the ground shadow's material, colour or null, and
    darkness;
  - `points`: x, y, z, radius, r, g, b, opacity; `labels`: position, line, text and style;
  - `legend`: the picture, size, position and margin;
  - `logo`: the SODcomplex logo as a 64 px PNG data URL (panel header and tab icon);
  - `cam`: theta, phi, zoom, fov and pan; `center` and `radius`; `bg`; `sun`; `auto`
    (start turning); `panel` (show the settings panel when it opens); `title`;
  - `water`: the reflection settings (water level, strength, ripples, wind, grid, whether
    clouds reflect, and the roughness picture's index in `tex`).
- `<script id="bin" type="application/octet-stream">`: base64 of a gzip stream. Unzipped, it
  is one little-endian buffer of 4-byte-aligned sections:
  - the terrain heights as `u16` (65535 = missing, otherwise `ylo + q/65534 · span` in scene
    units);
  - the vertex positions (`f32 × 3`) and uvs (`f32 × 2`);
  - the indices (`u32`);
  - the line points (`f32 × 3`).
- The viewer: CSS, HTML and JavaScript (the `viewer.html` template), with no outside files,
  fonts or CDNs.

It needs a browser with WebGL 2 and `DecompressionStream`: Chrome or Edge 80+, Firefox
113+, Safari 16.4+.
