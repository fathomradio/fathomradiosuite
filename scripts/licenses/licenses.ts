import { execFileSync } from "node:child_process"
import { existsSync, readdirSync, readFileSync } from "node:fs"
import { dirname, join, resolve } from "node:path"

/** A crate whose libraries are in the app, in the workspace of `manifest`. The target is that of the app if none is named. */
export type Program = { manifest: string; crate: string; target?: string }
type Crate = { id: string; name: string; version: string; license: string | null; source: string | null; authors: string[]; manifest_path: string }
type Metadata = { packages: Crate[]; resolve: { nodes: { id: string; deps: { pkg: string; dep_kinds: { kind: string | null }[] }[] }[] } }

/** Packages that the page contains as style sheets or fonts, which the bundle does not name. */
const STYLES = ["@fontsource/ibm-plex-mono", "@fontsource/ibm-plex-sans", "tailwindcss"]
const NOTICE = /^(licen[cs]e|copying|copyright|notice|unlicense)/i
/** Licenses whose text is in standard-licenses, for packages that only name theirs. */
const STANDARD = ["MIT", "Apache-2.0", "BSD-3-Clause", "ISC", "Zlib", "MPL-2.0"]
/** Folders that are not part of what is built. */
const ASIDE = new Set(["node_modules", "target", "tests", "test", "examples", "benches", "docs", "doc", "fuzz"])

/** The license files of a package, and of what it holds from others in folders inside. */
function texts(folder: string, depth = 3): { name: string; text: string }[] {
  return readdirSync(folder, { withFileTypes: true }).sort((a, b) => a.name.localeCompare(b.name)).flatMap((entry) => {
    const path = join(folder, entry.name)
    if (entry.isFile()) return NOTICE.test(entry.name) && !/\.(rs|c|h|py|js|ts|json)$/i.test(entry.name) ? [{ name: entry.name, text: readFileSync(path, "utf8").trim() }] : []
    if (!entry.isDirectory() || !depth || ASIDE.has(entry.name) || entry.name.startsWith(".")) return []
    return texts(path, depth - 1).map((t) => ({ name: `${entry.name}/${t.name}`, text: t.text }))
  })
}

/** The libraries of a program, without ours. */
function cratesOf({ manifest, crate, target }: Program): Crate[] {
  const args = ["metadata", "--format-version", "1", "--locked", "--manifest-path", manifest, "--filter-platform", target ?? process.env.TAURI_ENV_TARGET_TRIPLE!]
  const meta = JSON.parse(execFileSync("cargo", args, { encoding: "utf8", maxBuffer: 1 << 28 })) as Metadata
  const packages = new Map(meta.packages.map((p) => [p.id, p]))
  const nodes = new Map(meta.resolve.nodes.map((n) => [n.id, n]))
  const first = meta.packages.find((p) => p.name === crate && !p.source)
  if (!first) throw Error(`${crate} is not in ${manifest}`)
  const seen = new Set([first.id])
  for (const id of seen) {
    for (const dep of nodes.get(id)!.deps) if (dep.dep_kinds.some((d) => d.kind === null)) seen.add(dep.pkg)
  }
  const tree = execFileSync("cargo", ["tree", "--locked", "--manifest-path", manifest, "-p", crate, "-e", "normal", "--target", args[args.length - 1]!, "--prefix", "none", "--format", "{p}"], { encoding: "utf8", maxBuffer: 1 << 28 })
  const inside = new Set(tree.split("\n").map((line) => line.split(" ").slice(0, 2).join(" ")))
  return [...seen].map((id) => packages.get(id)!).filter((p) => p.source && inside.has(`${p.name} v${p.version}`))
}

/**
 * Writes `third-party-licenses.txt` beside the page: the license of every
 * library, style sheet and font in the page, and of every library in the app
 * when Tauri builds it. The packages ship that file.
 */
export function licenses(programs: Program[]) {
  let root = ""
  return {
    name: "licenses",
    apply: "build" as const,
    configResolved(config: { root: string }) {
      root = config.root
    },
    generateBundle(this: { emitFile(file: { type: "asset"; fileName: string; source: string }): void }, _: unknown, bundle: Record<string, { type: string; moduleIds?: string[] }>) {
      const folders = new Set(STYLES.map((name) => {
        for (let at = root; ; at = dirname(at)) {
          const folder = join(at, "node_modules", name)
          if (existsSync(join(folder, "package.json"))) return folder
          if (at === dirname(at)) throw Error(`${name} is not installed`)
        }
      }))
      for (const id of Object.values(bundle).flatMap((chunk) => chunk.moduleIds ?? [])) {
        const found = id.match(/^(?:\0)?(.*node_modules[\\/](?:@[^\\/]+[\\/])?[^\\/]+)[\\/]/)?.[1]
        if (found && !/[\\/]@fathom[\\/][^\\/]+$/.test(found) && existsSync(join(found, "package.json"))) folders.add(resolve(found))
      }
      const parts = [...folders].map((folder) => {
        const { name, version, license } = JSON.parse(readFileSync(join(folder, "package.json"), "utf8")) as { name: string; version: string; license: string }
        return { title: `${name} ${version}: ${license}`, more: [] as string[], folder }
      })
      if (process.env.TAURI_ENV_TARGET_TRIPLE) {
        const crates = new Map(programs.flatMap(cratesOf).map((c) => [`${c.name} ${c.version}`, c]))
        for (const [title, c] of crates) {
          const authors = c.authors.map((a) => a.split(" <")[0]).join(", ")
          parts.push({ title: `${title}: ${c.license ?? "see below"}`, more: [authors && `Authors: ${authors}`, `Source: https://crates.io/crates/${c.name}/${c.version}`].filter(Boolean), folder: dirname(c.manifest_path) })
        }
      }
      parts.sort((a, b) => a.title.localeCompare(b.title))
      const shown = new Map<string, string>()
      const sections = parts.map(({ title, more, folder }) => {
        const own = texts(folder).map(({ name, text }) => {
          const words = text.replace(/\s+/g, " ")
          const first = shown.get(words)
          if (first) return `--- ${name}: the same text as ${first}`
          shown.set(words, `${name} of ${title.split(":")[0]}`)
          return `--- ${name}\n${text}`
        })
        if (!own.length) {
          // Some packages only name their license.
          if (!new RegExp(`\\b(${STANDARD.join("|").replaceAll(".", "\\.")})\\b`).test(title)) throw Error(`No license text for ${title}`)
          own.push("It has no license file of its own. The standard texts are at the end.")
        }
        return [title, ...more, ...own].join("\n")
      })
      const standard = STANDARD.map((name) => `Standard text of ${name}\n${readFileSync(join(import.meta.dirname, "standard-licenses", `${name}.txt`), "utf8").trim()}`)
      const head = "This program contains the following software and fonts of others, each under its own license.\nThe standard library of Rust, by the Rust Project Developers, is in it too, under MIT or Apache-2.0."
      this.emitFile({ type: "asset", fileName: "third-party-licenses.txt", source: [head, ...sections, ...standard].join(`\n\n${"=".repeat(72)}\n`) + "\n" })
    },
  }
}
