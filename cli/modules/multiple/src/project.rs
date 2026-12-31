//! Apps: crearlas, compilarlas y abrirlas.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::{env, fs};

use crate::{Result, android, runtime, unknown, value};

/// Plantilla de una app. `__NAME__`, `__LIB__`, `__TITLE__`, `__ID__` y `__CHROMA_MULTIPLE__` se reemplazan al crearla.
const TEMPLATE: [(&str, &str); 8] = [
    ("Cargo.toml", include_str!("../template/Cargo.toml.tmpl")),
    (".gitignore", include_str!("../template/gitignore.tmpl")),
    ("src/lib.rs", include_str!("../template/src/lib.rs.tmpl")),
    ("godot/project.godot", include_str!("../template/godot/project.godot.tmpl")),
    ("godot/app.tscn", include_str!("../template/godot/app.tscn")),
    ("godot/app.gdextension", include_str!("../template/godot/app.gdextension.tmpl")),
    ("godot/export_presets.cfg", include_str!("../template/godot/export_presets.cfg.tmpl")),
    ("godot/icon.svg", include_str!("../template/godot/icon.svg")),
];

pub fn new(args: &[String]) -> Result<()> {
    let (mut dir, mut id, mut library) = (None, None, None);
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--id" => id = Some(value(&mut it, "--id")?.to_string()),
            "--library" => library = Some(PathBuf::from(value(&mut it, "--library")?)),
            other if other.starts_with('-') || dir.is_some() => return Err(unknown(other)),
            other => dir = Some(PathBuf::from(other)),
        }
    }
    let dir = dir.ok_or("new needs a folder: chroma multiple new my-app")?;
    let name = dir.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_string();
    check_name(&name)?;
    if dir.exists() && fs::read_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))?.next().is_some() {
        return Err(format!("{} already exists and is not empty", dir.display()));
    }
    let id = id.unwrap_or_else(|| format!("xyz.targapps.multiple.{}", name.replace('-', "")));
    check_id(&id)?;
    let library = dependency(library)?;
    for (path, text) in TEMPLATE {
        let text = text
            .replace("__NAME__", &name)
            .replace("__LIB__", &name.replace('-', "_"))
            .replace("__TITLE__", &title(&name))
            .replace("__ID__", &id)
            .replace("__CHROMA_MULTIPLE__", &library);
        let to = dir.join(path);
        fs::create_dir_all(to.parent().unwrap_or(&dir)).and_then(|()| fs::write(&to, text)).map_err(|e| format!("{}: {e}", to.display()))?;
    }
    println!("App created in {}\n\n  chroma multiple run {}\n\nIts interface is in src/lib.rs.", dir.display(), dir.display());
    Ok(())
}

/// De dónde sale la biblioteca. Cuando se publique en crates.io, aquí va su versión.
const LIBRARY: &str = r#"chroma-multiple = { git = "https://github.com/Targ-Apps/Chroma-Multiple" }"#;

