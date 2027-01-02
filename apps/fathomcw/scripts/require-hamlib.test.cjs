const assert = require("node:assert/strict")
const fs = require("node:fs")
const os = require("node:os")
const path = require("node:path")
const test = require("node:test")
const {
  REQUIRED_HAMLIB_DLLS,
  REQUIRED_HAMLIB_LICENSES,
  hamlibBin,
  missingHamlibDlls,
  missingHamlibFiles,
} = require("./require-hamlib.cjs")

test("the Windows config bundles the Hamlib DLLs and rigctld next to the exe, with Hamlib's licenses", () => {
  const config = JSON.parse(fs.readFileSync(path.join(__dirname, "../src-tauri/tauri.windows.conf.json"), "utf8"))
  const resources = config.bundle.resources
  assert.equal(resources["../hamlib/hamlib-w64-4.7.2/bin/*.dll"], "")
  assert.equal(resources["../hamlib/hamlib-w64-4.7.2/bin/rigctld.exe"], "rigctld.exe")
  for (const name of REQUIRED_HAMLIB_LICENSES) {
    assert.equal(resources[`../hamlib/hamlib-w64-4.7.2/${name}`], `licenses/hamlib/${name}`)
  }
  assert.equal(resources["../packaging/hamlib/SOURCE.txt"], "licenses/hamlib/SOURCE.txt")
  assert.ok(fs.existsSync(path.join(__dirname, "../packaging/hamlib/SOURCE.txt")))
  assert.equal(hamlibBin(path.join(__dirname, "..")), path.resolve(__dirname, "../hamlib/hamlib-w64-4.7.2/bin"))
  assert.ok(REQUIRED_HAMLIB_DLLS.includes("libhamlib-4.dll"))
})

test("a complete Hamlib bin directory reports no missing DLLs", () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "hamlib-"))
  for (const name of REQUIRED_HAMLIB_DLLS) fs.writeFileSync(path.join(dir, name), "")
  assert.deepEqual(missingHamlibDlls(dir), [])
  fs.rmSync(path.join(dir, "libusb-1.0.dll"))
  assert.deepEqual(missingHamlibDlls(dir), ["libusb-1.0.dll"])
})

test("rigctld and the license files are required too", () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "hamlib-"))
  fs.mkdirSync(path.join(dir, "bin"))
  for (const name of REQUIRED_HAMLIB_DLLS) fs.writeFileSync(path.join(dir, "bin", name), "")
  assert.deepEqual(missingHamlibFiles(dir), [path.join("bin", "rigctld.exe"), ...REQUIRED_HAMLIB_LICENSES])
  fs.writeFileSync(path.join(dir, "bin", "rigctld.exe"), "")
  for (const name of REQUIRED_HAMLIB_LICENSES) fs.writeFileSync(path.join(dir, name), "")
  assert.deepEqual(missingHamlibFiles(dir), [])
})
