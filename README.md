# Nova Client

**An experimental desktop launcher for Minecraft: Java Edition, built with Tauri 2, Vite, JavaScript, and Rust.**

[![Build](https://github.com/sahilsingh549736-ui/nova-client/actions/workflows/build.yml/badge.svg)](https://github.com/sahilsingh549736-ui/nova-client/actions/workflows/build.yml)

> **Project status:** Early prototype. Nova Client is not yet a verified, stable release. The repository contains source code; do not treat it as a tested installer.

Nova Client brings Minecraft version discovery, mod-loader profiles, mod management, account sign-in, and server-status checks into one desktop application. The project is actively experimental, and some features still need native-build and real-game verification.

## Feature highlights

- **Microsoft account sign-in:** Uses a device-code flow through the CrustCore authenticator. Nova does not ask you to enter your Microsoft password inside the app.
- **Guest display profile:** Lets you personalise the launcher without signing in. Guest mode is for the launcher interface only; it cannot authenticate or launch Minecraft.
- **Minecraft version discovery:** Reads Minecraft Java release metadata and scans existing local version folders.
- **Mod-loader profiles:** Includes Vanilla, Fabric, Forge, NeoForge, Quilt, and Legacy Fabric profile options.
- **Mod management:** Supports manual JAR mod management and Modrinth search/install for compatible loaders.
- **Optional performance preset:** Includes a Fabric-focused performance-mod preset.
- **Server status:** Looks up server status through mcsrvstat.us.
- **Skin controls:** Provides upload and equip/hide controls for cosmetics already owned by the signed-in Minecraft account.
- **Conservative launch defaults:** Uses a 512 MB minimum memory setting, a 1.5 GB default maximum, up to three concurrent downloads, and a 1280×720 game window.

## Screenshots and demo

Screenshots and a demo GIF are **not available in the repository yet**. We will add genuine application captures after a repeatable native build and first-launch flow have been verified. No mock screenshots are used here.

## Build from source

### Arch Linux

Install the system dependencies:

```bash
sudo pacman -Syu
sudo pacman -S --needed base-devel curl wget file openssl webkit2gtk-4.1 gtk3 librsvg libayatana-appindicator rustup nodejs npm
rustup default stable
```

Clone the repository and start the development build:

```bash
git clone https://github.com/sahilsingh549736-ui/nova-client.git
cd nova-client
npm install
npm run tauri dev
```

Create a native package:

```bash
npm run tauri build
```

Tauri build output is written under `src-tauri/target/release/bundle/`.

### Windows and macOS

Build natively on the target operating system. The project uses Node.js 22+, stable Rust, and the official Tauri platform prerequisites:

- **Windows:** Microsoft C++ Build Tools and the WebView2 runtime.
- **macOS:** Xcode Command Line Tools.

Then run:

```bash
npm install
npm run tauri dev
```

For a release package, run `npm run tauri build`.

## Build automation

The GitHub Actions workflow is configured to attempt Linux, Windows, and macOS builds when code is pushed to `main`, when a `v*` tag is pushed, or when the workflow is started manually. Check the [Actions tab](https://github.com/sahilsingh549736-ui/nova-client/actions) for the latest results. Build artifacts are uploaded only when the corresponding build job succeeds.

A configured workflow is not proof that every platform currently builds; check the run result before downloading or distributing an artifact.

## Known limitations

- A successful native build and an end-to-end Minecraft launch have **not yet been verified for this source snapshot**.
- Microsoft sign-in, loader installation, profile APIs, and game launching still require real-device testing.
- The account session is held in process memory and is not persisted securely between app restarts.
- Modrinth dependency chains are not resolved as complete modpacks.
- Reusing an existing game directory is best-effort and does not import every third-party launcher's metadata.
- FPS depends on the computer, drivers, Java runtime, Minecraft version, render distance, and mods. Nova cannot guarantee a target frame rate.

## Feedback and contributions

Found a bug or have an idea? Please use the repository's [issue tracker](https://github.com/sahilsingh549736-ui/nova-client/issues). The issue forms help collect the operating system, app version, reproduction steps, and relevant logs.

Before sharing logs, remove access tokens, account details, personal paths, and other private information. Contributions and fixes can be submitted through pull requests.

## Security and attribution

- Never enter your Microsoft password into Nova. Authentication should happen on Microsoft's device-login website.
- Review third-party mods before installing them.
- Nova Client is an independent project and is not affiliated with Mojang Studios, Microsoft, Modrinth, or mcsrvstat.us.
- Minecraft: Java Edition ownership is required for legitimate account-based play. Nova does not provide cracked mode or bypass ownership checks.
