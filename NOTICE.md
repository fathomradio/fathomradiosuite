# Notice

Fathom. Copyright (C) 2026 FathomRadio contributors

This program is free software; you can redistribute it and/or modify it under the terms of the GNU General Public License as published by the Free Software Foundation; either version 2 of the License, or (at your option) any later version.

This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License for more details.

Version 2 is in [LICENSE](LICENSE). SPDX identifier: `GPL-2.0-or-later`.

## Built programs

A built program also contains libraries under the Apache License 2.0. That license fits version 3 of the GNU General Public License and not version 2. A build that contains such a library is therefore distributed under version 3 or later, which is in [licenses/GPL-3.0.txt](licenses/GPL-3.0.txt). The source here stays under version 2 or later.

## Parts under other licenses

Third-party libraries, data and fonts keep their own licenses and notices.

- The IBM Plex letter shapes: [brand/OFL.txt](brand/OFL.txt).
- The [outlines of time zones](packages/map/src/timezones-data.ts) in the map package: © OpenStreetMap contributors, under the Open Database License 1.0, [licenses/ODbL-1.0.txt](licenses/ODbL-1.0.txt). See [their notice](packages/map/data/timezones-NOTICE.md).
- The [table of radios](crates/fathom-rig/src/native/profiles.rs), the [band scope](crates/fathom-rig/src/native/scope.rs) and the [rotator protocols](crates/fathom-rig/src/rotator.rs) in fathom-rig: partly from [Hamlib](https://github.com/Hamlib/Hamlib) 5.0.0~git (2d459f237fd7), under LGPL-2.1-or-later, [licenses/LGPL-2.1.txt](licenses/LGPL-2.1.txt). Its copyright lines are in those files.
- The [KiwiSDR protocol](crates/fathom-receivers/src/kiwi.rs) in fathom-receivers: follows [kiwiclient](https://github.com/jks-prv/kiwiclient) 1.12 (0ceb35e), under GPL-2.0-or-later. Its copyright lines are in that file.
- The [network connection to Icom radios](crates/fathom-rig/src/icomnet.rs) in fathom-rig: from [kappanhang](https://github.com/nonoo/kappanhang) (66f2369), under the MIT License. Its notice is in that file.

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
