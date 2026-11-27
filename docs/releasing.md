# Releasing

One run of the **Release** workflow (`.github/workflows/release.yml`) builds the desktop app and
the CLI for macOS, Linux and Windows from one commit, signs what the release environment has keys
for, and publishes them as a GitHub release with their `SHA256SUMS`. It is Deadbolt's and Hex's
release pipeline (`anomalyco/deadbolt`, `anomalyco/hex`, `docs/releasing.md` in each), publishing
to GitHub releases instead of the Anomaly release service. Each platform's files come from one
script, the same on our machines as in CI, so a local build is what a release ships.

Below, `<Name>` is `NAME` and `<id>` is `BUNDLE_ID` from `apps/desktop/src/brand.rs`, `<cli>` the
CLI's `[[bin]]` name, `<lower>` the name in lower case, and `<v>` the version.

## What a release holds

| Platform | Files | Made by |
|---|---|---|
| macOS (universal) | `<Name>-<v>-macos-universal.dmg` (the app beside an Applications link), `<Name>-<v>-macos-universal.zip` (the app, for install.sh) | `scripts/release-macos.sh` |
| macOS arm64, x64 | `<cli>-<v>-darwin-<arch>.tar.gz` (the CLI) | `scripts/release-macos.sh` |
| Linux x64, arm64 | `<cli>-<v>-linux-<arch>.tar.gz` (the CLI, `<lower>-desktop`, desktop entry, icons), `.deb`, `.rpm`, `.AppImage` | `scripts/release-linux.sh` |
| Linux x64, arm64 (musl) | `<cli>-<v>-linux-<arch>-musl.tar.gz` (the static CLI, no app: Alpine, containers, glibc before 2.28) | `scripts/release-linux.sh` |
| Windows x64, arm64 | `<cli>-setup-<v>-windows-<arch>.exe` (the installer), `<cli>-<v>-windows-<arch>.zip` (`<cli>.exe`, `<lower>-desktop.exe`) | `scripts/release-windows.sh` |
| All | `install.sh`, `SHA256SUMS`, and `SHA256SUMS.sig` with a release key | `.github/release/assemble.sh` |

The app's icon, on every platform, comes from `apps/desktop/assets/icon` (its README says how to
replace it).

- **Linux** builds run in Docker, as Deadbolt's do: the app and CLI in `manylinux_2_28` (AlmaLinux 8,
  glibc 2.28), so they run on Debian 10, Ubuntu 18.10, RHEL 8 and newer; the static CLI with
  `musl-gcc` in Debian 12. The script fails unless both binaries link only glibc and libgcc_s (Rune
  loads Wayland, X11, xkbcommon, Vulkan and fontconfig at run time), need no glibc symbol newer
  than 2.28, the CLI holds no wgpu and runs on AlmaLinux 8 minimal, and the musl CLI is static. The
  `.deb` and `.rpm` are made with nfpm, as Hex's are (versions turn `0.0.0-dev-42` into
  `0.0.0~dev.42`); the tools are pinned by SHA-256.
- **macOS:** one universal app (arm64 and x86_64), as Deadbolt's, so one DMG serves every Mac.
  The DMG opens in a styled window, as Hex's does: `.github/release/make-dmg.sh` copies in the
  background and Finder layout that `apps/desktop/assets/dmg/render.sh` makes (its README), and
  the app's icon as the volume's.
- **Windows:** a per-user Inno Setup installer, as Hex's (`packaging/windows/setup.iss`): no
  administrator, the app in `%APPDATA%\<lower>`, the CLI in its `bin`, on the user's `PATH`, a Start
  Menu entry, "Open with" for PDFs, and an Apps & Features entry to uninstall. Settings stay.

## Building locally

Each script builds this machine's platform into `dist/` (or the directory it's given), with
`install.sh` and `SHA256SUMS`. `READER_VERSION=0.0.0-dev-1` stamps a release version into the app
crates first (`scripts/set-crate-version.sh`: CI does this, and nothing commits it).

```sh
scripts/release-macos.sh               # a Mac: Xcode's command-line tools; READER_CODESIGN_IDENTITY signs with a certificate instead of ad hoc
scripts/verify-macos-release.sh dist <v>
CARGO_BUILD_JOBS=16 scripts/release-linux.sh   # Linux x64 or arm64, with Docker
READER_WINDOWS_ARCH=x86_64 scripts/release-windows.sh   # Git Bash on Windows (or aarch64); installs Inno Setup 6.7.1 if missing
```

To try the install script on a build, point it at the directory:

```sh
READER_RELEASE_URL=file://$PWD/dist READER_INSTALL=/tmp/try/bin READER_APPLICATIONS=/tmp/try/Applications sh dist/install.sh
```

