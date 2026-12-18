// Run from a checkout with the target repositories beside fathom.
import { readFileSync, mkdirSync, writeFileSync } from 'node:fs'
import { dirname, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'

const here = dirname(fileURLToPath(import.meta.url))
const apps = ['cw', 'digital', 'logger', 'modem', 'satellite', 'sdr']
const write = process.argv.includes('--write')
const targets = process.argv.slice(2).filter(arg => arg !== '--write')
if (!targets.length) throw Error('Supply an application ID or site')

for (const id of targets) {
  const site = id === 'site'
  if (!site && !apps.includes(id)) throw Error('Unknown target ' + id)
  const repo = resolve(here, '../..', site ? 'fathomradio.com' : 'fathom' + id)
  readFileSync(resolve(repo, site ? 'package.json' : 'Cargo.toml'))
  function sync(source, destination) {
    const data = readFileSync(resolve(here, source))
    const path = resolve(repo, destination)
    if (write) {
      mkdirSync(dirname(path), { recursive: true })
      writeFileSync(path, data)
    } else if (!readFileSync(path).equals(data)) {
      throw Error('Out of date ' + path)
    }
  }
  for (const file of ['mark.svg', 'OFL.txt']) sync(file, (site ? 'public/' : '') + 'brand/' + file)
  if (site) {
    for (const file of ['radio.svg', 'favicon.svg', ...apps.map(app => 'apps/' + app + '.svg')]) {
      sync(file, 'public/brand/' + file)
    }
  } else {
    sync(id + '.svg', 'brand/wordmark.svg')
    sync('apps/' + id + '.svg', 'brand/app.svg')
    if (id === 'cw') sync('favicon.svg', 'web/public/favicon.svg')
  }
}
