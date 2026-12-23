mod diagnostics;
mod app;
mod cloud;
mod cloud_style;
mod vault;
mod provenance;
mod backups;
mod audio;
mod autosave;
mod contact;
mod doc_import;
mod docx;
mod docx_import;
mod editor;
mod elevenlabs;
mod epub;
mod fonts;
mod format;
mod icons;
mod import;
#[cfg(target_os = "macos")]
mod macos_menu;
mod manuscript;
mod model;
mod odt;
mod odt_import;
mod pages;
mod pdf;
mod portrait;
mod recents;
mod search;
mod settings;
mod shots;
mod grammar;
mod spell;
mod story_checks;
mod templates;
mod theme;
mod versions;
mod vi;
mod writing_log;

/// The app version, from `Cargo.toml`. Release tags are `v` + this.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

fn window_icon() -> eframe::egui::IconData {
    #[cfg(target_os = "macos")]
    if let Ok(executable) = std::env::current_exe()
        && let Some(directory) = executable.parent()
        && directory.ends_with("Contents/MacOS")
        && directory.join("../Resources/Wordmill.icns").is_file()
    {
        // An empty icon opts out of eframe's default and lets macOS use the bundle artwork.
        return eframe::egui::IconData::default();
    }

    eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon/Wordmill.png"))
        .expect("the embedded Wordmill icon is a valid PNG")
}

fn main() -> eframe::Result {
    let shots = shots::from_args();
    if shots.is_none() { diagnostics::init(); }
    // A see-through window has to be asked for when it opens, so the opacity
    // setting is read here; changing it from solid takes a restart.
    let transparent = shots.is_none() && settings::Settings::load().opacity < 1.0;
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_inner_size([1280.0, 820.0])
            .with_title("Wordmill")
            .with_icon(window_icon())
            .with_transparent(transparent),
        ..Default::default()
    };
    eframe::run_native("Wordmill", options, Box::new(move |cc| Ok(Box::new(app::App::new(cc, shots, transparent)))))
}

#[cfg(test)]
mod long_book;
