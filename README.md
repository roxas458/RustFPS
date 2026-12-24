# RustFPS

RustFPS is a free, MIT-licensed Windows FPS monitoring GUI written in Rust.
Inspired by Fraps, but independently developed. **Version 0.1.0 is a development foundation, not a fully native ETW engine yet.**

## What works in the first milestone

- Native egui/eframe Windows GUI with a rolling FPS graph, light/dark theme and refresh interval.
- Enumerate running executable processes; manually select a target PID.
- Capture **real ETW-derived presented-frame observations** through an optional external Intel PresentMon command-line executable.
- Display instant FPS, time-weighted average FPS, min/max interval FPS and frametime.
- Bounded frame buffers; no game injection, hooking or synthetic FPS.
- Windows x64 GitHub Actions build and unit/integration tests.

## Important: PresentMon is currently a required external dependency

Download the official Intel PresentMon **standalone console** release from
https://github.com/GameTechDev/PresentMon/releases and put the matching
`PresentMon.exe` next to `rustfps.exe`, or type its full path into the GUI.
Not every PresentMon release artifact has the same executable name: use the
actual console binary supplied by the release, renamed to `PresentMon.exe`
if necessary. The RustFPS artifact **does not bundle PresentMon**.

The adapter launches the console app with
`--process_id <PID> --output_stdout --no_console_stats --v1_metrics --exclude_dropped --no_track_gpu --no_track_input`.
The parser reads the `MsBetweenDisplayChange` column, rather than counting
`Present()` calls. Missing, invalid and non-displayed observations are never
substituted with guessed FPS. This is **display-change FPS**, not necessarily
the rate at which the engine renders frames.

Some systems require elevated tracing permissions. Some games or graphics
paths may yield no usable events. An empty graph means *no valid observations*,
not 0 FPS. Do not circumvent anti-cheat restrictions.

## Build locally

Requires Windows 10/11, current Rust stable, and the MSVC C++ build tools:

```powershell
cargo fmt --all -- --check
cargo test --all-targets
cargo run --release
```

GitHub Actions uploads the Windows x64 executable as a workflow artifact.
No code injection or game DLL is used.

## Architecture and future work

- `src/processes.rs`: process discovery.
- `src/presentmon.rs`: isolated ETW-derived capture adapter.
- `src/metrics.rs`: bounded interval aggregation (independently tested).
- `src/main.rs`: Windows native interface, process selection and chart.

The planned native Rust ETW collector will require careful correlation of
DXGI/D3D9, DxgKrnl, DWM and Win32k events. Treating every ETW present
notification as a displayed frame produces incorrect FPS. RustFPS will not
claim full API support until measured and validated against reference traces.

## Attribution

The current adapter executes Intel PresentMon as an **external tool**. It does
not copy or distribute its code or binary. PresentMon is an MIT-licensed
open-source project © Intel Corporation and contributors:
https://github.com/GameTechDev/PresentMon (see its LICENSE.txt).
RustFPS is an independent project and is not affiliated with Intel.

## License

MIT; see [LICENSE](LICENSE).
