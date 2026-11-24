const fs = require("node:fs")
const path = require("node:path")

/** Runtime DLLs from the official hamlib-w64 zip. The MinGW build needs the gcc and winpthread libraries beside libhamlib. */
const REQUIRED_HAMLIB_DLLS = [
  "libhamlib-4.dll",
  "libgcc_s_seh-1.dll",
  "libwinpthread-1.dll",
  "libusb-1.0.dll",
]

function hamlibBin(root) {
  return path.join(root, "hamlib", "hamlib-w64-4.7.2", "bin")
}

function missingHamlibDlls(bin) {
  return REQUIRED_HAMLIB_DLLS.filter((name) => !fs.existsSync(path.join(bin, name)))
}

function main() {
  const root = path.resolve(__dirname, "..")
  const bin = hamlibBin(root)
  const missing = missingHamlibDlls(bin)
  if (missing.length) {
    console.error(`Hamlib runtime DLLs are missing from ${bin}:`)
    for (const name of missing) console.error(`  ${name}`)
    console.error(
      "Download https://github.com/Hamlib/Hamlib/releases/download/4.7.2/hamlib-w64-4.7.2.zip and extract it so those DLLs are in hamlib/hamlib-w64-4.7.2/bin. The Windows CI job does this before tauri build, and the NSIS installer copies every DLL in that folder next to Fathom.exe.",
    )
    process.exit(1)
  }
  console.log(`Hamlib runtime ready (${REQUIRED_HAMLIB_DLLS.length} DLLs) in ${bin}`)
}

if (require.main === module) main()

module.exports = { REQUIRED_HAMLIB_DLLS, hamlibBin, missingHamlibDlls }
