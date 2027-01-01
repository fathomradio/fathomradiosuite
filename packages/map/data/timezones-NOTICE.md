# Time zone outlines

[`src/timezones-data.ts`](../src/timezones-data.ts) contains information from [OpenStreetMap](https://www.openstreetmap.org/copyright), © OpenStreetMap contributors, which is made available under the [Open Database License (ODbL) 1.0](https://opendatacommons.org/licenses/odbl/1-0/). The full text is in [licenses/ODbL-1.0.txt](../../../licenses/ODbL-1.0.txt).

The file is a derivative database, and it is available under the same license. It is not under the GPL.

- **Source:** the zones that keep the same time from now on, by [timezone-boundary-builder](https://github.com/evansiroky/timezone-boundary-builder), as packaged in geo-tz 8.1.11 of 2 November 2026.
- **Changes:** the pieces of each zone were joined, the borders simplified to a few kilometres, and the coordinates rounded to hundredths of a degree. [`unpack-geo-tz.mjs`](unpack-geo-tz.mjs) and [`build-timezones.py`](build-timezones.py) hold every step.
- **Anyone who shows them** must credit OpenStreetMap and name the license where the map or the time is seen. `TIMEZONES_ATTRIBUTION` has the words.
- **Anyone who passes on a changed version** must offer it under the same license.
