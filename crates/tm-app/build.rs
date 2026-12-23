//! Embeds the application's name, author, version and icon in `rs-taskmgr.exe`.

use std::error::Error;
use std::path::PathBuf;

fn main() -> Result<(), Box<dyn Error>> {
    for file in ["app.rc", "tm.ico"] {
        println!("cargo::rerun-if-changed=res/{file}");
    }
    if std::env::var("CARGO_CFG_TARGET_OS")? != "windows" {
        return Ok(());
    }

    // A header, not -D flags: rc.exe and windres disagree on how to quote a string there.
    let version = std::env::var("CARGO_PKG_VERSION")?;
    let part = |name: &str| std::env::var(format!("CARGO_PKG_VERSION_{name}"));
    let commas = format!("{},{},{},0", part("MAJOR")?, part("MINOR")?, part("PATCH")?);
    let out_dir = PathBuf::from(std::env::var_os("OUT_DIR").ok_or("OUT_DIR is not set")?);
    std::fs::write(
        out_dir.join("tm_version.h"),
        format!("#define TM_VERSION \"{version}\"\n#define TM_VERSION_COMMAS {commas}\n"),
    )?;

    embed_resource::compile("res/app.rc", embed_resource::ParamsIncludeDirs([&out_dir]))
        .manifest_required()?;
    Ok(())
}
