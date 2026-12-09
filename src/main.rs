mod app;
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
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_inner_size([1280.0, 820.0])
            .with_title("Wordmill")
            .with_icon(window_icon()),
        ..Default::default()
    };
    eframe::run_native(
        "Wordmill",
        options,
        Box::new(|cc| Ok(Box::new(app::App::new(cc, shots::from_args())))),
    )
}

#[cfg(test)]
mod long_book;
