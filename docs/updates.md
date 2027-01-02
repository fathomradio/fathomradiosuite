# New versions and installing them

FathomLogger, FathomCW and FathomDigital can tell that a newer version is out, download it and install it. Each step is a press by the operator. Looking once a day is off until it is turned on.

1. The app asks `https://www.fathomradio.com/updates/APP.json`. The question holds nothing about the operator. No version has been published yet, so there is no file and the app says so.
2. **Download** gets the package for this kind of installation and checks its signature. A package that was changed, was signed with another key, belongs to another app or has another version than the list says is thrown away.
3. **Install and restart** is refused while the app sends. Otherwise the app lets go of the radio and closes as it always does, and the new version opens.

| Installed from | What installs it |
| --- | --- |
| Debian or RPM package | `dpkg` or `rpm`, after the system asked for the password |
| AppImage | The app replaces its own file |
| Windows installer (`.exe`, `.msi`) | The installer, which opens the app again |
| macOS app | The app replaces itself |
| Arch package, archive or a build from source | Nothing. The app opens the page of the version |

An older version is never installed by the app. **Go back to an older version** opens its page.

`fathom-update` holds the list and the rules, `UpdatePanel` in `@fathom/ui` the buttons, and `src-tauri/src/updates.rs` of each app downloads and installs with Tauri's updater. FathomSatellite only tells of new versions.

## The key

Until an app has a public key, it only tells of new versions and opens their page. The key costs nothing. One key serves all three apps.

1. A maintainer runs `npx @tauri-apps/cli@latest signer generate -w fathom.key` on their own computer and chooses a password.
2. The text of `fathom.key.pub` goes into `plugins.updater.pubkey` in `src-tauri/tauri.conf.json` of each app. It is public.
3. `fathom.key` and the password go into the Actions secrets `TAURI_SIGNING_PRIVATE_KEY` and `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` of this repository, and nowhere else online. Keep a copy of both offline.

Whoever has the private key can put a program on every computer that runs the apps. If it is lost, installed copies can never install an update again, and every operator has to download the next version by hand.

This signature is not the one that Windows and macOS look for. Without a paid certificate they still warn when a package from the web is opened for the first time.

## Publishing a version

1. Raise the version in `src-tauri/tauri.conf.json` and `src-tauri/Cargo.toml`.
2. Build on each system with the two secrets set: `npx @tauri-apps/cli@2 build --config '{"bundle":{"createUpdaterArtifacts":true}}'`. This writes a `.sig` file beside each package. On macOS, put the processor into the name of the archive and its `.sig`, as in `FathomCW_0.2.0_aarch64.app.tar.gz`.
3. Publish the packages in a GitHub release of this repository. The tag names the app and its version, such as `fathomcw-v0.2.0`. They have to be downloadable without an account.
4. Add the version to the list, and merge that change to the site. The script checks every signature the way the apps do.

   ```bash
   node scripts/update-list.mjs fathomcw apps/fathomcw/src-tauri/tauri.conf.json PACKAGES \
     https://github.com/fathomradio/fathomradiosuite/releases/download/fathomcw-v0.2.0 \
     https://github.com/fathomradio/fathomradiosuite/releases/tag/fathomcw-v0.2.0 \
     website --notes notes.txt
   ```

No workflow does this yet.

## What was tried

On 2026-12-31, on Ubuntu 24.04 (x86-64) with a throwaway key: all three apps went from 0.1.0 to 0.1.1 as Debian packages and as AppImages. A changed file, another key, an older version under a new number, another app and a signature without a version were refused, going offline stopped a download, and FathomCW refused while it was armed. The window that asks for the password, the RPM package, Windows and macOS have not been tried.

## Moving things later

| What changes | Copies that are already installed |
| --- | --- |
| The repository, or where packages are kept | Go on. The list says where the packages are. The page of a version has to be under `github.com/fathomradio` or `www.fathomradio.com` |
| The address of the lists | Stop hearing of new versions, unless the old address goes on answering, also with a copy of the list. Redirects are not followed. The address is `LISTS` in `fathom-update` |
| The key | Install one more version signed with the old key, which brings the new public key. A copy that skipped that version has to be updated by hand |
| The name of an app (`productName`) | Refuse the package, because the name is part of what is signed. Update by hand, or keep the name |
| The app's `identifier` | Untried. The system may take it for another app |
