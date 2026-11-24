const assert = require("node:assert/strict")
const fs = require("node:fs")
const os = require("node:os")
const path = require("node:path")
const test = require("node:test")
const { REQUIRED_HAMLIB_DLLS, hamlibBin, missingHamlibDlls } = require("./require-hamlib.cjs")

test("the Windows config bundles every Hamlib runtime DLL next to the exe", () => {
  const config = JSON.parse(fs.readFileSync(path.join(__dirname, "../src-tauri/tauri.windows.conf.json"), "utf8"))
  const resources = config.bundle.resources
  assert.deepEqual(resources, { "../hamlib/hamlib-w64-4.7.2/bin/*.dll": "" })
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
