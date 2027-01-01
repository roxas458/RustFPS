# RustFPS 0.2.0

A free, MIT-licensed Windows 10/11 performance monitor written in Rust. Inspired by Fraps, but independently developed, with no game hooks, injected DLLs or kernel drivers.

## Capture modes

| Backend | What is measured | Requirements |
| --- | --- | --- |
| Native ETW (application) | Time between successful DXGI/D3D9 Present starts, paired with a successful stop | Windows ETW permission; no external executable |
| Native ETW (direct hardware flip) | Intervals between a narrow set of confirmed hardware flip/VSync observations correlated with successful runtime Present calls | Experimental; supported kernel events and ETW permission |
| PresentMon (reference) | Display-change intervals from Intel PresentMon's CLI | Separately installed PresentMon console executable |

**Default mode:** Native ETW direct-flip is selected by default because it counts confirmed display-path observations, not just application Present calls. It is still a conservative experimental subset. Unsupported paths show no value instead of a guessed FPS. Application Present FPS is not displayed FPS. The native direct-flip backend does not yet support DWM/Win32k composed paths, multi-plane overlays, all hardware queues, Vulkan or OpenGL in general. It intentionally reports no values on unsupported paths rather than extrapolating. Both native modes select the first accepted swapchain and do not aggregate simultaneous swapchains. Restart capture if the target recreates its swapchain. Neither native mode is validated against real game traces yet. Use the reference backend for display metrics until validation is complete.

## Usage

1. Start a game/application. Run `rustfps.exe` and choose its PID. Select a backend and click Start monitoring. If ETW access is denied, use an account with appropriate tracing permissions (e.g. administrator). Do not bypass anti-cheat restrictions.
2. The rolling graph displays the latest 2,048 accepted intervals, FPS, frametime, min/max, time-weighted average, and slowest 1% / 0.1% FPS (mean of the slowest intervals, inverted).
3. Enable the separate transparent, always-on-top, click-through desktop overlay. It shows a large FPS value plus frame time, average and minimum FPS. Configure desktop position, font size, color, background opacity and detail visibility. During capture the overlay refreshes at about 30 Hz; when idle RustFPS backs off to reduce wakeups. The overlay is intended for windowed/borderless games; exclusive fullscreen is not supported. An idle/unsupported stream is shown as `—` rather than as zero or stale FPS.
4. Configure Ctrl+Shift+F1–F11 shortcuts and click Apply hotkeys (defaults F8 for overlay and F9 for benchmark). Only these registered combinations are consumed. Settings persist under `%LOCALAPPDATA%/RustFPS/settings-v1.txt`. Existing schema-v1 settings are migrated once: the previous default Application Present mode becomes Display FPS, while an explicit schema-v2 backend selection is preserved.
5. Set a CSV filename and duration (5–600 seconds), then start a benchmark during monitoring. It records accepted intervals for the complete timed run, up to 1,000,000 samples, independently of the rolling graph. The first interval is discarded because it may start before the benchmark. Elapsed time in CSV is consumer receipt time, not the original ETW timestamp. A stopped, empty, lost-data or capacity-limited run is marked partial. A separate Export recent button saves the rolling window. Existing files are never overwritten.
6. System-wide hardware values are sampled once every two seconds: CPU, used/total RAM, busiest GPU engine utilization and dedicated GPU memory usage across reported adapters. GPU counters not available from Windows PDH are shown as `—`; no GPU utilization is fabricated.

### Optional reference backend

Download the official standalone console release from <https://github.com/GameTechDev/PresentMon/releases>. Provide its path in the GUI or place it beside RustFPS as `PresentMon.exe`. RustFPS does not bundle it. The adapter parses `MsBetweenDisplayChange`, `ProcessID` and `SwapChainAddress` from the v1 CSV output and selects one swapchain. This preserves the existing display measurement mode while native coverage evolves.

## Build and verification

Requires stable Rust and MSVC C++ build tools on Windows:

```powershell
cargo fmt --all -- --check
cargo test --all-targets --locked
cargo build --release --locked --target x86_64-pc-windows-msvc
```

GitHub Actions uploads `RustFPS-0.2.0-Windows-x64`. See [runtime validation checklist](docs/VALIDATION.md) for graphics coverage and comparison procedure. A successful CI compile does not prove measurement accuracy, overlay visibility or ETW access on a gaming PC.

## Architecture

- `native_etw.rs`: owned real-time Windows ETW session, provider filters, TDH property decoding, QPC and loss reporting.
- `correlation.rs`: bounded runtime start/stop and experimental present → queue → display correlation, PID and swapchain isolation.
- `capture.rs`, `presentmon.rs`: backend selection, bounded channels and reference capture adapter.
- `metrics.rs`, `benchmark.rs`: validated interval aggregation and full timed CSV capture.
- `hardware.rs`, `hotkeys.rs`, `settings.rs`: low-frequency hardware worker, blocking event-driven global shortcuts (no polling loop) and persisted overlay configuration.
- `app.rs`, `overlay.rs`: dashboard and separate non-injected overlay.

## Attribution

Microsoft Windows ETW provider manifest identifiers and event schema names are public API/data. The Intel PresentMon MIT-licensed project is used as a technical reference and optional external executable, not redistributed. See its [repository and license](https://github.com/GameTechDev/PresentMon). RustFPS is independent of Intel.

MIT — see [LICENSE](LICENSE).
