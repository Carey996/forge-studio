#![cfg_attr(windows, windows_subsystem = "windows")]
mod jobs;
#[cfg(test)]
#[path = "../tests/support/mod.rs"]
mod support;
mod workbench;
use cpui::{BaseColor, Color, Options, Theme};
fn main() -> anyhow::Result<()> {
    let app = workbench::Studio::new(forge_studio::store::default_root()?)?;
    let options = Options::new("叙炉 · 小说工作室")
        .size(1320, 835)
        .icon(app.logo.clone())
        .min_size(1050, 680)
        .theme(theme());
    cpui::run(options, app).map_err(|e| anyhow::anyhow!(e.to_string()))
}

fn theme() -> Theme {
    Theme::light()
        .with_base_color(BaseColor::Stone)
        .with_accent(Color::hex(0xb44e29))
        .with_font_size(14.)
        .with_radius(8.)
}
