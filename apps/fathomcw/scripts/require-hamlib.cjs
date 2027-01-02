const fs = require("node:fs")
const path = require("node:path")

/** Runtime DLLs from the official hamlib-w64 zip. The MinGW build needs the gcc and winpthread libraries beside libhamlib. */
const REQUIRED_HAMLIB_DLLS = [
  "libhamlib-4.dll",
  "libgcc_s_seh-1.dll",
  "libwinpthread-1.dll",
  "libusb-1.0.dll",
]

/** rigctld for the Radio panel's managed rigctld, next to the DLLs it uses. */
const REQUIRED_HAMLIB_PROGRAMS = ["rigctld.exe"]

/** Hamlib's license texts, shipped with the binaries (paths inside the zip's top folder). */
const REQUIRED_HAMLIB_LICENSES = ["COPYING.txt", "COPYING.LIB.txt", "LICENSE.txt"]

function hamlibRoot(root) {
  return path.join(root, "hamlib", "hamlib-w64-4.7.2")
}

function hamlibBin(root) {
  return path.join(hamlibRoot(root), "bin")
}

function missingHamlibDlls(bin) {
  return REQUIRED_HAMLIB_DLLS.filter((name) => !fs.existsSync(path.join(bin, name)))
}

/** Everything the Windows bundle takes from the Hamlib folder, relative to that folder. */
function missingHamlibFiles(hamlib) {
  const wanted = [
    ...REQUIRED_HAMLIB_DLLS.map((name) => path.join("bin", name)),
    ...REQUIRED_HAMLIB_PROGRAMS.map((name) => path.join("bin", name)),
    ...REQUIRED_HAMLIB_LICENSES,
  ]
  return wanted.filter((name) => !fs.existsSync(path.join(hamlib, name)))
}

function main() {
  const root = path.resolve(__dirname, "..")
  const hamlib = hamlibRoot(root)
  const missing = missingHamlibFiles(hamlib)
  if (missing.length) {
    console.error(`Hamlib files are missing from ${hamlib}:`)
    for (const name of missing) console.error(`  ${name}`)
    console.error(
      "Download https://github.com/Hamlib/Hamlib/releases/download/4.7.2/hamlib-w64-4.7.2.zip and extract it so its folder is hamlib/hamlib-w64-4.7.2. The Windows CI job does this before tauri build. The NSIS installer copies every DLL and rigctld.exe next to Fathom.exe, and Hamlib's license files into licenses/hamlib.",
    )
    process.exit(1)
  }
  console.log(`Hamlib runtime ready (${REQUIRED_HAMLIB_DLLS.length} DLLs, rigctld.exe, licenses) in ${hamlib}`)
}

if (require.main === module) main()

module.exports = {
  REQUIRED_HAMLIB_DLLS,
  REQUIRED_HAMLIB_PROGRAMS,
  REQUIRED_HAMLIB_LICENSES,
  hamlibBin,
  hamlibRoot,
  missingHamlibDlls,
  missingHamlibFiles,
}
