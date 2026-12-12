use std::{env, fs::File, num::NonZeroU16, path::PathBuf};
use win_resource_builder::{
    image::Icon,
    resource::{CoffMachine, LanguageId, ResourceFile},
    version_info::{Version, VersionInfo},
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rerun-if-changed=assets/AppIcon.ico");
    if env::var("CARGO_CFG_TARGET_OS")? != "windows" {
        return Ok(());
    }

    let mut resources = ResourceFile::new();
    let icon = Icon::options().create_from_file("assets/AppIcon.ico")?;
    resources.insert_icon(NonZeroU16::MIN, LanguageId::NEUTRAL, &icon)?;
    let version = Version::new(
        env!("CARGO_PKG_VERSION_MAJOR").parse()?,
        env!("CARGO_PKG_VERSION_MINOR").parse()?,
        env!("CARGO_PKG_VERSION_PATCH").parse()?,
        0,
    );
    let info = VersionInfo::options()
        .file_description("叙炉 · 小说工作室")
        .company_name("Forge Studio")
        .create("叙炉", "forge-studio.exe", version)?;
    resources.insert_version_info(&info)?;

    let object = PathBuf::from(env::var("OUT_DIR")?).join("forge-studio.obj");
    resources.write_coff(File::create(&object)?, CoffMachine::cargo_target()?)?;
    println!(
        "cargo::rustc-link-arg-bin=forge-studio={}",
        object.display()
    );
    Ok(())
}
