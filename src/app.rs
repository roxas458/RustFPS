use eframe::egui;
use egui_plot::{Line, Plot, PlotPoints};
use rustfps::{
    benchmark::{Benchmark, ResultSummary},
    capture::{Backend, Capture, Message},
    hardware::{HardwareMonitor, HardwareSample},
    hotkeys::{Hotkey, Hotkeys},
    metrics::FrameStats,
    processes::{self, GameProcess},
    settings::Settings,
};
use std::{
    path::Path,
    sync::mpsc::TryRecvError,
    time::{Duration, Instant},
};
use sysinfo::System;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Page {
    Live,
    Benchmark,
    Hardware,
    Overlay,
}

pub struct RustFpsApp {
    system: System,
    processes: Vec<GameProcess>,
    selected_pid: Option<u32>,
    target: Option<GameProcess>,
    capture: Option<Capture>,
    stats: FrameStats,
    stats_backend: Backend,
    dropped: u64,
    last_sample: Option<Instant>,
    status: String,
    notice: String,
    last_scan: Instant,
    settings: Settings,
    saved: Settings,
    last_settings_change: Instant,
    frametime_plot: bool,
    hardware: Option<HardwareMonitor>,
    hardware_sample: HardwareSample,
    hotkeys: Option<Hotkeys>,
    benchmark: Option<Benchmark>,
    summary: Option<ResultSummary>,
    filter: String,
    page: Page,
    applied_dark: Option<bool>,
    last_settings_fingerprint: u64,
}
impl Default for RustFpsApp {
    fn default() -> Self {
        let mut system = System::new();
        let processes = processes::enumerate(&mut system);
        let (settings, mut notice) = match Settings::load() {
            Ok(s) => (s, String::new()),
            Err(e) => (Settings::default(), format!("Settings load failed: {e}")),
        };
        let last_settings_fingerprint = settings.fingerprint();
        let hotkeys = match Hotkeys::start(settings.overlay_key, settings.benchmark_key) {
            Ok(h) => Some(h),
            Err(e) => {
                notice = e;
                None
            }
        };
        let hardware = HardwareMonitor::start().ok();
        Self {
            system,
            processes,
            selected_pid: None,
            target: None,
            capture: None,
            stats: FrameStats::new(2048),
            stats_backend: settings.backend,
            dropped: 0,
            last_sample: None,
            status: "Select a running game or application".into(),
            notice,
            last_scan: Instant::now(),
            saved: settings.clone(),
            settings,
            last_settings_change: Instant::now(),
            frametime_plot: false,
            hardware,
            hardware_sample: HardwareSample::default(),
            hotkeys,
            benchmark: None,
            summary: None,
            filter: String::new(),
            page: Page::Live,
            applied_dark: None,
            last_settings_fingerprint,
        }
    }
}
impl RustFpsApp {
    fn start(&mut self) {
        self.scan();
        let Some(target) = self
            .processes
            .iter()
            .find(|p| Some(p.pid) == self.selected_pid)
            .cloned()
        else {
            self.status = "Choose a running process first".into();
            return;
        };
        match Capture::start(
            self.settings.backend,
            Path::new(&self.settings.presentmon),
            target.pid,
        ) {
            Ok(c) => {
                self.capture = Some(c);
                self.status = format!(
                    "Waiting for {} observations from {} (PID {})",
                    self.settings.backend.metric(),
                    target.name,
                    target.pid
                );
                self.target = Some(target);
                self.stats = FrameStats::new(2048);
                self.stats_backend = self.settings.backend;
                self.last_sample = None;
                self.dropped = 0;
                self.summary = None;
            }
            Err(e) => self.status = e,
        }
    }
    fn stop(&mut self, reason: &str) {
        self.finish_benchmark(false, reason);
        self.capture = None;
        self.target = None;
        self.last_sample = None;
        self.status = reason.into();
    }
    fn scan(&mut self) {
        self.processes = processes::enumerate(&mut self.system);
        if self
            .selected_pid
            .is_some_and(|pid| !self.processes.iter().any(|process| process.pid == pid))
        {
            self.selected_pid = None;
        }
        self.last_scan = Instant::now();
    }
    fn start_benchmark(&mut self) {
        let Some(target) = &self.target else {
            self.notice = "Start monitoring before a benchmark".into();
            return;
        };
        let path = Path::new(&self.settings.benchmark_path);
        match Benchmark::start(
            path,
            Duration::from_secs(self.settings.benchmark_secs),
            self.settings.backend,
            target.pid,
        ) {
            Ok(b) => {
                self.summary = None;
                self.benchmark = Some(b);
                self.notice = "Benchmark recording".into();
            }
            Err(e) => self.notice = format!("Cannot create benchmark CSV: {e}"),
        }
    }
    fn finish_benchmark(&mut self, natural: bool, reason: &str) {
        if let Some(b) = self.benchmark.take() {
            match b.finish(natural, reason) {
                Ok(s) => {
                    self.notice = format!(
                        "Benchmark {}: {}",
                        if s.complete { "complete" } else { "partial" },
                        s.path
                    );
                    self.summary = Some(s);
                }
                Err(e) => self.notice = format!("Benchmark file flush failed: {e}"),
            }
        }
    }
    fn toggle_benchmark(&mut self) {
        if self.benchmark.is_some() {
            self.finish_benchmark(false, "Stopped by user");
        } else {
            self.start_benchmark();
        }
    }
    fn register_hotkeys(&mut self) {
        if self.settings.overlay_key == self.settings.benchmark_key {
            self.notice = "Select different hotkeys".into();
            return;
        }

        // Release the current pair before registration, then restore it if the
        // requested pair is unavailable. This avoids silently losing working shortcuts.
        let previous_keys = self.hotkeys.as_ref().map(Hotkeys::keys);
        self.hotkeys = None;

        match Hotkeys::start(self.settings.overlay_key, self.settings.benchmark_key) {
            Ok(hotkeys) => {
                self.hotkeys = Some(hotkeys);
                self.notice = "Global hotkeys registered".into();
            }
            Err(error) => {
                if let Some((overlay, benchmark)) = previous_keys {
                    match Hotkeys::start(overlay, benchmark) {
                        Ok(hotkeys) => {
                            self.hotkeys = Some(hotkeys);
                            self.settings.overlay_key = overlay;
                            self.settings.benchmark_key = benchmark;
                            self.notice = format!("{error}. Previous hotkeys restored.");
                        }
                        Err(restore_error) => {
                            self.notice = format!(
                                "{error}. Previous hotkeys could not be restored: {restore_error}"
                            );
                        }
                    }
                } else {
                    self.notice = error;
                }
            }
        }
    }
    fn poll(&mut self) {
        let mut hotkey_events = Vec::new();
        if let Some(h) = &self.hotkeys {
            hotkey_events.extend(h.events.try_iter());
        }
        for event in hotkey_events {
            match event {
                Hotkey::Overlay => self.settings.overlay = !self.settings.overlay,
                Hotkey::Benchmark => self.toggle_benchmark(),
                Hotkey::Error(e) => self.notice = e,
            }
        }
        if let Some(h) = &self.hardware {
            for sample in h.samples.try_iter() {
                self.hardware_sample = sample;
            }
        }
        let mut ended = false;
        let mut error = None;
        let mut benchmark_error = None;
        if let Some(capture) = &self.capture {
            let drops = capture.dropped();
            if drops != self.dropped {
                self.dropped = drops;
                self.stats = FrameStats::new(2048);
                self.last_sample = None;
                if let Some(b) = &mut self.benchmark {
                    b.mark_gap();
                }
            }
            for _ in 0..8192 {
                match capture.receive() {
                    Ok(Message::Frame(sample)) => {
                        self.stats.push(sample);
                        self.last_sample = Some(Instant::now());
                        if let Some(b) = &mut self.benchmark {
                            if let Err(e) = b.record(sample) {
                                benchmark_error = Some(e.to_string());
                                break;
                            }
                        }
                    }
                    Ok(Message::Status(s)) => error = Some(s),
                    Ok(Message::Gap) => {
                        self.stats = FrameStats::new(2048);
                        self.last_sample = None;
                        if let Some(b) = &mut self.benchmark {
                            b.mark_gap();
                        }
                    }
                    Ok(Message::Exit) | Err(TryRecvError::Disconnected) => {
                        ended = true;
                        break;
                    }
                    Err(TryRecvError::Empty) => break,
                }
            }
            let drops = capture.dropped();
            if drops != self.dropped {
                self.dropped = drops;
                self.stats = FrameStats::new(2048);
                self.last_sample = None;
                if let Some(b) = &mut self.benchmark {
                    b.mark_gap();
                }
            }
        }
        if let Some(e) = benchmark_error {
            self.finish_benchmark(false, "Write error");
            self.notice = format!("Benchmark write failed: {e}");
        }
        if ended {
            self.stop(error.as_deref().unwrap_or("Capture ended"));
        } else if let Some(e) = error {
            self.status = e;
        } else if let Some(target) = &self.target {
            if self.fresh() {
                self.status = format!(
                    "Capturing {} — {} ({})",
                    self.settings.backend.metric(),
                    target.name,
                    target.pid
                );
            } else {
                self.status = format!(
                    "Waiting for valid {} observations — {}",
                    self.settings.backend.metric(),
                    target.name
                );
            }
        }
        if self.benchmark.as_ref().is_some_and(|b| b.done()) {
            self.finish_benchmark(true, "Benchmark time or safety limit reached");
        }
        if self.last_scan.elapsed() >= Duration::from_secs(3) {
            self.scan();
            if let Some(target) = &self.target {
                if !self.processes.iter().any(|p| {
                    p.pid == target.pid && p.started_at == target.started_at && p.exe == target.exe
                }) {
                    self.stop("Target process ended or PID was reused");
                }
            }
        }
    }
    fn fresh(&self) -> bool {
        self.capture.is_some()
            && self
                .last_sample
                .is_some_and(|t| t.elapsed() < Duration::from_secs(3))
    }
    fn save_settings(&mut self) {
        match self.settings.save() {
            Ok(()) => {
                self.saved = self.settings.clone();
            }
            Err(e) => {
                self.notice = format!("Settings save failed: {e}");
                self.last_settings_change = Instant::now();
            }
        }
    }
    fn export_recent(&mut self) {
        let result = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&self.settings.export_path)
            .and_then(|f| self.stats.export_csv(f));
        self.notice = match result {
            Ok(()) => format!("Exported recent window to {}", self.settings.export_path),
            Err(e) => format!("Export failed: {e}"),
        };
    }
    fn top(&mut self, ui: &mut egui::Ui) {
        egui::Frame::group(ui.style())
            .inner_margin(12.0)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.heading(
                            egui::RichText::new(format!("RustFPS {}", env!("CARGO_PKG_VERSION")))
                                .size(25.0)
                                .strong(),
                        );
                        ui.label(egui::RichText::new("FRAME & SYSTEM MONITOR").weak().small());
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.checkbox(&mut self.settings.dark, "Dark theme");
                        let (label, color) = if self.capture.is_none() {
                            ("IDLE", egui::Color32::GRAY)
                        } else if self.fresh() {
                            ("LIVE", egui::Color32::from_rgb(70, 190, 135))
                        } else {
                            ("WAITING", egui::Color32::from_rgb(225, 165, 70))
                        };
                        ui.colored_label(color, egui::RichText::new(label).strong());
                    });
                });

                ui.separator();
                ui.add_enabled_ui(self.capture.is_none(), |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label("TARGET");
                        ui.add(
                            egui::TextEdit::singleline(&mut self.filter)
                                .hint_text("Filter processes")
                                .desired_width(170.0),
                        );
                        let selected = self
                            .processes
                            .iter()
                            .find(|p| Some(p.pid) == self.selected_pid)
                            .map(|p| format!("{} · PID {}", p.name, p.pid))
                            .unwrap_or_else(|| "Choose a running process".into());
                        egui::ComboBox::from_id_salt("target")
                            .selected_text(selected)
                            .width(280.0)
                            .show_ui(ui, |ui| {
                                let filter = self.filter.to_ascii_lowercase();
                                for process in &self.processes {
                                    if process.name.to_ascii_lowercase().contains(&filter)
                                        || process.pid.to_string().contains(&filter)
                                        || process
                                            .exe
                                            .to_string_lossy()
                                            .to_ascii_lowercase()
                                            .contains(&filter)
                                    {
                                        ui.selectable_value(
                                            &mut self.selected_pid,
                                            Some(process.pid),
                                            format!("{} ({})", process.name, process.pid),
                                        );
                                    }
                                }
                            });
                        if ui.button("↻ Refresh").clicked() {
                            self.scan();
                        }
                    });
                    ui.horizontal_wrapped(|ui| {
                        ui.label("CAPTURE");
                        egui::ComboBox::from_id_salt("backend")
                            .selected_text(self.settings.backend.label())
                            .width(320.0)
                            .show_ui(ui, |ui| {
                                for backend in Backend::ALL {
                                    ui.selectable_value(
                                        &mut self.settings.backend,
                                        backend,
                                        backend.label(),
                                    );
                                }
                            });
                        if self.settings.backend == Backend::PresentMon {
                            ui.label("PresentMon.exe");
                            ui.text_edit_singleline(&mut self.settings.presentmon);
                        }
                    });
                });

                ui.horizontal_wrapped(|ui| {
                    if self.capture.is_none() {
                        let start = egui::Button::new("▶ Start monitoring")
                            .fill(egui::Color32::from_rgb(47, 145, 112));
                        if ui.add_enabled(self.selected_pid.is_some(), start).clicked() {
                            self.start();
                        }
                    } else if ui
                        .add(
                            egui::Button::new("■ Stop monitoring")
                                .fill(egui::Color32::from_rgb(170, 70, 70)),
                        )
                        .clicked()
                    {
                        self.stop("Stopped");
                    }
                    ui.checkbox(&mut self.settings.overlay, "FPS overlay");
                    ui.label("UI refresh");
                    ui.add(
                        egui::Slider::new(&mut self.settings.refresh_ms, 100..=1000)
                            .suffix(" ms")
                            .clamping(egui::SliderClamping::Always),
                    );
                });

                ui.label(egui::RichText::new(&self.status).weak());
                if self.dropped > 0 {
                    ui.colored_label(
                        egui::Color32::from_rgb(230, 160, 65),
                        format!(
                            "{} capture loss/overflow notifications; benchmark may be incomplete",
                            self.dropped
                        ),
                    );
                }
                if !self.notice.is_empty() {
                    ui.label(
                        egui::RichText::new(&self.notice)
                            .color(egui::Color32::from_rgb(225, 170, 85)),
                    );
                }
            });
    }
    fn navigation(&mut self, ui: &mut egui::Ui) {
        egui::Frame::group(ui.style())
            .inner_margin(6.0)
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    for (page, label) in [
                        (Page::Live, "LIVE MONITOR"),
                        (Page::Benchmark, "BENCHMARK"),
                        (Page::Hardware, "HARDWARE"),
                        (Page::Overlay, "OVERLAY & SETTINGS"),
                    ] {
                        if ui
                            .selectable_label(
                                self.page == page,
                                egui::RichText::new(label).strong(),
                            )
                            .clicked()
                        {
                            self.page = page;
                        }
                    }
                });
            });
    }

    fn measurements(&mut self, ui: &mut egui::Ui) {
        let metric_backend = if self.stats.is_empty() {
            self.settings.backend
        } else {
            self.stats_backend
        };
        ui.heading(metric_backend.metric());
        let current = if self.fresh() {
            self.stats.latest_fps()
        } else {
            None
        };
        ui.columns(4, |cols| {
            for (col, (label, value)) in cols.iter_mut().zip([
                ("Current", current),
                ("Average", self.stats.average_fps()),
                ("Minimum", self.stats.min_fps()),
                ("Maximum", self.stats.max_fps()),
            ]) {
                egui::Frame::group(col.style())
                    .inner_margin(10.0)
                    .show(col, |ui| {
                        ui.label(egui::RichText::new(label).weak());
                        ui.heading(egui::RichText::new(fmt(value)).size(25.0).strong());
                    });
            }
        });
        ui.horizontal(|ui| {
            ui.label(format!(
                "Frametime: {} ms",
                if self.fresh() {
                    fmt(self.stats.latest_frametime())
                } else {
                    "—".into()
                }
            ));
            ui.label(format!("1% low: {}", fmt(self.stats.low_fps(0.01))));
            ui.label(format!("0.1% low: {}", fmt(self.stats.low_fps(0.001))));
            ui.checkbox(&mut self.frametime_plot, "Frametime graph");
        });
        let points: PlotPoints = if self.frametime_plot {
            self.stats
                .frametimes()
                .enumerate()
                .map(|(i, ms)| [i as f64, ms])
                .collect()
        } else {
            self.stats
                .recent()
                .enumerate()
                .map(|(i, fps)| [i as f64, fps])
                .collect()
        };
        let graph = if self.frametime_plot {
            "frametime (ms)"
        } else {
            "FPS"
        };
        ui.label(format!(
            "{graph} · {} recent intervals (max 2048)",
            self.stats.len()
        ));
        if self.stats.is_empty() {
            ui.small("No frame intervals yet. Start a game and wait for the selected capture backend to report valid observations.");
        }
        Plot::new(if self.frametime_plot {
            "frametime"
        } else {
            "fps"
        })
        .height(205.0)
        .include_y(0.0)
        .allow_drag(false)
        .allow_zoom(false)
        .show(ui, |plot| {
            plot.line(Line::new(points).color(egui::Color32::from_rgb(81, 187, 154)));
        });
        ui.small(match metric_backend{Backend::NativeApplication=>"Successful DXGI/D3D9 Present calls, not displayed frames. First successful swapchain only; restart to reselect.",Backend::NativeFlip=>"Experimental hardware MMIO/vsync flip subset; composed, MPO and unsupported graphics paths are not counted.",Backend::PresentMon=>"External reference display-change intervals; first observed swapchain only."});
    }
    fn hardware(&self, ui: &mut egui::Ui) {
        ui.heading("Hardware · system-wide");
        let h = &self.hardware_sample;
        ui.columns(4, |cols| {
            let ram = if h.ram_total > 0 {
                format!(
                    "{:.1} / {:.1} GiB",
                    h.ram_used as f64 / 1073741824.0,
                    h.ram_total as f64 / 1073741824.0
                )
            } else {
                "—".into()
            };
            let vram = h
                .dedicated_gpu_bytes
                .map(|v| format!("{:.2} GiB", v / 1073741824.0))
                .unwrap_or_else(|| "—".into());
            for (col, (label, value)) in cols.iter_mut().zip([
                ("CPU", percent(h.cpu.map(f64::from))),
                ("RAM", ram),
                ("GPU (busiest engine)", percent(h.gpu_busiest_engine)),
                ("Dedicated GPU memory", vram),
            ]) {
                egui::Frame::group(col.style())
                    .inner_margin(10.0)
                    .show(col, |ui| {
                        ui.label(egui::RichText::new(label).weak());
                        ui.heading(egui::RichText::new(value).size(21.0).strong());
                    });
            }
        });
        ui.small(
            "GPU values use Windows performance counters; unavailable counters are shown as —.",
        );
    }
    fn benchmark_ui(&mut self, ui: &mut egui::Ui) {
        ui.heading("Benchmark");
        ui.add_enabled_ui(self.benchmark.is_none(), |ui| {
            ui.horizontal(|ui| {
                ui.label("Duration");
                ui.add(egui::Slider::new(&mut self.settings.benchmark_secs, 5..=600).suffix(" s"));
            });
            ui.horizontal(|ui| {
                ui.label("CSV file");
                ui.text_edit_singleline(&mut self.settings.benchmark_path);
            });
        });
        if let Some(b) = &self.benchmark {
            ui.add(egui::ProgressBar::new(b.progress()).show_percentage());
            if ui.button("Stop benchmark").clicked() {
                self.finish_benchmark(false, "Stopped by user");
            }
        } else if ui
            .add_enabled(
                self.capture.is_some(),
                egui::Button::new("Start timed benchmark"),
            )
            .clicked()
        {
            self.start_benchmark();
        }
        if let Some(s) = &self.summary {
            ui.label(format!(
                "{} · {} samples · {:.1} s · {}",
                if s.complete { "Complete" } else { "Partial" },
                s.count,
                s.elapsed.as_secs_f64(),
                s.reason
            ));
            ui.label(format!(
                "Average {} | Min {} | Max {} | 1% low {} | 0.1% low {}",
                fmt(s.average),
                fmt(s.min),
                fmt(s.max),
                fmt(s.low1),
                fmt(s.low01)
            ));
        }
        ui.horizontal(|ui| {
            ui.label("Recent CSV");
            ui.text_edit_singleline(&mut self.settings.export_path);
            if ui
                .add_enabled(!self.stats.is_empty(), egui::Button::new("Export recent"))
                .clicked()
            {
                self.export_recent();
            }
        });
        ui.small("CSV files use create-new protection. Benchmark stores all accepted samples up to 1,000,000; elapsed time is receipt time.");
    }
    fn overlay_settings(&mut self, ui: &mut egui::Ui) {
        ui.heading("Overlay & shortcuts");
        ui.horizontal(|ui| {
            ui.label("Position (desktop points)");
            ui.add(
                egui::DragValue::new(&mut self.settings.overlay_x)
                    .range(-10000.0..=10000.0)
                    .prefix("X "),
            );
            ui.add(
                egui::DragValue::new(&mut self.settings.overlay_y)
                    .range(-10000.0..=10000.0)
                    .prefix("Y "),
            );
            if ui.button("Reset position").clicked() {
                self.settings.overlay_x = 24.0;
                self.settings.overlay_y = 24.0;
            }
        });
        ui.horizontal(|ui| {
            ui.add(
                egui::Slider::new(&mut self.settings.overlay_font, 14.0..=48.0).text("Font size"),
            );
            ui.color_edit_button_srgb(&mut self.settings.overlay_rgb);
        });
        ui.horizontal(|ui| {
            ui.add(
                egui::Slider::new(&mut self.settings.overlay_opacity, 80..=245)
                    .text("Background opacity"),
            );
            ui.checkbox(&mut self.settings.overlay_show_stats, "Show details");
        });
        ui.horizontal(|ui| {
            ui.label("Ctrl+Shift+F");
            ui.label("F");
            ui.add(egui::DragValue::new(&mut self.settings.overlay_key).range(1..=11));
            ui.label("Overlay");
            ui.separator();
            ui.label("Ctrl+Shift+F");
            ui.label("F");
            ui.add(egui::DragValue::new(&mut self.settings.benchmark_key).range(1..=11));
            ui.label("Benchmark");
            if ui.button("Apply hotkeys").clicked() {
                self.register_hotkeys();
            }
        });
        ui.small("Click-through desktop overlay for windowed/borderless applications. Exclusive fullscreen is not supported. Settings are saved automatically.");
        if ui.button("Save settings now").clicked() {
            self.save_settings();
        }
    }
}
impl eframe::App for RustFpsApp {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        self.poll();

