import { test } from 'node:test'
import assert from 'node:assert/strict'
import { readFileSync, existsSync, readdirSync } from 'node:fs'

const read = path => readFileSync('dist/' + path, 'utf8')
const home = read('index.html')

test('static navigation and all six application summaries survive without JS', () => {
  assert.match(home, /<h1[^>]*>Fathom Radio<\/h1>/)
  assert.equal(home.match(/<summary>/g)?.length, 6)
  for (const [, anchor] of home.matchAll(/href="#([^"]+)"/g)) {
    assert.ok(home.includes('id="' + anchor + '"'), anchor)
  }
})

test('the skip link targets a focusable landmark outside the normal tab order', () => {
  assert.match(home, /<a[^>]*href="#main"[^>]*>Skip to content<\/a>/)
  assert.match(home, /<main[^>]*id="main"[^>]*tabindex="-1"/i)
})

test('public assets are local and release links point to versioned GitHub pages', () => {
  for (const page of [home, read('404.html')]) {
    for (const [, url] of page.matchAll(/(?:href|src)="([^"]+)"/g)) {
      if (url.startsWith('#') || url === 'https://www.fathomradio.com/') continue
      if (url.startsWith('/') && !url.startsWith('//')) assert.ok(existsSync('dist' + url), url)
      else assert.match(url, /^https:\/\/github\.com\/fathomradio\/fathom[a-z]+\/releases\/tag\/[^/]+$/)
    }
  }
  if (!home.includes('github.com/')) assert.match(home, /no public downloads yet/)
  assert.doesNotMatch(home, /localhost|vite\.svg|react\.svg|<!--app-->/)
})

test('the licenses of the bundled code and fonts are served and linked', () => {
  assert.match(home, /href="\/licenses\.txt"/)
  const text = read('licenses.txt')
  for (const name of ['react', 'react-dom', 'scheduler', '@fontsource/ibm-plex-mono', '@fontsource/ibm-plex-sans']) {
    assert.match(text, new RegExp('^' + name + ' \\d', 'm'), name)
  }
  assert.match(text, /Copyright \(c\) Meta Platforms/)
  assert.match(text, /SIL OPEN FONT LICENSE/i)
})

test('Static security headers and static error page are included', () => {
  assert.match(read('_headers'), /Content-Security-Policy: .*script-src 'self'/)
  assert.match(read('404.html'), /noindex/)
  assert.deepEqual(readdirSync('dist', { recursive: true }).filter(name => /\.map$|\.env/.test(name)), [])
})

test('Workers targets the production build and serves the custom 404', () => {
  const config = JSON.parse(readFileSync('wrangler.json', 'utf8'))
  assert.equal(config.name, 'fathomradio-com')
  assert.match(config.compatibility_date, /^\d{4}-\d{2}-\d{2}$/)
  assert.equal(config.assets.directory, './dist')
  assert.equal(config.assets.not_found_handling, '404-page')
})
