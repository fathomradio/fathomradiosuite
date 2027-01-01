// SPDX-License-Identifier: GPL-2.0-or-later

/** Wording that the interface guide rules out, and what to write in its place. No DOM here. */
const RULES: readonly (readonly [RegExp, string])[] = [
  [/\b(colour|centre|centring|favourite|metre|kilometre|millimetre|licence|harbour|grey|catalogue|behaviour|neighbour|cancelled|programme)(s|d|ed|ing)?\b/i, "American spelling, as in color, center, favorite, meter, license, gray"],
  [/\bthe usual (one|sound|input|output|device|station|radio)\b/i, '"Default"'],
  [/\bwhom\b/i, 'plain wording without "whom"'],
  [/\bcoloumn|recieve|seperat|occured\b/i, "the right spelling"],
  [/\b(click|press) here\b/i, "the name of what is pressed"],
  [/\bplease\b/i, 'the instruction alone, without "please"'],
]

/** Text in quotes and between tags. Comments, names and imports are left out. */
export function visibleText(source: string): string[] {
  const code = source.replace(/\/\*[\s\S]*?\*\//g, " ").replace(/(^|[^:"'`])\/\/.*$/gm, "$1").replace(/^import .*$/gm, "")
  const quoted = [...code.matchAll(/"((?:[^"\\\n]|\\.)*)"|`((?:[^`\\\n]|\\.)*)`/g)].map((m) => (m[1] ?? m[2] ?? "").replace(/\$\{[^}]*\}/g, "…"))
  const between = [...code.matchAll(/>([^<>{}=;()]*[A-Za-z][^<>{}=;()]*)(?=[<{])/g)].map((m) => m[1]!.trim())
  // A single lower-case word in quotes is a name in the code, not something to read.
  return [...quoted, ...between].filter((t) => /[A-Za-z]/.test(t) && !/^[a-z][\w.:/#-]*$/.test(t))
}

/** Every use of ruled-out wording in one file, with what to write. */
export function wordingProblems(source: string): string[] {
  return visibleText(source).flatMap((text) => RULES.filter(([bad]) => bad.test(text)).map(([, say]) => `"${text.slice(0, 80)}": use ${say}`))
}
