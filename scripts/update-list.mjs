// Add a version to the list that the apps read, updates/APP.json on the
// project's site. It sends nothing. See docs/updates.md.
//
// usage: update-list.mjs APP CONF FILES DOWNLOADS PAGE SITE [--notes FILE] [--test]
//
//   APP        fathomlogger, fathomcw or fathomdigital
//   CONF       the app's src-tauri/tauri.conf.json: its name, version and public key
//   FILES      a folder with the packages and their .sig files
//   DOWNLOADS  the address that the packages can be downloaded under
//   PAGE       the page of the version
//   SITE       a checkout of fathomradio.com
import { createHash, createPublicKey, verify } from "node:crypto"
import { existsSync, mkdirSync, readFileSync, readdirSync, writeFileSync } from "node:fs"
import { dirname, join } from "node:path"
import { fileURLToPath } from "node:url"

const text = (base64) => Buffer.from(base64.trim(), "base64").toString("utf8")

/** The comment that was signed with `data`, or an error when the signature does not fit. As minisign writes it. */
export function signedComment(data, signature, key) {
  const pub = Buffer.from(text(key).split("\n")[1] ?? "", "base64")
  const [, first, comment = "", second = ""] = text(signature).split("\n")
  const sig = Buffer.from(first ?? "", "base64")
  if (pub.length !== 42 || sig.length !== 74) throw Error("this is no key or no signature")
  if (!pub.subarray(2, 10).equals(sig.subarray(2, 10))) throw Error("signed with another key")
  const der = Buffer.concat([Buffer.from("302a300506032b6570032100", "hex"), pub.subarray(10)])
  const spki = createPublicKey({ key: der, format: "der", type: "spki" })
  const hash = createHash("blake2b512").update(data).digest()
  const trusted = comment.replace(/^trusted comment: /, "").replace(/\r$/, "")
  const whole = Buffer.concat([sig.subarray(10), Buffer.from(trusted)])
  if (sig.toString("latin1", 0, 2) !== "ED" || !verify(null, hash, spki, sig.subarray(10)) || !verify(null, whole, spki, Buffer.from(second, "base64")))
    throw Error("the signature does not fit the file")
  return Object.fromEntries(trusted.split("\t").map((field) => [field.slice(0, field.indexOf(":")), field.slice(field.indexOf(":") + 1)]))
}

/** What installs `name`, as `fathom_update::target` names it. */
export function targets(name) {
  const kinds = [[".deb", "linux", "deb"], [".rpm", "linux", "rpm"], [".appimage", "linux", "appimage"], [".exe", "windows", "nsis"], [".msi", "windows", "msi"], [".app.tar.gz", "darwin", "app"]]
  const archs = { x86_64: ["amd64", "x86_64", "x64"], aarch64: ["arm64", "aarch64"], armv7: ["armhf", "armv7hl"], i686: ["x86", "i686", "i386"] }
  const low = name.toLowerCase()
  const kind = kinds.find(([end]) => low.endsWith(end))
  const has = (word) => new RegExp(`(^|[^a-z0-9])${word}([^a-z0-9_]|$)`).test(low)
  const found = has("universal") ? ["x86_64", "aarch64"] : Object.keys(archs).filter((arch) => archs[arch].some(has))
  if (!kind || !found.length) throw Error(`${name}: the name does not say the system and the processor`)
  return found.map((arch) => `${kind[1]}-${arch}-${kind[2]}`)
}

/** GitHub puts a dot for a space in the name of an uploaded file. */
const online = (name) => name.replace(/[^A-Za-z0-9._+-]+/g, ".")

export function release(conf, dir, downloads, page, { notes = "", test = false, now = new Date() } = {}) {
  const { productName, version } = conf
  const key = conf.plugins?.updater?.pubkey
  if (!key) throw Error("the app has no public key yet, so no copy could install this")
  if (!downloads.startsWith("https://") || !page.startsWith("https://")) throw Error("the addresses have to begin with https://")
  const files = []
  const platforms = {}
  for (const name of readdirSync(dir).filter((n) => !n.endsWith(".sig")).sort()) {
    const data = readFileSync(join(dir, name))
    files.push({ name: online(name), size: data.length, sha256: createHash("sha256").update(data).digest("hex") })
    // Not all are installed by the app: a .dmg is only for the first time.
    if (!existsSync(join(dir, `${name}.sig`))) continue
    const signature = readFileSync(join(dir, `${name}.sig`), "utf8").trim()
    let signed
    try {
      signed = signedComment(data, signature, key)
    } catch (e) {
      throw Error(`${name}: ${e.message}`)
    }
    if (signed.version !== version) throw Error(`${name}: signed as version ${signed.version ?? "unknown"}, not ${version}`)
    if (!signed.file?.startsWith(productName)) throw Error(`${name}: signed as ${signed.file}, not as ${productName}`)
    for (const target of targets(name)) {
      if (platforms[target]) throw Error(`${name}: a second file for ${target}`)
      platforms[target] = { url: `${downloads.replace(/\/$/, "")}/${online(name)}`, signature }
    }
  }
  if (!Object.keys(platforms).length) throw Error("no signed package in that folder")
  return { version, test: test || version.includes("-"), page, published: now.toISOString().replace(/\.\d+/, ""), notes, files, platforms }
}

/** The list with `added` in place of an older entry of the same version. */
export const listed = (list, added) => ({ releases: [added, ...(list?.releases ?? []).filter((r) => r.version !== added.version)] })

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const args = process.argv.slice(2)
  const test = args.includes("--test")
  const at = args.indexOf("--notes")
  const notes = at < 0 ? "" : readFileSync(args.splice(at, 2)[1], "utf8").trim()
  const [app, conf, dir, downloads, page, site] = args.filter((a) => a !== "--test")
  if (!site || !/^[a-z]+$/.test(app)) {
    console.error("usage: update-list.mjs APP CONF FILES DOWNLOADS PAGE SITE [--notes FILE] [--test]")
    process.exit(2)
  }
  const file = join(site, "public", "updates", `${app}.json`)
  const added = release(JSON.parse(readFileSync(conf, "utf8")), dir, downloads, page, { notes, test })
  const list = listed(existsSync(file) ? JSON.parse(readFileSync(file, "utf8")) : null, added)
  mkdirSync(dirname(file), { recursive: true })
  writeFileSync(file, `${JSON.stringify(list, null, 2)}\n`)
  console.log(`${file}: ${added.version} for ${Object.keys(added.platforms).join(", ")}`)
}
