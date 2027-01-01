// Write the time zone outlines in the npm package geo-tz as GeoJSON, one
// feature for each piece that the package cut them into. Usage, in a scratch
// folder with `npm install --ignore-scripts geo-tz@8.1.11`:
//   node unpack-geo-tz.mjs node_modules/geo-tz/data > pieces.geojson
// The data is that of timezone-boundary-builder, made from OpenStreetMap, under
// the Open Database License. It keeps that license.
import { readFileSync } from "node:fs"
import { createRequire } from "node:module"
import { resolve } from "node:path"

const folder = resolve(process.argv[2])
const need = createRequire(`${folder}/`)
const geobuf = need("geobuf")
const Pbf = need("pbf")
const name = `${folder}/timezones-now.geojson`
const { timezones, lookup } = JSON.parse(readFileSync(`${name}.index.json`, "utf8"))
const all = readFileSync(`${name}.geo.dat`)
const EDGE = 179.9999

const features = []
function piece(node, west, south, east, north) {
  if (Array.isArray(node)) {
    const ring = [[west, south], [east, south], [east, north], [west, north], [west, south]]
    for (const n of node.slice(0, 1)) features.push({ type: "Feature", properties: { tzid: timezones[n] }, geometry: { type: "Polygon", coordinates: [ring] } })
  } else if (node.pos >= 0 && node.len) {
    features.push(...geobuf.decode(new (Pbf.default ?? Pbf)(all.subarray(node.pos, node.pos + node.len))).features)
  } else {
    const [lon, lat] = [(west + east) / 2, (south + north) / 2]
    if (node.a) piece(node.a, lon, lat, east, north)
    if (node.b) piece(node.b, west, lat, lon, north)
    if (node.c) piece(node.c, west, south, lon, lat)
    if (node.d) piece(node.d, lon, south, east, lat)
  }
}
piece(lookup, -EDGE, -89.9999, EDGE, 89.9999)
process.stdout.write(JSON.stringify({ type: "FeatureCollection", features }))
