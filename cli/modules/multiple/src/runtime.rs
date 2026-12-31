//! El ejecutable que abre las apps: el binario oficial de Godot, sin modificar.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::{env, fs};

use sha2::{Digest, Sha512};

use crate::{Result, unknown, value};

fn godot_version() -> String {
    env::var("CHROMA_MULTIPLE_GODOT_VERSION").unwrap_or_else(|_| "4.6-stable".into())
}

fn base_url(version: &str) -> String {
    env::var("CHROMA_MULTIPLE_GODOT_BASE").unwrap_or_else(|_| format!("https://github.com/godotengine/godot/releases/download/{version}"))
}

/// Versión de las plantillas de exportación, como la escribe Godot: `4.6-stable` → `4.6.stable`.
pub fn templates_version() -> String {
    godot_version().replace('-', ".")
}

pub fn templates_url() -> String {
    let version = godot_version();
    format!("{}/Godot_v{version}_export_templates.tpz", base_url(&version))
}

fn home() -> Result<PathBuf> {
    if let Some(dir) = env::var_os("CHROMA_MULTIPLE_HOME") {
        return Ok(dir.into());
    }
    let data = env::var_os("XDG_DATA_HOME").map(PathBuf::from).or_else(|| {
        if cfg!(windows) { env::var_os("LOCALAPPDATA").map(PathBuf::from) } else { env::home_dir().map(|h| h.join(".local/share")) }
    });
    Ok(data.ok_or("cannot find your home directory; set CHROMA_MULTIPLE_HOME")?.join("chroma").join("multiple"))
}

/// Archivo de la publicación de Godot para esta máquina y ruta del binario dentro de él.
fn asset(version: &str) -> Result<(String, String)> {
    let plain = |suffix: &str, ext: &str| {
        let name = format!("Godot_v{version}_{suffix}");
        (format!("{name}{ext}.zip"), format!("{name}{ext}"))
    };
    match (env::consts::OS, env::consts::ARCH) {
        ("linux", "x86_64") => Ok(plain("linux.x86_64", "")),
        ("linux", "aarch64") => Ok(plain("linux.arm64", "")),
        ("windows", "x86_64") => Ok(plain("win64", ".exe")),
        ("macos", _) => Ok((format!("Godot_v{version}_macos.universal.zip"), "Godot.app/Contents/MacOS/Godot".into())),
        (os, arch) => Err(format!("there is no Godot runtime for {os}/{arch}")),
    }
}

/// Versión que informa `bin`, si es la que usa Chroma-Multiple.
pub fn check(bin: &Path) -> Result<String> {
    let version = godot_version();
    let out = Command::new(bin).arg("--version").output().map_err(|e| format!("{}: {e}", bin.display()))?;
    let text = String::from_utf8_lossy(&out.stdout);
    let reported = text.lines().next().unwrap_or("").trim();
    let wanted = version.split('-').next().unwrap_or(&version);
    if reported.strip_prefix(wanted).is_some_and(|rest| rest.starts_with('.')) {
        Ok(reported.into())
    } else {
        Err(format!("{} is not Godot {version}", bin.display()))
    }
}

/// El binario instalado.
pub fn installed() -> Result<PathBuf> {
    let version = godot_version();
    let bin = home()?.join(format!("godot-{version}")).join(asset(&version)?.1);
    if bin.is_file() { Ok(bin) } else { Err("the Chroma-Multiple runtime is not installed. Run: chroma multiple install".into()) }
}

