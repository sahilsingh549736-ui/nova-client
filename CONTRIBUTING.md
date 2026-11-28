# Contributing to Nova Client

Thanks for taking an interest in Nova Client. It is an experimental Minecraft: Java Edition launcher, so clear bug reports and small, reviewable pull requests are especially helpful.

## Before opening an issue

- Search the existing issues to check whether the problem has already been reported.
- Include your operating system, Nova version or commit, and Minecraft version where relevant.
- Describe the steps needed to reproduce the issue and what you expected to happen.
- Include relevant logs only after removing access tokens, account details, personal file paths, and other private information.
- Do not post Microsoft credentials, session tokens, or private account data.

Use the **Bug report** issue form for defects and the **Feature request** form for suggestions.

## Development setup

Nova Client uses a Tauri 2 desktop shell, a Vite/JavaScript frontend, and a Rust backend.

1. Install Node.js 22+, stable Rust, and the official Tauri prerequisites for your operating system.
2. Clone the repository.
3. Install dependencies with `npm install`.
4. Start the desktop development build with `npm run tauri dev`.

To check the frontend production build, run:

```bash
npm run build
```

To create a native desktop bundle, run:

```bash
npm run tauri build
```

Native builds must be performed with the prerequisites for the target operating system. A successful frontend build alone does not prove that the desktop application or Minecraft launch flow works.

## Pull requests

- Keep each pull request focused on one change.
- Explain the user-visible effect and the reason for the change.
- Include manual test steps and the platforms you actually tested.
- Do not claim a platform, sign-in flow, loader, or game launch was tested unless you ran it.
- Update the README when a user-facing feature or limitation changes.
- Never commit credentials, tokens, generated build output, or personal configuration.

Please be respectful and constructive in issue and pull-request discussions.
