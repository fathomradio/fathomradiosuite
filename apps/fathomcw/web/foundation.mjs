// Check out the pinned fathomradio/fathom commit into ../.foundation, where
// the @fathom/theme and @fathom/waterfall packages are read from. The commit
// is the one every shared crate in ../Cargo.toml pins.
import { execFileSync } from "node:child_process"
import { existsSync, readFileSync } from "node:fs"
import { join } from "node:path"
import { fileURLToPath } from "node:url"

const url = "https://github.com/fathomradio/fathom"
const root = fileURLToPath(new URL("../", import.meta.url))
const dir = join(root, ".foundation")
const pins = [...readFileSync(join(root, "Cargo.toml"), "utf8").matchAll(/^fathom-.*?rev = "([0-9a-f]{40})"/gm)]
const rev = pins[0]?.[1]
if (!rev || pins.some((m) => m[1] !== rev)) throw Error("Expected one shared Fathom revision in Cargo.toml")
const git = (...args) => execFileSync("git", args, { encoding: "utf8" }).trim()
if (!existsSync(dir)) {
  git("clone", "--no-checkout", url, dir)
  git("-C", dir, "checkout", "--detach", rev)
}
if (git("-C", dir, "rev-parse", "HEAD") !== rev)
  throw Error(`.foundation is not at ${rev}. Check that commit out there, or point it at your local workspace on purpose.`)
