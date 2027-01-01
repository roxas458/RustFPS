//! Independent click-through desktop overlay for windowed/borderless games.
use eframe::egui;
use rustfps::settings::Settings;

pub fn show(ctx: &egui::Context, settings: &Settings, text: &str, detail: &str) {
    let viewport_id = egui::ViewportId::from_hash_of("rustfps-overlay");
    if !settings.overlay {
        ctx.send_viewport_cmd_to(viewport_id, egui::ViewportCommand::Close);
        return;
    }
    let font = settings.overlay_font;
    let color = egui::Color32::from_rgb(
        settings.overlay_rgb[0],
        settings.overlay_rgb[1],
        settings.overlay_rgb[2],
    );
    let builder = egui::ViewportBuilder::default()
        .with_title("RustFPS Overlay")
        .with_inner_size([font * 17.0 + 48.0, font * 2.8 + 30.0])
        .with_position([settings.overlay_x, settings.overlay_y])
        .with_decorations(false)
        .with_resizable(false)
        .with_transparent(true)
        .with_taskbar(false)
        .with_active(false)
        .with_window_level(egui::WindowLevel::AlwaysOnTop)
        .with_mouse_passthrough(true);
    ctx.show_viewport_immediate(
        viewport_id,
        builder,
        |ctx, class| {
            if class == egui::ViewportClass::Embedded {
                return;
            }
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE.fill(egui::Color32::TRANSPARENT))
                .show(ctx, |ui| {
                    egui::Frame::NONE
                        .fill(egui::Color32::from_rgba_unmultiplied(14, 20, 25, 170))
                        .inner_margin(12.0)
                        .corner_radius(10.0)
                        .stroke(egui::Stroke::new(
                            1.0_f32,
                            egui::Color32::from_rgba_unmultiplied(255, 255, 255, 55),
                        ))
                        .show(ui, |ui| {
                            ui.label(egui::RichText::new(text).size(font).strong().color(color));
                            ui.label(
                                egui::RichText::new(detail)
                                    .size((font * 0.50).max(12.0))
                                    .color(egui::Color32::WHITE),
                            );
                        });
                });
        },
    );
}
