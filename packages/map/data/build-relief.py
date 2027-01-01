#!/usr/bin/env python3
"""Make the pictures behind the map in src/relief-data/.

Run as `python3 data/build-relief.py ETOPO.nc BLUEMARBLE.jpg` with numpy, h5py
and Pillow:

- ETOPO 2022, 60 arc-second surface elevation, netCDF, from NOAA:
  https://www.ncei.noaa.gov/products/etopo-global-relief-model
- Blue Marble: Next Generation, August, with topography and bathymetry,
  21600 by 10800, from NASA's Earth Observatory:
  https://science.nasa.gov/earth/earth-observatory/blue-marble-next-generation/

Both are works of the US government in the public domain. All three pictures
run from 180 W to 180 E and from the north pole to the south pole.
"""

import pathlib
import sys

import h5py
import numpy as np
from PIL import Image

Image.MAX_IMAGE_PIXELS = None
N = 5  # minutes of arc to a point of the heights and the light
OUT = pathlib.Path(__file__).parent.parent / "src" / "relief-data"


def level(v, top):
    return np.round(np.sqrt(np.clip(v, 0, top) / top) * 127)


with h5py.File(sys.argv[1]) as f:
    z = f["z"][:].astype("f4")
    if f["lat"][0] < 0:
        z = z[::-1]
h = z.reshape(10800 // N, N, 21600 // N, N).mean((1, 3))

# 128 to 255 is land up to 8000 m, 127 to 0 sea down to 10,000 m, finer near
# the coast. `metersOf` in src/relief.ts reads it back.
heights = np.where(h >= 0, 128 + level(h, 8000), 127 - level(-h, 10000))

# Light from the north-west, 128 where it is flat.
lat = np.deg2rad(90 - (np.arange(h.shape[0]) + 0.5) * N / 60)
across = 111320 * N / 60 * np.maximum(np.cos(lat), 0.1)[:, None]
down = 111320 * N / 60
east = (np.roll(h, -1, 1) - np.roll(h, 1, 1)) / (2 * across)
south = np.gradient(h, axis=0) / down
light = np.clip(128 + np.tanh((east + south) * 12) * 110, 0, 255)

OUT.mkdir(exist_ok=True)
Image.fromarray(heights.astype("u1")).save(OUT / "heights.webp", lossless=True, quality=100, method=6)
Image.fromarray(light.astype("u1")).save(OUT / "light.webp", quality=70, method=6)
earth = Image.open(sys.argv[2]).convert("RGB").resize((5400, 2700), Image.LANCZOS)
earth.save(OUT / "earth.webp", quality=78, method=6)
