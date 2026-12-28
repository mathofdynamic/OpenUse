# Changelog

## 0.3.2 - 2026-12-28

- Installing a new version now updates the old one without asking to uninstall it. Sessions, settings and shortcuts stay, and the new version opens by itself.

## 0.3.1 - 2026-12-28

- Fixed: OpenUse asked to sign in although Claude Code was already signed in. It now uses the Claude Code on the PC as it is set up. Only a plain API key is still refused.

## 0.3.0 - 2026-12-28

- New Windows app written in Rust (Tauri 2), in `apps/openuse`. It needs no .NET and no Electron.
- Claude stays open between requests and its commands run while it is still writing them.
- Windows is controlled by Rust code based on Freefall (MIT). Esc twice stops everything.
- Sessions remember results and facts for later requests, and the sessions of 0.2 are taken over.
- Windows 11 interface with Mica, tabs, a small panel while it works, light and dark, English and Persian.
- Only Claude is supported for now. Codex, OpenCode, the AI Gateway and macOS remain in `apps/desktop`.

## 0.2.1 - 2026-12-27

- Claude tasks run only on the signed-in Claude plan; API keys and gateway settings are ignored.
- Claude sign-in, network, usage-limit, and billing problems now show a clear message.
- Approvals can take longer than 60 seconds without breaking a Claude task; a task can run for up to 15 minutes.
- Fixed an app crash when the native controller stopped while receiving a command.
- Added a Windows build that tests, packages, installs, and starts OpenUse on GitHub Actions.

## 0.2.0 - 2026-09-05

- Preserved one shared Electron/React/TypeScript product across Windows and macOS.
- Redesigned the Control Room and Settings for large, medium, compact, narrow, and short-height windows.
- Added monochrome design tokens, a user-selected primary color, live appearance preview, blur, opacity, and cursor visibility settings.
- Added macOS vibrancy and Windows Acrylic requests with a neutral translucent fallback.
- Replaced the four-model primary source with validated dynamic Vercel AI Gateway discovery, local cache, refresh, filtering, capability badges, and current pricing.
- Added provider-neutral reasoning selection and per-model compatibility handling.
- Added validated Gateway request-cost capture, live task/lifetime spend, approximate 20-step estimates, and a privacy-safe usage ledger.
- Added a custom OpenAI-compatible endpoint path with Ollama and LM Studio presets.
- Added named local subscription runtimes for Codex, Claude Code, and OpenCode with provider-owned authentication, optional model IDs, and one guarded per-task MCP bridge.
- Added the cross-platform click-through OpenUse Agent Cursor with target geometry, DPI, display, semantic-action, and reduced-motion support.
- Added perceptible interruptible cursor travel and a short terminal hold so brief tasks do not hide their final target before it can be understood; Stop remains immediate.
- Added local task threads, folders, task history, continuation summaries, and automatic model-transcript compaction without persisting private observations.
- Added an x64 Windows NSIS installer containing the real .NET controller and packaged-resource resolution.
- Added settings v2 → v3 migration, cursor geometry tests, catalog/pricing/reasoning tests, usage tests, and Windows native/preflight coverage.
- Updated architecture, security, development, Windows, macOS, design, usage, and qualification documentation.

## 0.1.0

- Initial local-first Computer Use runtime and platform controller architecture.