/// La dependencia de la app: el repositorio de la biblioteca o la copia local de `--library`.
fn dependency(library: Option<PathBuf>) -> Result<String> {
    let Some(path) = library else { return Ok(LIBRARY.into()) };
    let manifest = fs::read_to_string(path.join("Cargo.toml")).unwrap_or_default();
    if !manifest.contains("name = \"chroma-multiple\"") {
        return Err(format!("{} is not the chroma-multiple crate", path.display()));
    }
    let path = path.canonicalize().map_err(|e| format!("{}: {e}", path.display()))?;
    // Comillas simples: TOML no interpreta las barras de Windows. `canonicalize` antepone `\\?\`, que Cargo no espera.
    Ok(format!("chroma-multiple = {{ path = '{}' }}", path.display().to_string().trim_start_matches(r"\\?\")))
}

fn check_name(name: &str) -> Result<()> {
    let ok = name.starts_with(|c: char| c.is_ascii_lowercase()) && !name.ends_with('-') && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    if !ok {
        return Err(format!("\"{name}\" is not a valid app name: use lowercase letters, digits and hyphens, starting with a letter"));
    }
    if ["godot", "chroma-multiple", "core", "std", "alloc", "test"].contains(&name) {
        return Err(format!("\"{name}\" is reserved; choose another name"));
    }
    Ok(())
}

/// Identificador de Android: dos o más partes que empiezan por letra.
fn check_id(id: &str) -> Result<()> {
    let part = |p: &str| p.starts_with(|c: char| c.is_ascii_alphabetic()) && p.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    if id.contains('.') && id.split('.').all(part) { Ok(()) } else { Err(format!("\"{id}\" is not a valid Android id (example: com.example.app)")) }
}

/// `mi-app` → `Mi App`.
fn title(name: &str) -> String {
    let words = name.split('-').filter(|w| !w.is_empty()).map(|w| w[..1].to_uppercase() + &w[1..]);
    words.collect::<Vec<_>>().join(" ")
}

/// Carpeta absoluta de una app.
fn app_dir(dir: Option<&str>) -> Result<PathBuf> {
    let dir = Path::new(dir.unwrap_or("."));
    if !dir.join("Cargo.toml").is_file() {
        return Err(format!("{} has no Cargo.toml (the app's crate)", dir.display()));
    }
    if !dir.join("godot/project.godot").is_file() {
        return Err(format!("{} has no godot/project.godot", dir.display()));
    }
    std::path::absolute(dir).map_err(|e| format!("{}: {e}", dir.display()))
}

/// Cargo desde la carpeta de la app, para que valgan su `.cargo/config.toml` y su `rust-toolchain.toml`.
pub fn cargo(app: &Path) -> Command {
    let mut cargo = Command::new("cargo");
    cargo.current_dir(app);
    cargo
}

pub fn cargo_build(app: &Path, release: bool) -> Result<()> {
    let mut cargo = cargo(app);
    cargo.arg("build").args(env::var("CARGO_FLAGS").unwrap_or_default().split_whitespace());
    if release {
        cargo.arg("--release");
    }
    match cargo.status() {
        Ok(s) if s.success() => Ok(()),
        Ok(_) => Err("cargo build failed".into()),
        Err(e) => Err(format!("cargo is required to build the app, install Rust from https://rustup.rs ({e})")),
    }
}

pub fn build(args: &[String]) -> Result<()> {
    let (mut dir, mut for_android, mut options) = (None, false, android::Options::default());
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--android" => for_android = true,
            "--release" => options.release = true,
            "--aab" => options.aab = true,
            "--abis" => options.abis = Some(android::abis(value(&mut it, "--abis")?)?),
            other if other.starts_with('-') || dir.is_some() => return Err(unknown(other)),
            other => dir = Some(other),
        }
    }
    let app = app_dir(dir)?;
    if for_android {
        // Un AAB solo sirve para publicarlo.
        options.release |= options.aab;
        return android::build(&app, &options).map(|_| ());
    }
    if options.aab || options.abis.is_some() {
        return Err("--aab and --abis need --android".into());
    }
    cargo_build(&app, options.release)
}

pub fn run(args: &[String]) -> Result<()> {
    let (mut dir, mut scene, mut compile, mut extra) = (None, None, true, &[][..]);
    let (mut for_android, mut device) = (false, None);
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--no-build" => compile = false,
            "--android" => for_android = true,
            "--device" => device = Some(value(&mut it, "--device")?),
            "--scene" => scene = Some(value(&mut it, "--scene")?),
            "--" => {
                extra = it.as_slice();
                break;
            }
            other if other.starts_with('-') || dir.is_some() => return Err(unknown(other)),
            other => dir = Some(other),
        }
    }
    let app = app_dir(dir)?;
    if for_android {
        if scene.is_some() || !extra.is_empty() {
            return Err("--scene and arguments after -- do not work with --android".into());
        }
        return android::run(&app, device, compile);
    }
    if device.is_some() {
        return Err("--device needs --android".into());
    }
    let bin = runtime::installed()?;
    if compile {
        cargo_build(&app, false)?;
    }
    let project = app.join("godot");
    // Godot no carga la extensión de un proyecto que nunca se importó.
    if !project.join(".godot/extension_list.cfg").is_file() {
        println!("Preparing the project (first run) ...");
        // La primera importación puede cerrarse mal aunque deje todo listo; si falta algo, se ve al abrir la app.
        let _ = Command::new(&bin).args(["--headless", "--import", "--path"]).arg(&project).output();
    }
    let mut godot = Command::new(&bin);
    godot.arg("--path").arg(&project).args(scene).args(extra);
    launch(godot)
}

#[cfg(unix)]
fn launch(mut godot: Command) -> Result<()> {
    use std::os::unix::process::CommandExt;
    Err(format!("could not start Godot: {}", godot.exec()))
}

#[cfg(not(unix))]
fn launch(mut godot: Command) -> Result<()> {
    let status = godot.status().map_err(|e| format!("could not start Godot: {e}"))?;
    std::process::exit(status.code().unwrap_or(1));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_ids_and_titles() {
        assert!(check_name("mi-app2").is_ok());
        for bad in ["", "Mi-App", "2app", "app-", "mi_app", "godot", "a b"] {
            assert!(check_name(bad).is_err(), "{bad}");
        }
        assert!(check_id("com.example.app_1").is_ok());
        for bad in ["app", "com..app", "com.2app", "com.mi-app"] {
            assert!(check_id(bad).is_err(), "{bad}");
        }
        assert_eq!(title("mi-app"), "Mi App");
    }
}