## The workflow

| Channel | Runs on | Version | Publishes |
|---|---|---|---|
| `dev` | a push to `dev` (not docs- or Markdown-only), a dispatch from `dev` | `0.0.0-dev-<run>` (`.<attempt>` on a full rerun) | the prerelease `v0.0.0-dev-<run>` |
| `check` | a dispatch (`channel: check`) from `dev` or `main` | as `dev` from `dev`, as `stable` from `main` | nothing: builds, signs and verifies only |
| `stable` | a push of tag `v<version>`, a dispatch from `main` | `apps/desktop`'s and `apps/cli`'s version, a new `X.Y.Z` | the release `v<version>`, marked Latest; notes from `docs/releases/<version>.md` if there is one, else GitHub's |

`dev` is a channel branch: `git push origin main:dev` cuts a dev build. Releases never cancel each
other. `.github/release/plan.sh` decides all of this from the event and the ref.

```text
Release
├─ plan                     plan.sh: channel, version, tag, notes
├─ build-linux-{x64,arm64}  scripts/release-linux.sh                         [build]
├─ build-macos              scripts/release-macos.sh, verify-macos-release.sh [build]
├─ build-windows-{x64,arm64} scripts/release-windows.sh                      [build]
├─ sign-macos               Developer ID, notarized and stapled, with the Apple values [release]
├─ verify-macos             Gatekeeper, staples, a launch, on the signed files [build]
└─ publish                  assemble.sh (+ SHA256SUMS.sig), publish-github-release.sh [release]
```

- **Build jobs** run repository code with no environment and no secrets.
- **Release jobs** (`sign-macos`, `publish`) run in the `release` environment, check out only
  `.github/release/` (and, as data, `brand.rs`, `apps/cli/Cargo.toml` and `docs/releases/`), and run
  only those scripts and SHA-pinned actions on artifacts they treat as data. Each secret reaches
  only the step that uses it.
- **Artifacts** each carry a `SHA256SUMS` whose digest the job that made it reports; every job that
  downloads one checks it (`.github/release/upload`, `download`, `verify-artifacts.sh`).
  `assemble.sh` accepts only this version's file names, and every one of them.
- **Publishing** makes a draft, uploads every file, downloads each again to compare, then
  publishes it (GitHub makes the tag then), so an install never sees half a release.

`.github/workflows/release.yml` and `.github/release/` are the security boundary: protect
`.github/` with CODEOWNERS and a ruleset, and limit the `release` environment to `dev`, `main`
and `v*` tags, as Deadbolt and Hex do.

## Signing and the secrets

None of these are needed for a release: without them macOS ships signed ad hoc, `SHA256SUMS`
ships unsigned, and Windows ships unsigned. Add each to the **`release` environment**
(Settings › Environments › release); none goes in the repository.

| Name | Kind | What it is |
|---|---|---|
| `APPLE_SIGNING_CERTIFICATE` | secret | The **Developer ID Application** certificate and its key, as a base64 `.p12` with no password |
| `APPLE_NOTARY_KEY` | secret | An App Store Connect API key (`.p8`, PEM or base64), for `notarytool` |
| `APPLE_TEAM_ID` | variable | The Apple Developer team ID the certificate names |
| `APPLE_NOTARY_KEY_ID`, `APPLE_NOTARY_ISSUER_ID` | variables | The API key's ID and its issuer ID |
| `RELEASE_SIGNING_KEY` | secret | An ed25519 private key (PEM) that signs `SHA256SUMS`; its public key is `.github/release/signing.pub` |

- **macOS, now (dev):** ad hoc, which Deadbolt's and Hex's build jobs do too. The app runs and is
  sealed, but a downloaded DMG or zip makes Gatekeeper ask first (right-click › Open, or System
  Settings › Privacy & Security › Open Anyway). `install.sh` downloads with curl, which marks
  nothing as quarantined, so its installs open without asking. Locally, `READER_CODESIGN_IDENTITY`
  signs with a certificate from the keychain (an Apple Development one works on your own Macs).
- **macOS, with a Developer ID:** all four Apple values make `sign-macos` sign the app and CLI with
  the hardened runtime and a timestamp, notarize them, and staple the app and DMG; `verify-macos`
  then requires Gatekeeper to accept them. The Developer ID needs the paid Apple Developer Program.
  Export the certificate from Keychain Access as a `.p12` with an empty password, then
  `base64 -i cert.p12 | gh secret set APPLE_SIGNING_CERTIFICATE --env release`; make the API key in
  App Store Connect › Users and Access › Integrations (Developer role), and
  `gh secret set APPLE_NOTARY_KEY --env release < AuthKey_<id>.p8`.
