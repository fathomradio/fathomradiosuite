import assert from "node:assert/strict"
import { createHash, generateKeyPairSync, sign } from "node:crypto"
import { mkdtempSync, rmSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"
import test from "node:test"

import { listed, release, targets } from "./update-list.mjs"

const base64 = (value) => Buffer.from(value).toString("base64")
function signer(id) {
  const { publicKey, privateKey } = generateKeyPairSync("ed25519")
  const raw = publicKey.export({ format: "der", type: "spki" }).subarray(-32)
  return {
    pubkey: base64(`untrusted comment: test\n${base64(Buffer.concat([Buffer.from("Ed"), Buffer.from(id), raw]))}\n`),
    sign(data, file, version) {
      const one = sign(null, createHash("blake2b512").update(data).digest(), privateKey)
      const comment = `timestamp:1\tfile:${file}${version ? `\tversion:${version}` : ""}`
      const two = sign(null, Buffer.concat([one, Buffer.from(comment)]), privateKey)
      return base64(`untrusted comment: test\n${base64(Buffer.concat([Buffer.from("ED"), Buffer.from(id), one]))}\ntrusted comment: ${comment}\n${base64(two)}\n`)
    },
  }
}
const mine = signer("mykeymyk")
const conf = { productName: "Fathom Logger", version: "0.2.0", plugins: { updater: { pubkey: mine.pubkey } } }
const NAME = "Fathom Logger_0.2.0_amd64.deb"
const DOWNLOADS = "https://github.com/fathomradio/fathomlogger/releases/download/v0.2.0"
const PAGE = "https://github.com/fathomradio/fathomlogger/releases/tag/v0.2.0"

function made(files, change = {}) {
  const dir = mkdtempSync(join(tmpdir(), "update-list-"))
  try {
    for (const [name, data] of Object.entries(files)) writeFileSync(join(dir, name), data)
    return release({ ...conf, ...change }, dir, DOWNLOADS, PAGE, { now: new Date(0) })
  } finally {
    rmSync(dir, { recursive: true })
  }
}

test("a signed package is listed with its address, and an unsigned one only to download", () => {
  const entry = made({ [NAME]: "new", [`${NAME}.sig`]: mine.sign("new", NAME, "0.2.0"), "Fathom.Logger_0.2.0_x64.dmg": "disk" })
  assert.deepEqual(Object.keys(entry.platforms), ["linux-x86_64-deb"])
  assert.equal(entry.platforms["linux-x86_64-deb"].url, `${DOWNLOADS}/Fathom.Logger_0.2.0_amd64.deb`)
  assert.deepEqual(entry.files.map((f) => f.name), ["Fathom.Logger_0.2.0_x64.dmg", "Fathom.Logger_0.2.0_amd64.deb"].sort())
  assert.equal(entry.published, "1970-01-01T00:00:00Z")
  assert.equal(entry.test, false)
  const list = listed({ releases: [{ version: "0.2.0" }, { version: "0.1.0" }] }, entry)
  assert.deepEqual(list.releases.map((r) => r.version), ["0.2.0", "0.1.0"])
  assert.equal(list.releases[0], entry)
})

test("what no copy would install is refused before it is published", () => {
  const sig = `${NAME}.sig`
  const good = mine.sign("new", NAME, "0.2.0")
  assert.throws(() => made({ [NAME]: "changed", [sig]: good }), /does not fit/)
  assert.throws(() => made({ [NAME]: "new", [sig]: signer("otherkey").sign("new", NAME, "0.2.0") }), /another key/)
  assert.throws(() => made({ [NAME]: "new", [sig]: signer("mykeymyk").sign("new", NAME, "0.2.0") }), /does not fit/)
  assert.throws(() => made({ [NAME]: "new", [sig]: mine.sign("new", NAME, "0.1.0") }), /signed as version 0.1.0/)
  assert.throws(() => made({ [NAME]: "new", [sig]: mine.sign("new", NAME) }), /version unknown/)
  assert.throws(() => made({ [NAME]: "new", [sig]: mine.sign("new", "FathomCW_0.2.0_amd64.deb", "0.2.0") }), /not as Fathom Logger/)
  assert.throws(() => made({ [NAME]: "new" }), /no signed package/)
  assert.throws(() => made({ [NAME]: "new", [sig]: good }, { plugins: { updater: { pubkey: "" } } }), /no public key/)
})

test("the name says what a package is for", () => {
  assert.deepEqual(targets("Fathom Logger-0.2.0-1.x86_64.rpm"), ["linux-x86_64-rpm"])
  assert.deepEqual(targets("FathomCW_0.2.0_amd64.AppImage"), ["linux-x86_64-appimage"])
  assert.deepEqual(targets("FathomCW_0.2.0_x64-setup.exe"), ["windows-x86_64-nsis"])
  assert.deepEqual(targets("FathomCW_0.2.0_aarch64.app.tar.gz"), ["darwin-aarch64-app"])
  assert.deepEqual(targets("FathomCW_0.2.0_universal.app.tar.gz"), ["darwin-x86_64-app", "darwin-aarch64-app"])
  assert.throws(() => targets("FathomCW.app.tar.gz"), /does not say/)
})
