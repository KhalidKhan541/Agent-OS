<div align="center">

<img src="assets/logo.png" width="64" alt="Agent OS logo">

# Agent OS

**A fast, pure-Rust computer-use agent for Windows.**

Bring your own model subscription. Speak while it works, redirect it mid-task, and inspect every action it takes.

[Install](#install-on-windows) · [Architecture](#how-it-works) · [CLI](#command-line) · [Build from source](#build-from-source)

</div>

---

## What it does

Agent OS turns a spoken or typed goal into real Windows desktop actions. It combines native Win32 input, Windows UI Automation (UIA), local computer vision, and a model of your choice:

- **Local-first execution.** Clear destinations, control invocations, keyboard shortcuts, waits, and click-through overlays run in Rust with no model call in the loop.
- **Bring your own model.** Connect to an existing CLI login (Codex, Claude Code, Antigravity, OpenCode, Cursor, Kiro, Pi) or an OpenAI-compatible / Anthropic / Gemini API key. There is no separate Agent OS subscription. Your provider's quotas and billing still apply.
- **Mid-flight voice steering.** Partial transcripts are fed into a running task roughly every three words, so you can change direction without restarting.
- **Full observability.** A Dynamic Notch shows live status, and a companion timeline records utterances, steering updates, UI snapshots, tool calls, results, and timings, with Markdown and JSON export.

Say *"Open YouTube and find a Rust tutorial"*, then add *"actually, make it about ownership"* before the first run finishes. Press **Alt+Shift+Space** to talk, and **Esc** to stop.

## How it works

Before the first local action of a run, Agent OS runs a short model readiness check (or uses the first valid plan as the check). From there it decides what Windows can handle natively and what needs a model decision.

| Request | Execution path |
| --- | --- |
| "Open Downloads" | The [local command router](crates/agent-os-agent/src/local.rs) resolves the destination and launches it natively. |
| "Select the Save button" | [Windows UI Automation](crates/agent-os-uia/src/types.rs) builds a compact, DOM-like control tree with short IDs, bounds, state, and supported actions; Rust can invoke the control directly. |
| "Wait until Uploading disappears" | [Semantic waits](crates/agent-os-agent/src/executor.rs) poll for a specific element, value, or phrase locally. |
| "Draw a house with a red roof" | The [agent loop](crates/agent-os-agent/src/harness.rs) batches drawing commands, skips redundant checks between strokes, and requests a 360p verification frame to spot and repair mistakes. |

### Voice steering, three words at a time

The [voice steerer](crates/agent-os-voice/src/steerer.rs) consumes partial transcripts from local speech recognition and sends the sentence so far into the active run every ~3 words. Incomplete lead-ins like "Can you open" are held until a destination appears; silence flushes the trailing words. A clear local command can interrupt a pending first model turn.

### Interruptions and task switching

Say *"Open Calculator"* while a drawing is in progress: Agent OS pauses the drawing, handles the interruption, re-checks the screen, and resumes the original task. Say *"Make it red"* to update the current work in place.

The in-memory [agenda](crates/agent-os-agent/src/agenda.rs) supports nested interruptions that resume most recent first:

- **"Scratch that"** drops the active task and returns to the previous one.
- **"Don't do the previous task"** removes the most recently paused task.
- **Esc** or **Stop** cancels the run and clears paused work.

### Detecting change without wasting turns

- **Control events.** [Focus and foreground watchers](crates/agent-os-uia/src/watcher.rs) trigger debounced UIA snapshots and small diffs. Tools can also wait on conditions such as `wait_for: "Save|Retry"`, `wait_gone: "Uploading"`, or `watch_id: "e28"` with a baseline value.
- **Pixel motion.** A [Rust computer-vision loop](crates/agent-os-cursor/src/cv_watch.rs) samples a 96 × 54 grid, computes brightness and Sobel edges, and compares 48 tiles locally to estimate when motion starts and settles. Spatial tasks can also request a 240p overview and zoom in for detail.

### Warm provider sessions and background compaction

The [provider layer](crates/agent-os-providers/src) keeps persistent warm sessions for `agy acp`, `codex app-server`, Claude `stream-json`, `opencode acp`, Cursor, Kiro, and streaming HTTP/2 BYOK clients.

Long sessions roll over to a fresh provider context every 10 turns. At turn 7, two non-blocking background jobs pre-warm a standby session and pre-compact earlier turns on a separate ACP session (or an independent BYOK call), so turn 10 can swap in a summary plus the verbatim delta with no stall. Short 1–6 turn tasks never pay for compaction.

If a run stalls, Agent OS stops after three consecutive planning turns without progress, retries malformed output once, and surfaces provider quota notices. A positive `max_steps` imposes a hard turn limit.

## Install on Windows

Agent OS targets **Windows x64** and requires the MSVC runtime (installed by the installer or available with Visual C++ Redistributable).

1. Download `Agent-OS-Setup.exe` from [Releases](https://github.com/KhalidKhan541/Agent-OS/releases), or [build from source](#build-from-source). Close any running instance first.
2. Run the installer. It copies the app to `%LOCALAPPDATA%\Programs\Agent OS`, adds a Start menu shortcut, and opens onboarding. The installed build needs no Rust toolchain.
3. Optionally install the local voice pack (~318 MiB): **Moonshine Medium Streaming (Q8_0)** for transcription and **Silero VAD** for speech detection, installed under `%LOCALAPPDATA%\AgentOS-Computer\voice-0.6` with SHA-256 verification. You can use text commands without it.
4. In **Settings → Providers**, choose a signed-in CLI or add an API key. Named accounts keep separate CLI directories, models, and reasoning efforts.

Speech recognition runs locally. Model-based commands send the transcript, relevant screen context, and requested screenshots to the selected provider — only use the app with content you are comfortable sharing. The installer is unsigned.

Settings and traces live in `%APPDATA%\AgentOS-Computer`. To uninstall, exit the app and remove the installation folder and Start menu shortcut; settings and voice files remain separate.

## Controls and observability

- **Alt+Shift+Space** toggles listening (configurable in **Settings → Controls**). Right-click the tray icon to bring the app forward.
- The notch distinguishes **Thinking**, **Acting**, **Reading**, **Watching**, and **Verifying**, with a short action title and local reply timestamps. **Esc** or the stop button cancels a run.
- The click-through cursor follows drags and strokes and labels shortcuts, scrolling, and launches. Rendering runs on its own thread so input never waits for an animation.
- Try *"Show me where Report.pdf is"* or *"Where is 'payment due' written?"* to highlight a matching visible control or line of text.
- The companion timeline lets you inspect the full trace, copy individual steps, or export a run as Markdown or JSON.
- **Settings → Updates** checks public GitHub releases at launch and every six hours, verifying the asset's GitHub SHA-256 digest before applying it.

## Command line

The same executable provides headless CLI commands for automation and diagnostics:

```powershell
# Run a live Windows task and print the full trace
.\target\release\agentos.exe run "Open Calculator and compute 57 * 8" --model gemini-helium --effort low

# Simulate a mid-flight voice steering update
.\target\release\agentos.exe run "open youtube and" `
  --steer-after "find a Rust tutorial" --steer-delay-ms 1200 `
  --model gemini-helium --effort low

# Inspect the foreground window's UIA DOM and token count
.\target\release\agentos.exe uia-dump

# Probe installed BYOS CLIs and available models
.\target\release\agentos.exe providers --discover

# Check local speech-to-text and microphone/VAD setup
.\target\release\agentos.exe test-stt
.\target\release\agentos.exe test-mic

# Run the built-in sandbox / live benchmark suite
.\target\release\agentos.exe test-suite --mode native

# Render headless PNGs of the companion UI
.\target\release\agentos.exe snap --out timeline.png --tab timeline
```

## Workspace crates

| Crate | Responsibility |
| --- | --- |
| `agent-os-core` | Shared types, persistent config (`%APPDATA%\AgentOS-Computer\config.json`), `SteeringHub`, structured `TraceStore` with Markdown/JSON export |
| `agent-os-uia` | Native Windows UI Automation DOM extraction, browser tab discovery and switching, Chromium/Electron accessibility wake-up, bounded pattern executor, live event watcher |
| `agent-os-cursor` | Win32 cursor overlay, native input, screen annotation, clipboard, app discovery, screenshots, visual change detection |
| `agent-os-providers` | Warm ACP / `codex app-server` / Claude `stream-json` / HTTP/2 BYOK sessions, BYOS CLI discovery, balanced-brace JSON decision parser |
| `agent-os-voice` | WASAPI capture via `cpal`, Silero VAD, Moonshine streaming transcription via `transcribe.dll`, incremental word steering |
| `agent-os-agent` | DOM-first computer-use agent loop, steering merger, recovery guardrails, out-of-process Win32 sandbox test target |
| `agent-os-app` | Dynamic Notch, system tray, global hotkey, companion observability UI, installer, updater, and CLI |

## Build from source

Requires the **MSVC Rust toolchain** (`rust-toolchain.toml`) and the **Windows SDK**.

```powershell
cargo build --locked --release --workspace

# Launch the notch, tray, and companion app
.\target\release\agentos.exe

# Run local tests without sending a desktop snapshot to a model
cargo test --locked --workspace
.\target\release\agentos.exe test-suite --mode native

# Overlay smoke test on an interactive desktop (no input injection)
cargo test --locked -p agent-os-cursor --test overlay -- --ignored
```

## Packaging and releases

Run `.\scripts\package.ps1` from the repository root to produce `target\release\Agent-OS-Setup.exe`. Running `agentos.exe` directly starts the portable build.

For a stable release, update the workspace version and `Cargo.lock`, push to `main`, and trigger the **Publish Agent OS for Windows** workflow (`workflow_dispatch`) from `main`. It tests the workspace, builds the installer, and creates a tagged GitHub release with `Agent-OS-Setup.exe`. The updater requires that exact asset name and GitHub's SHA-256 digest; an empty release list shows "No public release yet".

## License

MIT
