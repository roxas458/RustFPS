# 0.2.0 validation matrix

## Scope

Native runtime ETW supports public DXGI and D3D9 Present start/stop events with a successful result, using raw QPC timestamps and TDH field decoding. Native direct-flip is experimental and accepts only a matching runtime present, a hardware MMIO flip, a present queue submission with an unambiguous sequence, and a matching immediate flip or VSync fence. It is not a general display-frame correlator; unsupported paths may produce no observations. DWM composition, Win32k tokens, MPO, cross-thread GPU submissions and all other graphics API paths require additional implementation and real trace fixtures. Never compare application Present FPS to display-change FPS as if they were equivalent.

Manifest references (MIT, © Intel Corporation and contributors):
- [DXGI](https://github.com/GameTechDev/PresentMon/blob/main/PresentData/ETW/Microsoft_Windows_DXGI.h)
- [D3D9](https://github.com/GameTechDev/PresentMon/blob/main/PresentData/ETW/Microsoft_Windows_D3D9.h)
- [DxgKrnl](https://github.com/GameTechDev/PresentMon/blob/main/PresentData/ETW/Microsoft_Windows_DxgKrnl.h)
- [Trace consumer reference](https://github.com/GameTechDev/PresentMon/blob/main/PresentData/PresentMonTraceConsumer.cpp)

The Rust implementation uses public Windows TDH/ETW APIs and is an independent, narrower implementation. The event IDs, GUIDs and field names listed above come from the public provider schemas.

## Automated checks

- Start/stop correlation: missing or failed stop, test presents, process isolation, swapchain isolation.
- Direct flip: require both successful Present and a matching screen event; screen before stop; duplicate screen; conflicting sequence.
- QPC conversion, invalid intervals, rolling statistics, CSV quoting and benchmark output.
- Settings round-trip, input bounds, distinct hotkeys, persisted overlay opacity/details and settings fingerprint stability.
- Windows x64 build and unit/integration tests in GitHub Actions.

## Manual/runtime checks (not executed by CI)

1. On Windows 10 and Windows 11, first run without PresentMon.exe. Start/stop native ETW repeatedly; verify no abandoned `RustFPS-*` sessions with Windows ETW administration tools. Verify actionable errors on permission denial and target termination.
2. Use a known DXGI test game with fixed presentation rate and VSync off/on. Run a reference capture of application-present metrics; compare same swapchain and observation window. Repeat with D3D9, DX11, DX12, Vulkan, OpenGL, 32-bit process, multi-swapchain and multi-monitor.
3. For direct-flip mode compare only known hardware MMIO/vsync direct-flip traces, matching sample-by-sample QPC timestamps against the reference display events. Record unsupported cases instead of claiming universal compatibility. Do not equate missing events with zero FPS.
4. Test fullscreen, windowed, borderless, monitor changes, minimized application, alt-tab, occlusion and dropped frames. Confirm overlay is click-through, does not take focus, and is hidden when toggled off. Exclusive fullscreen is outside scope.
5. Test custom global hotkey conflicts and restart persistence, verify the hotkey worker blocks on GetMessageW while idle, timed 5/60/600-second benchmarks, CSV row counts, low FPS calculations, loss/partial flags, invalid paths and no overwrite.
6. Compare CPU/RAM/GPU/VRAM with Windows Task Manager (GPU busiest-engine metric and adapter dedicated usage), allowing timing differences. Measure RustFPS CPU time and memory use with and without overlay; verify the UI theme is not rebuilt each repaint, overlay refresh is smooth only while active, idle repaint backs off, then test high-FPS loads and event loss.

Record OS build, graphics API, driver, capture mode, reference version and trace availability for each result. Do not mark the native collector production-ready until real traces agree.
