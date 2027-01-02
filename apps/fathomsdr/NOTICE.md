# Notice

FathomSDR. Copyright (C) 2026 FathomRadio contributors

This program is free software; you can redistribute it and/or modify it under the terms of the GNU General Public License as published by the Free Software Foundation; either version 2 of the License, or (at your option) any later version.

This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License for more details.

Version 2 is in [LICENSE](LICENSE). SPDX identifier: `GPL-2.0-or-later`.

## Built programs

A built program also contains libraries under the Apache License 2.0. That license fits version 3 of the GNU General Public License and not version 2. A build that contains such a library is therefore distributed under version 3 or later, which is in [licenses/GPL-3.0.txt](licenses/GPL-3.0.txt). The source here stays under version 2 or later.

## Parts under other licenses

Third-party libraries, data and fonts keep their own licenses and notices.

- The commands of `rtl_tcp` and the gain steps of its tuners, in `crates/fathomsdr-cli/src/rtl.rs`, follow [rtl-sdr](https://github.com/rtlsdrblog/rtl-sdr-blog) at commit 81c394d. Copyright (C) 2012-2014 Steve Markgraf, 2012-2013 Hoernchen and 2012 Dimitri Stolnikov, GPL-2.0-or-later.
- The protocol of the KiwiSDR, in the foundation crate `fathom-receivers`, follows [kiwiclient](https://github.com/jks-prv/kiwiclient) 1.12 at commit 0ceb35e. Copyright (C) 2017 Dmitry Janushkevich, 2017-2026 John Seamons, ZL4VO/KF6VO, 2017-2026 Christoph Mayer, DL1CH, 2020-2026 Rik van Riel and 2021-2026 additional contributors, GPL-2.0-or-later.
- The IBM Plex letter shapes: [brand/OFL.txt](brand/OFL.txt).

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
