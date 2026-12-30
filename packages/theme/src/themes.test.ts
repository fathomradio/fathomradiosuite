// SPDX-License-Identifier: GPL-2.0-or-later
import assert from "node:assert/strict"
import { readFileSync } from "node:fs"
import { test } from "node:test"
import { THEME_GROUPS, THEMES, themeLabel } from "./names.ts"

const css = ["theme.css", "themes.css"].map((file) => readFileSync(new URL(file, import.meta.url), "utf8")).join("\n")

/** The colours of a theme, on top of those of Deep. */
function colours(theme: string): Record<string, string> {
  const block = (start: string) => css.split(start)[1]?.split("}")[0] ?? ""
  const read = (text: string) => Object.fromEntries([...text.matchAll(/--color-(\w+): (#[0-9a-f]{6});/g)].map((m) => [m[1]!, m[2]!]))
  const own = read(block(`:root[data-theme="${theme}"] {`))
  assert.ok(theme === "deep" || Object.keys(own).length === 7, `${theme} has all its colours`)
  return { ...read(block("@theme {")), ...own }
}

function light(hex: string): number {
  const [r, g, b] = [1, 3, 5].map((i) => {
    const c = parseInt(hex.slice(i, i + 2), 16) / 255
    return c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4
  }) as [number, number, number]
  return 0.2126 * r + 0.7152 * g + 0.0722 * b
}

/** WCAG 2.2 contrast. */
function contrast(a: string, b: string): number {
  const [hi, lo] = [light(a), light(b)].sort((x, y) => y - x) as [number, number]
  return (hi + 0.05) / (lo + 0.05)
}

const DRAWN = THEMES.filter((t) => t !== "system")

test("there are at least 29 themes, each once, each with a name", () => {
  assert.ok(DRAWN.length >= 29, String(DRAWN.length))
  assert.equal(new Set(THEMES).size, THEMES.length)
  assert.equal(new Set(THEMES.map(themeLabel)).size, THEMES.length)
  assert.deepEqual(THEME_GROUPS.flatMap((g) => g.themes), [...THEMES])
})

test("every text can be read on every ground", () => {
  for (const theme of DRAWN) {
    const c = colours(theme)
    const high = theme.startsWith("contrast")
    for (const [text, least] of [["ink", high ? 15 : 6], ["muted", high ? 7 : 3.6], ["amber", high ? 7 : 4.5], ["foam", high ? 7 : 4.5]] as const) {
      for (const ground of ["abyss", "panel"]) {
        const is = contrast(c[text]!, c[ground]!)
        assert.ok(is >= least, `${theme}: ${text} on ${ground} is ${is.toFixed(2)}`)
      }
    }
  }
})

test("no two themes look the same", () => {
  const all = DRAWN.map((theme) => Object.values(colours(theme)).join())
  assert.equal(new Set(all).size, all.length)
})

test("a theme without colour has none, and black is black", () => {
  for (const theme of ["mono", "mono-light"]) {
    for (const hex of Object.values(colours(theme))) assert.ok(hex.slice(1, 3) === hex.slice(3, 5) && hex.slice(3, 5) === hex.slice(5), `${theme} ${hex}`)
  }
  assert.equal(colours("oled").abyss, "#000000")
})
