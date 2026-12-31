//! El programa de punta a punta, sin red ni Godot: un script hace de runtime.
#![cfg(unix)]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

struct Sandbox(PathBuf);

impl Sandbox {
    fn new(name: &str) -> Self {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    /// Ejecuta el módulo dentro de la carpeta de prueba. Devuelve si terminó bien y todo lo que escribió.
    fn cli(&self, args: &[&str]) -> (bool, String) {
        let out = Command::new(env!("CARGO_BIN_EXE_chroma-multiple"))
            .args(args)
            .current_dir(&self.0)
            .env("CHROMA_MULTIPLE_HOME", self.0.join("home"))
            .env("CATALOG_FORM", "phone")
            .env("CHROMA_CLI", "test")
            .env_remove("CHROMA_MULTIPLE_GODOT_VERSION")
            .output()
            .unwrap();
        (out.status.success(), format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)))
    }

    fn script(&self, name: &str, body: &str) {
        let path = self.0.join(name);
        fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    }

    fn install(&self) {
        self.script("godot", "[ \"$1\" = --version ] && { echo 4.6.stable.fake; exit; }\necho \"ARGS $*\"; echo \"FORM $CATALOG_FORM\"");
        let (ok, out) = self.cli(&["install", "--from", "godot"]);
        assert!(ok, "{out}");
    }
}

#[test]
fn only_chroma_runs_it() {
    let out = Command::new(env!("CARGO_BIN_EXE_chroma-multiple")).arg("help").env_remove("CHROMA_CLI").output().unwrap();
    assert!(!out.status.success() && out.stdout.is_empty());
    assert!(String::from_utf8_lossy(&out.stderr).contains("run: chroma multiple"));
}

#[test]
fn runtime_is_checked_before_it_is_installed() {
    let s = Sandbox::new("runtime");
    let (ok, out) = s.cli(&["path"]);
    assert!(!ok && out.contains("chroma multiple install"), "{out}");

    s.script("other", "echo 3.5.stable");
    let (ok, out) = s.cli(&["install", "--from", "other"]);
    assert!(!ok && out.contains("is not Godot 4.6-stable"), "{out}");

    s.install();
    let (ok, out) = s.cli(&["path"]);
    assert!(ok && Path::new(out.trim()).starts_with(s.0.join("home/godot-4.6-stable")), "{out}");
    assert_eq!(s.cli(&["version"]), (true, "4.6.stable.fake\n".into()));

    // Una instalación que falla no toca la que ya había ni deja restos.
    assert!(!s.cli(&["install", "--from", "other"]).0);
    assert!(s.cli(&["path"]).0);
    assert_eq!(fs::read_dir(s.0.join("home")).unwrap().count(), 1);
}

#[test]
fn new_app_is_complete_and_never_overwrites() {
    let s = Sandbox::new("new");
    let (ok, out) = s.cli(&["new", "mi-app"]);
    assert!(ok, "{out}");
    let read = |f: &str| fs::read_to_string(s.0.join("mi-app").join(f)).unwrap();
    assert!(read("Cargo.toml").contains("name = \"mi-app\"") && read("Cargo.toml").contains("chroma-multiple = { git = \"https://"));
    assert!(read("godot/app.gdextension").contains("res://../target/debug/libmi_app.so"));
    assert!(read("godot/export_presets.cfg").contains("package/unique_name=\"xyz.targapps.multiple.miapp\""));
    assert!(read("godot/project.godot").contains("config/name=\"Mi App\""));
    for file in ["Cargo.toml", ".gitignore", ".cargo/config.toml", "src/lib.rs", "godot/project.godot", "godot/app.tscn", "godot/app.gdextension", "godot/export_presets.cfg", "godot/icon.svg"] {
        assert!(!read(file).contains("__"), "{file} tiene una marca sin reemplazar");
    }

    fs::create_dir_all(s.0.join("lib")).unwrap();
    fs::write(s.0.join("lib/Cargo.toml"), "name = \"chroma-multiple\"").unwrap();
    assert!(s.cli(&["new", "local", "--library", "lib"]).0);
    assert!(fs::read_to_string(s.0.join("local/Cargo.toml")).unwrap().contains(&format!("chroma-multiple = {{ path = '{}' }}", s.0.join("lib").display())));

    fs::write(s.0.join("mi-app/src/lib.rs"), "// mío").unwrap();
    let (ok, out) = s.cli(&["new", "mi-app"]);
    assert!(!ok && out.contains("not empty"), "{out}");
    assert_eq!(read("src/lib.rs"), "// mío");

    for bad in [&["new"][..], &["new", "Mi App"], &["new", "otra", "--id", "sin-puntos"], &["new", "otra", "--library", "."], &["new", "otra", "--nada"]] {
        assert!(!s.cli(bad).0, "{bad:?}");
    }
    assert!(!s.0.join("otra").exists());
}

#[test]
fn run_passes_scene_arguments_and_environment() {
    let s = Sandbox::new("run");
    s.install();
    let (ok, out) = s.cli(&["run", "--no-build"]);
    assert!(!ok && out.contains("no Cargo.toml"), "{out}");

    assert!(s.cli(&["new", "app"]).0);
    let (ok, out) = s.cli(&["run", "--no-build", "app", "--scene", "res://otra.tscn", "--", "--headless", "-x"]);
    let project = s.0.join("app/godot");
    assert!(ok && out.contains(&format!("ARGS --path {} res://otra.tscn --headless -x", project.display())) && out.contains("FORM phone"), "{out}");
}
