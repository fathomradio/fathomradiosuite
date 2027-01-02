// Names the parts of the suite that a change affects, for scripts/check.sh.
//
// usage: affected.mjs [BASE] [--json]
//
// Compares the checkout with BASE, which is origin/main if it is left out. A
// part is affected when its own files changed, or those of shared code that it
// uses. When in doubt, such as without the history of BASE, everything is.
import { execFileSync } from "node:child_process"
import { existsSync, readFileSync, readdirSync } from "node:fs"
import { fileURLToPath } from "node:url"

/** Files that every build reads. */
const EVERYTHING = /^(Cargo\.(toml|lock)|package(-lock)?\.json|rust-toolchain\.toml|rustfmt\.toml|scripts\/(check\.sh|affected\.mjs)|\.github\/workflows\/ci\.yml)$/

/**
 * `crates` has the folder and the local crates that each crate uses, by name.
 * `pages` has the shared packages that each page uses, by the name of its app
 * or package.
 */
export function affected(files, { apps, shells, crates, pages }) {
  const all = files === null || files.some((f) => EVERYTHING.test(f))
  const rust = new Set()
  const web = new Set()
  const shell = new Set()
  /** Everything that uses `start`, over any number of steps. */
  const users = (graph, start) => {
    const found = new Set([start])
    for (const one of found) for (const [name, uses] of graph) if (uses.includes(one)) found.add(name)
    return found
  }
  const crateUses = new Map(Object.entries(crates).map(([name, c]) => [name, c.uses]))
  const pageUses = new Map(Object.entries(pages))
  const partOf = (folder) => (folder.startsWith("apps/") ? folder.split("/")[1] : "shared")
  for (const file of files ?? []) {
    const own = Object.entries(crates).find(([, c]) => file.startsWith(c.folder + "/"))
    if (own) {
      for (const name of users(crateUses, own[0])) {
        const { folder } = crates[name]
        if (folder.endsWith("/src-tauri")) shell.add(partOf(folder))
        else rust.add(partOf(folder))
      }
    }
    const page = file.match(/^packages\/([^/]+)\//)?.[1]
    if (page) {
      // The station's panel and its tests read names from the theme.
      for (const part of ["shared"]) rust.add(part), web.add(part)
      for (const name of users(pageUses, `@fathom/${page}`)) if (apps.includes(name)) web.add(name), shells.includes(name) && shell.add(name)
    }
    if (/^examples\//.test(file)) rust.add("shared")
    if (/^(scripts\/licenses\/|licenses\/|LICENSE|NOTICE\.md)/.test(file)) for (const name of shells) shell.add(name), web.add(name)
    // A page shows its README as the manual, and modem code reads its texts.
    const app = file.match(/^apps\/([^/]+)\//)?.[1]
    if (app && apps.includes(app)) {
      if (!own || !file.includes("/src-tauri/")) rust.add(app), web.add(app)
      if (shells.includes(app)) shell.add(app)
    }
  }
  // The decoders of these pages are built from crates.
  for (const name of rust) if (pageUses.has(name)) web.add(name)
  const list = (some, every) => (all ? every : every.filter((p) => some.has(p)))
  const pagesOf = apps.filter((a) => pageUses.has(a))
  return {
    rust: list(rust, ["shared", ...apps]),
    web: list(web, ["shared", ...pagesOf]),
    shell: list(shell, shells),
    website: all || files.some((f) => f.startsWith("website/")),
    deny: all || files.some((f) => /^deny\.toml$|Cargo\.toml$/.test(f)),
  }
}

/** What the checkout holds. */
function suite() {
  const json = (file) => JSON.parse(readFileSync(file, "utf8"))
  const meta = JSON.parse(execFileSync("cargo", ["metadata", "--no-deps", "--format-version", "1"], { encoding: "utf8", maxBuffer: 1 << 28 }))
  const folder = (p) => p.replaceAll("\\", "/").slice(meta.workspace_root.length + 1).replace(/\/Cargo\.toml$/, "")
  const crates = Object.fromEntries(meta.packages.map((p) => [p.name, { folder: folder(p.manifest_path), uses: p.dependencies.filter((d) => d.path).map((d) => d.name) }]))
  const apps = readdirSync("apps").sort()
  const shared = (p) => Object.keys({ ...p.dependencies, ...p.devDependencies }).filter((d) => d.startsWith("@fathom/"))
  const pages = {}
  for (const name of readdirSync("packages")) pages[`@fathom/${name}`] = shared(json(`packages/${name}/package.json`))
  for (const app of apps) {
    const file = [`apps/${app}/package.json`, `apps/${app}/web/package.json`].find((f) => existsSync(f))
    if (file) pages[app] = shared(json(file))
  }
  return { apps, shells: apps.filter((a) => existsSync(`apps/${a}/src-tauri`)), crates, pages }
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  process.chdir(fileURLToPath(new URL("..", import.meta.url)))
  const args = process.argv.slice(2)
  const base = args.find((a) => !a.startsWith("--")) ?? "origin/main"
  let files = null
  try {
    files = base === "all" ? null : execFileSync("git", ["diff", "--name-only", "--no-renames", `${base}...HEAD`], { encoding: "utf8", stdio: ["ignore", "pipe", "ignore"] }).split("\n").filter(Boolean)
  } catch {
    console.error(`cannot compare with ${base}, so everything counts as affected`)
  }
  const found = affected(files, suite())
  if (args.includes("--json")) console.log(JSON.stringify(found))
  else {
    for (const kind of ["rust", "web", "shell"]) for (const part of found[kind]) console.log(`scripts/check.sh ${part} ${kind}`)
    for (const part of ["website", "deny"]) if (found[part]) console.log(`scripts/check.sh ${part}`)
    console.log("scripts/check.sh tree")
  }
}
