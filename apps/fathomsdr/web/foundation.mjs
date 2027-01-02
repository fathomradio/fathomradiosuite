import { execFileSync } from "node:child_process"
import { existsSync, readFileSync } from "node:fs"

const url = "https://github.com/fathomradio/fathom"
const pins = [...readFileSync("Cargo.toml", "utf8").matchAll(/^fathom-.*?rev = "([0-9a-f]{40})"/gm)]
const rev = pins[0]?.[1]
if (!rev || pins.some(m => m[1] !== rev)) throw Error("Expected one shared Fathom revision")
const git = (...args) => execFileSync("git", args, { encoding: "utf8" }).trim()
if (!existsSync(".foundation")) {
  git("clone", "--no-checkout", url, ".foundation")
  git("-C", ".foundation", "checkout", "--detach", rev)
}
if (git("-C", ".foundation", "rev-parse", "HEAD") !== rev)
  throw Error("Existing .foundation differs from Cargo.toml. Check out " + rev + " or use your local workspace explicitly.")
