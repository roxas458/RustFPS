#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use eframe::egui;
use egui_plot::{Line, Plot, PlotPoints};
use rustfps::metrics::FrameStats;
use rustfps::presentmon::{Monitor, MonitorMessage};
use rustfps::processes::{self, GameProcess};
use std::path::PathBuf;
use std::time::{Duration, Instant};
use sysinfo::System;

struct RustFpsApp {
    system: System,
    processes: Vec<GameProcess>,
    selected_pid: Option<u32>,
    executable: String,
    monitor: Option<Monitor>,
    stats: FrameStats,
    status: String,
    refresh_ms: u64,
    last_process_scan: Instant,
    dark: bool,
    frametime_plot: bool,
    export_path: String,
}

impl Default for RustFpsApp {
    fn default() -> Self {
        let mut system = System::new();
        let processes = processes::enumerate(&mut system);
        let executable = std::env::current_exe()
            .ok()
            .and_then(|p| {
                p.parent()
                    .map(|folder| folder.join("PresentMon.exe").to_string_lossy().to_string())
            })
            .unwrap_or_else(|| "PresentMon.exe".into());
        Self {
            system,
            processes,
            selected_pid: None,
            executable,
            monitor: None,
            stats: FrameStats::new(2048),
            status: "Idle — select a process".into(),
            refresh_ms: 250,
            last_process_scan: Instant::now(),
            dark: true,
            frametime_plot: false,
            export_path: "rustfps-benchmark.csv".into(),
        }
    }
}

impl RustFpsApp {
    fn start(&mut self) {
        let Some(pid) = self.selected_pid else {
            self.status = "Choose a process first".into();
            return;
        };
        self.stats = FrameStats::new(2048);
        match Monitor::start(&PathBuf::from(&self.executable), pid) {
            Ok(monitor) => {
                self.monitor = Some(monitor);
                self.status = format!("Collecting ETW for PID {pid}");
            }
            Err(error) => self.status = error,
        }
    }
    fn stop(&mut self) {
        self.monitor = None; // Drop stops and reaps PresentMon.
        self.status = "Stopped".into();
    }
}

impl eframe::App for RustFpsApp {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        ctx.set_visuals(if self.dark {
            egui::Visuals::dark()
        } else {
            egui::Visuals::light()
        });
        let mut finished = false;
        if let Some(monitor) = &mut self.monitor {
            for _ in 0..4096 {
                match monitor.messages.try_recv() {
                    Ok(MonitorMessage::Frame(sample)) => self.stats.push(sample),
                    Ok(MonitorMessage::Status(msg)) => self.status = msg,
                    Ok(MonitorMessage::Exit) => {
                        finished = true;
                        break;
                    }
                    Err(_) => break,
                }
            }
            if monitor.has_exited() {
                finished = true;
            }
        }
        if finished {
            self.monitor = None;
            if self.status.starts_with("Collecting ETW") {
                self.status = "Capture ended".into();
            }
        }
        if self.last_process_scan.elapsed() >= Duration::from_secs(3) {
            self.processes = processes::enumerate(&mut self.system);
            self.last_process_scan = Instant::now();
        }

        egui::CentralPanel::default().show(ctx, |ui| {
            ui.heading("RustFPS 0.1.0");
            ui.label("Display FPS • real Windows ETW via Intel PresentMon");
            ui.separator();
            ui.horizontal(|ui| {
                ui.label("Target");
                let selected = self.processes.iter().find(|p| Some(p.pid) == self.selected_pid)
                    .map(|p| format!("{} ({})", p.name, p.pid))
                    .unwrap_or_else(|| "Select a running executable".into());
                egui::ComboBox::from_id_salt("pid").selected_text(selected)
                    .width(330.0).show_ui(ui, |ui| {
                        for p in &self.processes {
                            ui.selectable_value(&mut self.selected_pid, Some(p.pid),
                                format!("{} ({})", p.name, p.pid));
                        }
                    });
                if ui.button("Refresh").clicked() {
                    self.processes = processes::enumerate(&mut self.system);
                }
            });
            ui.horizontal(|ui| {
                ui.label("PresentMon.exe");
                ui.text_edit_singleline(&mut self.executable);
            });
            ui.horizontal(|ui| {
                if self.monitor.is_none() {
                    if ui.button("▶ Start").clicked() { self.start(); }
                } else if ui.button("■ Stop").clicked() { self.stop(); }
                ui.label("Refresh");
                ui.add(egui::Slider::new(&mut self.refresh_ms, 50..=1000).suffix(" ms"));
                ui.checkbox(&mut self.dark, "Dark theme");
            });
            ui.label(&self.status);
            ui.separator();
            ui.columns(4, |cols| {
                let metrics = [
                    ("FPS", self.stats.latest_fps()),
                    ("Average FPS", self.stats.average_fps()),
                    ("Minimum FPS", self.stats.min_fps()),
                    ("Maximum FPS", self.stats.max_fps()),
                ];
                for (col, (name, value)) in cols.iter_mut().zip(metrics) {
                    col.label(name);
                    col.heading(value.map(|v| format!("{v:.1}")).unwrap_or_else(|| "—".into()));
                }
            });
            ui.horizontal(|ui| {
                for (label, fraction) in [("1% low", 0.01), ("0.1% low", 0.001)] {
                    ui.label(format!("{label}: {}", self.stats.low_fps(fraction)
                        .map(|v| format!("{v:.1} FPS")).unwrap_or_else(|| "—".into())));
                }
                ui.checkbox(&mut self.frametime_plot, "Frametime graph");
            });
            ui.horizontal(|ui| {
                ui.text_edit_singleline(&mut self.export_path);
                if ui.add_enabled(!self.stats.is_empty(), egui::Button::new("Export CSV")).clicked() {
                    let result = std::fs::OpenOptions::new().write(true).create_new(true)
                        .open(&self.export_path).and_then(|file| self.stats.export_csv(file));
                    self.status = match result {
                        Ok(()) => format!("Exported {}", self.export_path),
                        Err(error) => format!("Export failed: {error}"),
                    };
                }
            });
            ui.label(format!("Frametime: {}",
                self.stats.latest_frametime().map(|v| format!("{v:.2} ms")).unwrap_or_else(|| "—".into())));
            ui.label(format!("Valid display intervals: {} (rolling 2048)", self.stats.len()));
            let points: PlotPoints = if self.frametime_plot {
                self.stats.frametimes().enumerate().map(|(i, ms)| [i as f64, ms]).collect()
            } else {
                self.stats.recent().enumerate().map(|(i, fps)| [i as f64, fps]).collect()
            };
            ui.label(if self.frametime_plot { "Frametime (ms)" } else { "FPS" });
            Plot::new("fps_plot").height(260.0).include_y(0.0)
                .allow_drag(false).allow_zoom(false).show(ui, |plot| {
                    plot.line(Line::new(points));
                });
            ui.small("Values are unavailable until valid display-change ETW observations arrive. No synthetic data.");
            ui.small("A running process is not necessarily a game. Results depend on PresentMon/Windows ETW support.");
        });
        ctx.request_repaint_after(Duration::from_millis(self.refresh_ms));
    }
}

fn main() -> eframe::Result {
    eframe::run_native(
        "RustFPS",
        eframe::NativeOptions::default(),
        Box::new(|_| Ok(Box::<RustFpsApp>::default())),
    )
}
