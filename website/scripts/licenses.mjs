import { existsSync, readFileSync, readdirSync } from 'node:fs'
import { join, resolve } from 'node:path'

// Writes licenses.txt: the license of every package whose code is in the bundle,
// and of the fonts. The build removes the comments that hold them otherwise.
const FONTS = ['@fontsource/ibm-plex-mono', '@fontsource/ibm-plex-sans']

function notice(dir) {
  const { name, version, license } = JSON.parse(readFileSync(join(dir, 'package.json'), 'utf8'))
  const file = readdirSync(dir).find(f => /^licen[cs]e/i.test(f))
  if (!file) throw Error('No license file in ' + name)
  return `${name} ${version} (${license})\n\n${readFileSync(join(dir, file), 'utf8').trim()}\n`
}

export function licenses() {
  return {
    name: 'licenses',
    apply: (_, { isSsrBuild }) => !isSsrBuild,
    generateBundle(_, bundle) {
      const dirs = new Set(FONTS.map(name => resolve('node_modules', name)))
      for (const chunk of Object.values(bundle)) {
        for (const id of chunk.type === 'chunk' ? chunk.moduleIds : []) {
          const found = id.match(/^(?:\0)?(.*node_modules[\\/](?:@[^\\/]+[\\/])?[^\\/]+)[\\/]/)
          if (found && existsSync(join(found[1], 'package.json'))) dirs.add(resolve(found[1]))
        }
      }
      const head = 'Licenses of the software and fonts that this website contains\n'
      const source = [head, ...[...dirs].map(notice).sort()].join('\n' + '-'.repeat(72) + '\n\n')
      this.emitFile({ type: 'asset', fileName: 'licenses.txt', source })
    },
  }
}
