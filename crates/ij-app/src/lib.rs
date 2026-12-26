pub mod action;
pub mod app;
pub mod dialogs;
pub mod image_view;
pub mod macos_bridge;
pub mod pixel_render;
pub mod roi_edit;
pub mod stack_process;
pub mod status_text;
pub mod tool;
mod toolbar_icons;

pub use app::{ImageJApp, PluginFilterPhase};
pub use roi_edit::{drag_handle, hit_test, move_by, nudge, nudge_corner, Arrow, RoiHit};
pub use status_text::pixel_status;
pub use tool::Tool;

pub fn native_options() -> eframe::NativeOptions {
    eframe::NativeOptions {
        // The default shader can shift an exact 8-bit image sample by ±1.
        dithering: false,
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([680.0, 200.0])
            .with_min_inner_size([600.0, 95.0])
            .with_title("ImageJ 1.54u")
            .with_resizable(true),
        ..Default::default()
    }
}