        // Style and visual meshes are rebuilt only when the theme actually changes.
        if self.applied_dark != Some(self.settings.dark) {
            let mut visuals = if self.settings.dark {
                egui::Visuals::dark()
            } else {
                egui::Visuals::light()
            };
            visuals.selection.bg_fill = egui::Color32::from_rgb(55, 155, 125);
            visuals.hyperlink_color = egui::Color32::from_rgb(85, 180, 155);
            ctx.set_visuals(visuals);

            let mut style = (*ctx.style()).clone();
            style.spacing.item_spacing = egui::vec2(10.0, 10.0);
            style.spacing.button_padding = egui::vec2(12.0, 7.0);
            ctx.set_style(style);
            self.applied_dark = Some(self.settings.dark);
        }

        egui::CentralPanel::default().show(ctx, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                self.top(ui);
                self.navigation(ui);
                ui.add_space(4.0);
                match self.page {
                    Page::Live => {
                        egui::Frame::group(ui.style())
                            .inner_margin(14.0)
                            .show(ui, |ui| self.measurements(ui));
                    }
                    Page::Benchmark => {
                        egui::Frame::group(ui.style())
                            .inner_margin(14.0)
                            .show(ui, |ui| self.benchmark_ui(ui));
                    }
                    Page::Hardware => {
                        egui::Frame::group(ui.style())
                            .inner_margin(14.0)
                            .show(ui, |ui| {
                                self.hardware(ui);
                                ui.separator();
                                ui.label("System-wide readings. CPU and memory refresh every two seconds; GPU counters are supplied by Windows PDH when available.");
                                ui.label("Per-process GPU utilization and temperatures need vendor-specific telemetry providers. Unsupported counters stay blank rather than being estimated.");
                            });
                    }
                    Page::Overlay => {
                        egui::Frame::group(ui.style())
                            .inner_margin(14.0)
                            .show(ui, |ui| self.overlay_settings(ui));
                    }
                }
            });
        });

        let fresh = self.fresh();
        let overlay_backend = if self.capture.is_some() || !self.stats.is_empty() {
            self.stats_backend
        } else {
            self.settings.backend
        };
        let overlay_data = crate::overlay::OverlayData {
            fps: if fresh { self.stats.latest_fps() } else { None },
            average_fps: if fresh {
                self.stats.average_fps()
            } else {
                None
            },
            frametime_ms: if fresh {
                self.stats.latest_frametime()
            } else {
                None
            },
            minimum_fps: if fresh { self.stats.min_fps() } else { None },
            metric: overlay_backend.metric(),
            state: if self.capture.is_none() {
                "IDLE"
            } else if fresh {
                "LIVE"
            } else {
                "WAITING"
            },
        };
        crate::overlay::show(ctx, &self.settings, &overlay_data);

        // Hash primitive/string values instead of allocating Settings::clone() every UI tick.
        let fingerprint = self.settings.fingerprint();
        if fingerprint != self.last_settings_fingerprint {
            self.last_settings_fingerprint = fingerprint;
            self.last_settings_change = Instant::now();
        }
        if self.saved != self.settings
            && self.last_settings_change.elapsed() >= Duration::from_secs(1)
        {
            self.save_settings();
        }

        // The overlay is smooth while active; idle monitoring backs off to reduce wakeups.
        let repaint = if self.capture.is_some() && self.settings.overlay {
            Duration::from_millis(33)
        } else if self.capture.is_some() {
            Duration::from_millis(self.settings.refresh_ms.clamp(100, 1000))
        } else {
            Duration::from_millis(500)
        };
        ctx.request_repaint_after(repaint);
    }

    fn clear_color(&self, visuals: &egui::Visuals) -> [f32; 4] {
        if self.settings.dark {
            [0.025, 0.035, 0.05, 1.0]
        } else {
            let color = visuals.panel_fill;
            [
                f32::from(color.r()) / 255.0,
                f32::from(color.g()) / 255.0,
                f32::from(color.b()) / 255.0,
                1.0,
            ]
        }
    }
}
impl Drop for RustFpsApp {
    fn drop(&mut self) {
        self.finish_benchmark(false, "Application closed");
        if self.saved != self.settings {
            let _ = self.settings.save();
        }
    }
}
fn fmt(v: Option<f64>) -> String {
    v.map(|v| format!("{v:.1}")).unwrap_or_else(|| "—".into())
}
fn percent(v: Option<f64>) -> String {
    v.map(|v| format!("{v:.0}%")).unwrap_or_else(|| "—".into())
}
