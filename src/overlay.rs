//! Lightweight, click-through desktop FPS overlay for windowed/borderless games.
use eframe::egui;
use rustfps::settings::Settings;

pub struct OverlayData<'a> {
    pub fps: Option<f64>,
    pub average_fps: Option<f64>,
    pub frametime_ms: Option<f64>,
    pub minimum_fps: Option<f64>,
    pub metric: &'a str,
    pub state: &'a str,
}

pub fn show(ctx: &egui::Context, settings: &Settings, data: &OverlayData<'_>) {
    let viewport_id = egui::ViewportId::from_hash_of("rustfps-overlay");
    if !settings.overlay {
        ctx.send_viewport_cmd_to(viewport_id, egui::ViewportCommand::Close);
        return;
    }

    let font = settings.overlay_font.clamp(14.0, 48.0);
    let color = egui::Color32::from_rgb(
        settings.overlay_rgb[0],
        settings.overlay_rgb[1],
        settings.overlay_rgb[2],
    );
    let width = font * 10.5 + 116.0;
    let height = if settings.overlay_show_stats {
        font * 3.25 + 94.0
    } else {
        font * 2.5 + 65.0
    };
    let builder = egui::ViewportBuilder::default()
        .with_title("RustFPS Overlay")
        .with_inner_size([width, height])
        .with_position([settings.overlay_x, settings.overlay_y])
        .with_decorations(false)
        .with_resizable(false)
        .with_transparent(true)
        .with_taskbar(false)
        .with_active(false)
        .with_window_level(egui::WindowLevel::AlwaysOnTop)
        .with_mouse_passthrough(true);

    ctx.show_viewport_immediate(viewport_id, builder, |ctx, class| {
        if class == egui::ViewportClass::Embedded {
            return;
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(egui::Color32::TRANSPARENT))
            .show(ctx, |ui| {
                let alpha = settings.overlay_opacity.clamp(80, 245);
                egui::Frame::NONE
                    .fill(egui::Color32::from_rgba_unmultiplied(12, 17, 24, alpha))
                    .inner_margin(13.0)
                    .corner_radius(12.0)
                    .stroke(egui::Stroke::new(
                        1.0_f32,
                        egui::Color32::from_rgba_unmultiplied(255, 255, 255, 52),
                    ))
                    .show(ui, |ui| {
                        ui.vertical(|ui| {
                            ui.horizontal(|ui| {
                                ui.label(
                                    egui::RichText::new("RUSTFPS")
                                        .size(10.0)
                                        .strong()
                                        .color(egui::Color32::from_rgb(170, 185, 198)),
                                );
                                ui.label(
                                    egui::RichText::new(data.state)
                                        .size(10.0)
                                        .strong()
                                        .color(if data.fps.is_some() {
                                            color
                                        } else {
                                            egui::Color32::from_rgb(232, 179, 95)
                                        }),
                                );
                            });
                            ui.horizontal(|ui| {
                                ui.label(
                                    egui::RichText::new(format_value(data.fps))
                                        .size(font * 1.75)
                                        .strong()
                                        .color(color),
                                );
                                ui.label(
                                    egui::RichText::new("FPS")
                                        .size(12.0)
                                        .strong()
                                        .color(egui::Color32::WHITE),
                                );
                            });
                            ui.label(
                                egui::RichText::new(data.metric)
                                    .size(10.0)
                                    .color(egui::Color32::from_rgb(175, 190, 204)),
                            );

                            if settings.overlay_show_stats {
                                ui.add_space(4.0);
                                ui.separator();
                                ui.columns(3, |columns| {
                                    metric(
                                        &mut columns[0],
                                        "FRAME TIME",
                                        data.frametime_ms.map(|v| format!("{v:.2} ms")),
                                    );
                                    metric(
                                        &mut columns[1],
                                        "AVERAGE",
                                        data.average_fps.map(|v| format!("{v:.1}")),
                                    );
                                    metric(
                                        &mut columns[2],
                                        "MINIMUM",
                                        data.minimum_fps.map(|v| format!("{v:.1}")),
                                    );
                                });
                            }
                        });
                    });
            });
    });
}

fn metric(ui: &mut egui::Ui, label: &str, value: Option<String>) {
    ui.vertical(|ui| {
        ui.label(
            egui::RichText::new(label)
                .size(9.0)
                .strong()
                .color(egui::Color32::from_rgb(142, 160, 176)),
        );
        ui.label(
            egui::RichText::new(value.unwrap_or_else(|| "—".into()))
                .size(13.0)
                .strong()
                .color(egui::Color32::WHITE),
        );
    });
}

fn format_value(value: Option<f64>) -> String {
    value
        .map(|v| format!("{v:.1}"))
        .unwrap_or_else(|| "—".into())
}
