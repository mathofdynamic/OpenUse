# OpenUse for Windows (Rust)

Claude operates your apps while you watch. Rust does the work (Tauri 2), a web page draws the Windows 11 interface.

| Part | What it does |
|---|---|
| `crates/openuse-core` | Command lines, safety rules, sessions, the Claude Code connection, the task loop. Runs on any OS. |
| `crates/openuse-windows` | Sees and controls real windows, Esc twice to stop. |
| `vendor/freefall` | Freefall's Windows code (MIT) that `openuse-windows` builds on. |
| `apps/openuse/src-tauri` | The app: windows, worker thread, commands for the page. |
| `apps/openuse/src` | The interface, in English and Persian. |

## How it is fast

- Claude Code stays open between requests, so nothing has to start.
- Claude writes one command per line and each runs as soon as the line is complete.
- The window's controls are sent with every turn, so Claude never has to ask for them.
- Controls are named, never numbered: with numbers Claude mixed up `#20` and the button `2`.
- "Open Paint", "scroll down", "undo" and similar requests run without Claude.

## What it never does

- Use an API key. It uses the Claude Code on the PC as it is set up, with the login it already has.
- Type into password fields, or read them.
- Control command lines, the registry or password managers.
- Delete, send, buy or install without asking each time.

## Develop

```sh
pnpm install
pnpm --filter @openuse/app dev:ui      # the interface alone, with a simulated computer
pnpm --filter @openuse/app dev         # the app (Windows)
pnpm --filter @openuse/app build       # the installer (Windows), in target/release/bundle/nsis
cargo test --workspace
cargo run --release -p openuse-core --example speed -- --runs=2   # real Claude on simulated apps
```

`.github/workflows/app.yml` builds the installer on Windows, works in a real Notepad, then installs the app and uses it (`scripts/e2e-windows.mjs`) with a stand-in for Claude.