pub fn install(args: &[String]) -> Result<()> {
    let (mut from, mut force) = (None, false);
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            // Absoluta: un nombre suelto se buscaría en el PATH y se ejecutaría otro programa.
            "--from" => {
                let path = value(&mut it, "--from")?;
                from = Some(fs::canonicalize(path).map_err(|e| format!("{path}: {e}"))?);
            }
            "--force" => force = true,
            other => return Err(unknown(other)),
        }
    }
    if from.is_none()
        && !force
        && let Ok(bin) = installed()
    {
        println!("Runtime already installed: {} ({})", bin.display(), check(&bin)?);
        return Ok(());
    }

    let version = godot_version();
    let (archive, inner) = asset(&version)?;
    let home = home()?;
    fs::create_dir_all(&home).map_err(|e| format!("{}: {e}", home.display()))?;
    // Todo se prepara aparte y solo al final reemplaza a la instalación anterior.
    let stage = home.join(format!(".install-{}", std::process::id()));
    let done = prepare(&stage, from.as_deref(), &version, &archive, &inner).and_then(|()| {
        let dest = home.join(format!("godot-{version}"));
        if dest.exists() {
            fs::remove_dir_all(&dest).map_err(|e| format!("{}: {e}", dest.display()))?;
        }
        fs::rename(stage.join("runtime"), &dest).map_err(|e| format!("{}: {e}", dest.display()))
    });
    let _ = fs::remove_dir_all(&stage);
    done?;
    let bin = installed()?;
    println!("Runtime ready: {} ({})", bin.display(), check(&bin)?);
    Ok(())
}

fn prepare(stage: &Path, from: Option<&Path>, version: &str, archive: &str, inner: &str) -> Result<()> {
    let io = |e: std::io::Error| format!("{}: {e}", stage.display());
    let runtime = stage.join("runtime");
    let bin = runtime.join(inner);
    fs::create_dir_all(bin.parent().unwrap_or(&runtime)).map_err(io)?;
    if let Some(from) = from {
        check(from)?;
        fs::copy(from, &bin).map_err(io)?;
    } else {
        let base = base_url(version);
        println!("Downloading Godot {version} (official build, unmodified) ...");
        let (zip, sums) = (stage.join(archive), stage.join("SHA512-SUMS.txt"));
        download(&format!("{base}/{archive}"), &zip)?;
        download(&format!("{base}/SHA512-SUMS.txt"), &sums)?;
        let want = listed_sum(&fs::read_to_string(&sums).map_err(io)?, archive).ok_or(format!("{archive} is not listed in SHA512-SUMS.txt"))?;
        let got = hex(&Sha512::digest(fs::read(&zip).map_err(io)?));
        if got != want {
            return Err(format!("checksum mismatch for {archive} (expected {want}, got {got}). Nothing was installed."));
        }
        println!("SHA-512 verified");
        unzip(&zip, &runtime)?;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&bin, fs::Permissions::from_mode(0o755)).map_err(io)?;
    }
    check(&bin).map(|_| ())
}

fn download(url: &str, to: &Path) -> Result<()> {
    run(Command::new("curl").args(["--proto", "=https", "--tlsv1.2", "-fsSL", "-o"]).arg(to).arg(url), "curl").map_err(|e| format!("could not download {url}: {e}"))
}

/// Windows trae `tar` (bsdtar), que abre zips; en Linux y macOS se usa `unzip`.
pub fn unzip(zip: &Path, to: &Path) -> Result<()> {
    if cfg!(windows) {
        run(Command::new("tar").arg("-xf").arg(zip).arg("-C").arg(to), "tar")
    } else {
        run(Command::new("unzip").args(["-q", "-o"]).arg(zip).arg("-d").arg(to), "unzip")
    }
}

fn run(command: &mut Command, name: &str) -> Result<()> {
    match command.status() {
        Ok(s) if s.success() => Ok(()),
        Ok(s) => Err(format!("{name} failed ({s})")),
        Err(e) => Err(format!("{name} is required ({e})")),
    }
}

/// Suma de `file` en una lista con el formato de `sha512sum`.
fn listed_sum(list: &str, file: &str) -> Option<String> {
    list.lines().find_map(|line| {
        let (sum, name) = line.split_once(char::is_whitespace)?;
        (name.trim().trim_start_matches('*') == file).then(|| sum.to_ascii_lowercase())
    })
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_sum_of_a_file() {
        let list = "AA11  Godot_a.zip\nbb22 *Godot_b.zip\n";
        assert_eq!(listed_sum(list, "Godot_a.zip").as_deref(), Some("aa11"));
        assert_eq!(listed_sum(list, "Godot_b.zip").as_deref(), Some("bb22"));
        assert_eq!(listed_sum(list, "Godot"), None);
    }

    #[test]
    fn hex_of_a_known_digest() {
        assert!(hex(&Sha512::digest(b"abc")).starts_with("ddaf35a193617abacc417349ae204131"));
    }
}
