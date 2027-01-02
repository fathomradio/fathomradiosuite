# Reference data

| File | Source |
| --- | --- |
| `sgp4-ver.tle`, `sgp4-ver.out` | The SGP4 verification cases and expected output of Vallado, Crawford, Hujsak and Kelso, "Revisiting Spacetrack Report #3" (AIAA 2006-6753), taken from version 2.27 of the Python [`sgp4`](https://pypi.org/project/sgp4/2.27/) package. Reduced to the standard TLE columns, and to minutes since epoch, TEME position (km) and velocity (km/s). |
| `sgp4-23599-afspc.out` | Satellite 23599 again, from the same package's C++ code in AFSPC mode, which is the mode FathomSatellite uses. The published output was made in the other mode, "improved". The two part only below 0.2 rad of inclination, and of these cases only 23599 shows it, by up to 1 km after 400 minutes. |
| `skyfield-passes.txt` | Pass times computed by Skyfield 1.55 over that package's reference C++ SGP4, written by `skyfield_passes.py`. |
| `skyfield-sunlight.txt` | The sun's place and the times satellites enter and leave the Earth's shadow, computed by Skyfield 1.55 with the JPL DE421 ephemeris, written by `skyfield_sunlight.py`. |

The tests read these files and need neither package. The `sgp4` package
is distributed under the following licence:

> The MIT License (MIT)
> Copyright © 2012–2016 Brandon Rhodes
>
> Permission is hereby granted, free of charge, to any person obtaining a copy of this software and associated documentation files (the "Software"), to deal in the Software without restriction, including without limitation the rights to use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies of the Software, and to permit persons to whom the Software is furnished to do so, subject to the following conditions:
>
> The above copyright notice and this permission notice shall be included in all copies or substantial portions of the Software.
>
> THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.
