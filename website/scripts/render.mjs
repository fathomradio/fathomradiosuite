import { build } from 'vite'
import { readFile, writeFile, mkdtemp, rm } from 'node:fs/promises'
import { pathToFileURL } from 'node:url'
import { createElement } from 'react'
import { renderToString } from 'react-dom/server'

// Pre-render the same component used by the client. No Pages Function is required.
const temp = await mkdtemp('node_modules/.fathom-render-')
try {
  await build({ publicDir: false, build: { ssr: 'src/App.tsx', outDir: temp, rollupOptions: { output: { entryFileNames: 'app.mjs' } } } })
  const { App } = await import(pathToFileURL(temp + '/app.mjs'))
  const shell = await readFile('dist/index.html','utf8')
  if (!shell.includes('<!--app-->')) throw Error('Missing root marker')
  await writeFile('dist/index.html', shell.replace('<!--app-->', () => renderToString(createElement(App))))
} finally {
  await rm(temp, { recursive: true })
}
