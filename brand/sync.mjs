// Compare the website's copies of the artwork with the files here, or write
// them with --write.
import { readFileSync, mkdirSync, writeFileSync } from 'node:fs'
import { dirname, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'

const here = dirname(fileURLToPath(import.meta.url))
const write = process.argv.includes('--write')
const copies = ['mark.svg', 'OFL.txt', 'radio.svg', 'favicon.svg', ...['cw', 'digital', 'logger', 'modem', 'satellite', 'sdr'].map(app => 'apps/' + app + '.svg')]
  .map(file => [file, 'website/public/brand/' + file])
copies.push(['favicon.svg', 'apps/fathomcw/web/public/favicon.svg'])

for (const [source, copy] of copies) {
  const data = readFileSync(resolve(here, source))
  const path = resolve(here, '..', copy)
  if (write) {
    mkdirSync(dirname(path), { recursive: true })
    writeFileSync(path, data)
  } else if (!readFileSync(path).equals(data)) {
    throw Error('Out of date ' + path)
  }
}
