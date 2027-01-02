# Notice

The Fathom Radio suite. Copyright (C) 2026 FathomRadio contributors

This program is free software; you can redistribute it and/or modify it under the terms of the GNU General Public License as published by the Free Software Foundation; either version 2 of the License, or (at your option) any later version.

This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License for more details.

Version 2 is in [LICENSE](LICENSE). SPDX identifier: `GPL-2.0-or-later`.

## Built programs

A built program also contains libraries under the Apache License 2.0. That license fits version 3 of the GNU General Public License and not version 2. A build that contains such a library is therefore distributed under version 3 or later, which is in [licenses/GPL-3.0.txt](licenses/GPL-3.0.txt). The source here stays under version 2 or later.

## Parts under other licenses

Third-party libraries, data and fonts keep their own licenses and notices. Each package has the texts that its program needs. The desktop apps come with `third-party-licenses.txt`, written by [scripts/licenses/licenses.ts](scripts/licenses/licenses.ts) for each build, with the license of every library in the program and its page.

### In several programs

- The IBM Plex letter shapes: [brand/OFL.txt](brand/OFL.txt).
- The outlines of time zones in the map: © OpenStreetMap contributors, under the Open Database License 1.0, [licenses/ODbL-1.0.txt](licenses/ODbL-1.0.txt). They come from [timezone-boundary-builder](https://github.com/evansiroky/timezone-boundary-builder) by way of the npm package geo-tz, and are simplified. The data and how it was made are in [packages/map/data](packages/map/data).
- The relief in the map: NOAA ETOPO 2022, under CC0 1.0. The picture from space: NASA Earth Observatory, Blue Marble: Next Generation, in the public domain in the United States.

### Shared code

- The [outlines of time zones](packages/map/src/timezones-data.ts) in the map package: © OpenStreetMap contributors, under the Open Database License 1.0, [licenses/ODbL-1.0.txt](licenses/ODbL-1.0.txt). See [their notice](packages/map/data/timezones-NOTICE.md).
- The [table of radios](crates/fathom-rig/src/native/profiles.rs), the [band scope](crates/fathom-rig/src/native/scope.rs) and the [rotator protocols](crates/fathom-rig/src/rotator.rs) in fathom-rig: partly from [Hamlib](https://github.com/Hamlib/Hamlib) 5.0.0~git (2d459f237fd7), under LGPL-2.1-or-later, [licenses/LGPL-2.1.txt](licenses/LGPL-2.1.txt). Its copyright lines are in those files.
- The [KiwiSDR protocol](crates/fathom-receivers/src/kiwi.rs) in fathom-receivers: follows [kiwiclient](https://github.com/jks-prv/kiwiclient) 1.12 (0ceb35e), under GPL-2.0-or-later. Its copyright lines are in that file.
- The [network connection to Icom radios](crates/fathom-rig/src/icomnet.rs) in fathom-rig: from [kappanhang](https://github.com/nonoo/kappanhang) (66f2369), under the MIT License. Its notice is in that file.

### FathomLogger

- The street map is not part of the program. An operator who turns it on gets it from OpenFreeMap: © OpenMapTiles, data © OpenStreetMap contributors, under the Open Database License 1.0.

### FathomCW

- The Hamlib files in the Windows installer: [apps/fathomcw/packaging/hamlib/SOURCE.txt](apps/fathomcw/packaging/hamlib/SOURCE.txt).

### FathomDigital

- The waveform, transmitter and tables of MT63, in `apps/fathomdigital/crates/fathomdigital-modes/src/tones/mt63.rs`: from the program MT63, Copyright (C) 1999-2004 Pawel Jalocha, SP9VRC, under the GNU General Public License, version 2 or later. The copy used is the one in gMFSK.
- How additions to a call are numbered in WSPR, in `apps/fathomdigital/crates/fathomdigital-modes/src/wspr/message.rs`: from the program WSJT 9.7, Copyright (C) 2001-2014 Joseph H. Taylor, Jr., K1JT, under the GNU General Public License, version 2 or later.
- The tree of codes in `apps/fathomdigital/crates/fathomdigital-winlink/src/lzhuf.rs`: from Winlink-Compression, Copyright (c) Amateur Radio Safety Foundation, Inc., under the BSD 3-Clause License. Its text is in [licenses/Winlink-Compression.txt](licenses/Winlink-Compression.txt).
- The answer to a gateway's challenge, in `apps/fathomdigital/crates/fathomdigital-winlink/src/login.rs`: from the program paclink-unix, Copyright 2006 Nicholas S. Castellano and others, under the GNU General Public License, version 2 or later.
- The order of a Winlink session, the form of addresses, message IDs and position reports, in `apps/fathomdigital/crates/fathomdigital-winlink`: after wl2k-go, the library of the program Pat, Copyright (c) 2014-2017 Martin Hebnes Pedersen, LA5NTA, under the MIT License. Its terms are those of the MIT License below.
- What the packets of the HADES satellites hold, in `apps/fathomdigital/crates/fathomdigital-modes/src/hades.rs`: after the descriptions of transmissions by AMSAT-EA, under the Creative Commons Attribution 4.0 International License (<https://creativecommons.org/licenses/by/4.0/>), reworded and shortened. Scales and the order of bytes: facts from HADESx Decoder by N6RFM, under the MIT License. No code of either was copied. Three packets from the air in its tests are from there too.
- What the frames of JS8 say, in `apps/fathomdigital/crates/fathomdigital-js8`, and its tables in `apps/fathomdigital/crates/fathomdigital-modes/src/ft/tables87.rs`: from the js8 project, Copyright (c) 2026 Pieter Ibelings, under the MIT License. Its text is in [LICENSE-js8](apps/fathomdigital/crates/fathomdigital-js8/LICENSE-js8).
- The word list of JS8 in the same crate: from JSC, Copyright (c) 2018 Jordan Sherer, Copyright (c) 2026 JS8Call (Official), under the MIT License. Its text is in [LICENSE-jsc](apps/fathomdigital/crates/fathomdigital-js8/LICENSE-jsc).
- The carriers, pilots, description of a frame, code rates and packets of HamDRM, in `apps/fathomdigital/crates/fathomdigital-modes/src/drm`: from the transmitter of the program Dream, Copyright (c) 2001-2007 Volker Fischer and others, Technische Universitaet Darmstadt, as Ties Bos, PA0MBO, and Johan Maes, ON4QZ, changed it for QSSTV, under the GNU General Public License, version 2 or later.
- The FreeDV waveform and networks: [their notice](apps/fathomdigital/crates/fathomdigital-modes/assets/freedv/NOTICE.txt).

### FathomSatellite

- The reference passes in the tests: [their notice](apps/fathomsatellite/crates/fathomsatellite-core/tests/data/README.md).

### FathomSDR

- The commands of `rtl_tcp` and the gain steps of its tuners, in `apps/fathomsdr/crates/fathomsdr-cli/src/rtl.rs`, follow [rtl-sdr](https://github.com/rtlsdrblog/rtl-sdr-blog) at commit 81c394d. Copyright (C) 2012-2014 Steve Markgraf, 2012-2013 Hoernchen and 2012 Dimitri Stolnikov, GPL-2.0-or-later.
- The protocol of the KiwiSDR, in the shared crate `fathom-receivers`, follows [kiwiclient](https://github.com/jks-prv/kiwiclient) 1.12 at commit 0ceb35e. Copyright (C) 2017 Dmitry Janushkevich, 2017-2026 John Seamons, ZL4VO/KF6VO, 2017-2026 Christoph Mayer, DL1CH, 2020-2026 Rik van Riel and 2021-2026 additional contributors, GPL-2.0-or-later.

### Website

- React, React DOM and Scheduler: under the MIT License. The build writes their texts and those of the fonts to `licenses.txt`, which the footer links.
- The dusk picture, `website/public/dusk.webp`: made for this site with ChatGPT, an image generator, and not drawn or photographed by a person. OpenAI's terms of January 1, 2026 give the output to the person who made it.
- The IBM Plex letter shapes: [website/public/OFL-mono.txt](website/public/OFL-mono.txt) and [website/public/brand/OFL.txt](website/public/brand/OFL.txt).

## Contributions under the MIT License

Parts of this repository were contributed under the MIT License. Its notice stays with them:

```text
MIT License

Copyright (c) 2026 FathomRadio contributors

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```