- **SHA256SUMS** (Hex signs its Linux files with ed25519 the same way): make a key once, keep the
  private half out of the repository, and commit the public half; from then on every release must
  be signed, and `install.sh` refuses one that isn't. It checks with OpenSSL 3. Where `openssl`
  can't (stock macOS's LibreSSL, the OpenSSL 1.1 of RHEL 8 and Ubuntu 20.04), it installs on the
  checksums alone and says, before and after installing, that the signature was not verified.
  Neither Deadbolt nor Hex checks a signature there: Deadbolt's installer checks none, and Hex
  has no macOS install script, while its Linux one requires OpenSSL 3 on a Debian 12 floor.

  ```sh
  openssl genpkey -algorithm ed25519 -out release-signing.pem
  openssl pkey -in release-signing.pem -pubout -out .github/release/signing.pub
  gh secret set RELEASE_SIGNING_KEY --env release < release-signing.pem
  ```

  Check one by hand: `openssl pkeyutl -verify -pubin -inkey signing.pub -rawin -in SHA256SUMS -sigfile SHA256SUMS.sig`.
- **Windows:** unsigned, so SmartScreen warns on the first run. Hex signs its executables and
  installers through Azure Artifact Signing (variables `AZURE_CLIENT_ID`, `AZURE_TENANT_ID`,
  `AZURE_SUBSCRIPTION_ID`, `AZURE_TRUSTED_SIGNING_ENDPOINT`, `AZURE_TRUSTED_SIGNING_ACCOUNT_NAME`,
  `AZURE_TRUSTED_SIGNING_CERTIFICATE_PROFILE`, through OIDC); adding that means its `sign-windows`
  jobs, and there is no self-made dev certificate Windows would trust.

## The install script

`curl -fsSL https://github.com/<owner>/<repo>/releases/latest/download/install.sh | sh`
(`.github/release/install.sh`, written with the names and the release key by `render-install.sh`)
installs the app and the CLI, as Deadbolt's installs its CLI and app:

- **Linux:** the CLI and `<lower>-desktop` in `~/.local/bin`, the desktop entry
  (`~/.local/share/applications/<id>.desktop`) and the hicolor icons, so the launcher lists the app.
  On musl or a glibc before 2.28 it installs the static CLI alone.
- **macOS:** `<Name>.app` in `/Applications` (`~/Applications` when that isn't writable), and the CLI
  in `~/.local/bin`. It replaces only an app with the same bundle identifier.
- Every download must match `SHA256SUMS`, and with a release key `SHA256SUMS` must carry its
  signature. It says how to put `~/.local/bin` on `PATH` when it isn't.
- `sh -s -- uninstall` removes what it installed; settings stay.

| Variable | |
|---|---|
| `READER_CHANNEL` | `stable` or `dev`. Unset, stable, or the newest dev build while there is no stable release (as Hex's installer) |
| `READER_VERSION` | a stable version, from its release |
| `READER_INSTALL` | where the CLI (and on Linux the app) goes; `~/.local/bin` |
| `READER_APPLICATIONS` | macOS: where the app goes |
| `READER_LIBC` | Linux: `gnu` or `musl` instead of detecting it |
| `READER_RELEASE_URL` | a directory of release files (`https://`, `http://`, `file://`) instead of GitHub |

While the repository is private, GitHub serves its releases only to signed-in users, so the
script can't download them: fetch one with `gh release download <tag> -D <dir>` and run it with
`READER_RELEASE_URL=file://<dir>`.

## How this differs from Deadbolt and Hex

- **GitHub releases instead of the Anomaly release service:** no manifests, OIDC publishing or
  AWS Secrets Manager. The secrets are the `release` environment's own, and dev builds are
  prereleases. Deadbolt and Hex mirror only stable releases to GitHub.
- **No updater, Homebrew, AUR, npm or provenance attestations** (GitHub's attestations need
  Enterprise Cloud on a private repository), and no `install.json` receipt, which their updaters
  read.
- **Unsigned builds ship on every channel**, stable included; Deadbolt and Hex fail a stable
  release without Developer ID and Azure signing. Set the Apple values before the first stable
  release you mean to hand out.
- **One signature over `SHA256SUMS`** instead of Hex's signature per Linux executable: it covers
  every file of every platform.
- **macOS has no Touch ID helper** (Deadbolt) **and no asset catalogue** (Hex): its icon is a plain
  `.icns`, as Deadbolt's and Knife's.
- **Windows** has no signed setup engine (Hex's two-pass Inno Setup build), since nothing is signed.
