//! Herramientas de Android que descargó la persona: aquí se buscan y se comprueban. No se instala ni se cambia ninguna.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::{env, fs};

use crate::{Result, runtime};

/// Android mínimo: el de las plantillas de exportación de Godot 4.6.
const API: u32 = 24;
/// Plataforma con la que se compila. AGP no entiende versiones más nuevas que esta, así que tener otra no la reemplaza.
pub const PLATFORM: u32 = 36;
/// El Gradle de la plantilla de Godot 4.6 funciona con estas versiones de Java.
const JAVA: std::ops::RangeInclusive<u32> = 17..=23;

pub struct Abi {
    pub name: &'static str,
    /// Nombre en Android: carpeta de las bibliotecas y arquitectura del preset.
    pub android: &'static str,
    pub triple: &'static str,
}

pub static ABIS: [Abi; 2] = [
    Abi { name: "arm64", android: "arm64-v8a", triple: "aarch64-linux-android" },
    Abi { name: "x86_64", android: "x86_64", triple: "x86_64-linux-android" },
];

pub struct Tools {
    pub godot: PathBuf,
    pub java: PathBuf,
    pub sdk: PathBuf,
    pub build_tools: String,
    pub ndk: PathBuf,
    pub templates: PathBuf,
}

impl Tools {
    pub fn java_bin(&self, name: &str) -> PathBuf {
        self.java.join("bin").join(exe(name))
    }

    pub fn adb(&self) -> PathBuf {
        adb(&self.sdk)
    }

    /// Un programa del NDK. Los `clang` con versión son `.cmd` en Windows.
    pub fn clang(&self, abi: &Abi, suffix: &str) -> PathBuf {
        clang(&self.ndk, abi, suffix)
    }

    pub fn llvm_ar(&self) -> PathBuf {
        ndk_bin(&self.ndk).join(exe("llvm-ar"))
    }
}

struct Found {
    path: PathBuf,
    version: String,
    from: String,
}

type Check = (&'static str, Result<Found>);

/// Todas las comprobaciones, y las herramientas si no falta ninguna. `dir` es donde se ejecuta Rust (cada app puede fijar el suyo).
fn check(dir: &Path, abis: &[&Abi]) -> (Vec<Check>, Option<Tools>) {
    let sdk = sdk();
    let ndk = ndk(sdk.as_ref().ok().map(|s| s.path.as_path()));
    let installed = sdk.as_ref().ok().map(|s| (platform(&s.path), build_tools(&s.path)));
    let mut all: Vec<Check> = vec![("Godot", godot()), ("JDK", java()), ("Android SDK", sdk)];
    if let Some((platform, build_tools)) = installed {
        all.extend([("SDK platform", platform), ("SDK build-tools", build_tools)]);
    }
    all.extend([("Android NDK", ndk), ("Godot templates", templates())]);
    all.extend(abis.iter().map(|abi| ("Rust target", rust_target(dir, abi))));
    let path = |name: &str| all.iter().find(|(n, _)| *n == name).and_then(|(_, r)| r.as_ref().ok()).map(|f| f.path.clone());
    let tools = (|| {
        if all.iter().any(|(_, r)| r.is_err()) {
            return None;
        }
        Some(Tools {
            godot: path("Godot")?,
            java: path("JDK")?,
            build_tools: path("SDK build-tools")?.file_name()?.to_str()?.to_string(),
            sdk: path("Android SDK")?,
            ndk: path("Android NDK")?,
            templates: path("Godot templates")?,
        })
    })();
    (all, tools)
}

/// `chroma multiple android`.
pub fn report() -> Result<()> {
    let (all, tools) = check(Path::new("."), &ABIS.iter().collect::<Vec<_>>());
    for (name, result) in &all {
        match result {
            Ok(f) => println!("  ok       {name:<16} {}  {}\n                            from {}", f.version, f.path.display(), f.from),
            Err(e) => println!("  missing  {name:<16} {}", indent(e, 28)),
        }
    }
    match signing() {
        Ok(Some(s)) => println!("  ok       {:<16} {}\n                            from GODOT_ANDROID_KEYSTORE_RELEASE_PATH", "Release key", s.path.display()),
        Ok(None) => println!("  not set  {:<16} only --release needs it: {}", "Release key", SIGNING.join(", ")),
        Err(e) => println!("  invalid  {:<16} only --release needs it: {}", "Release key", indent(&e, 28)),
    }
    if tools.is_some() {
        println!("\nReady. Build an app with: chroma multiple build <dir> --android");
        return Ok(());
    }
    let missing = all.iter().filter(|(_, r)| r.is_err()).count();
    Err(format!("{missing} of {} Android requirements are missing. Nothing was downloaded or changed.", all.len()))
}

/// Las herramientas, o un error con todo lo que falta.
pub fn find(dir: &Path, abis: &[&Abi]) -> Result<Tools> {
    let (all, tools) = check(dir, abis);
    tools.ok_or_else(|| {
        let missing = all.iter().filter_map(|(name, r)| r.as_ref().err().map(|e| format!("\n  {name}: {}", indent(e, 4))));
        format!("the Android build needs:{}\nCheck again with: chroma multiple android", missing.collect::<String>())
    })
}

fn indent(text: &str, by: usize) -> String {
    text.replace('\n', &format!("\n{}", " ".repeat(by)))
}

/// La primera variable con valor, como ruta absoluta.
fn first_var(names: &[&str]) -> Option<(PathBuf, String)> {
    names.iter().find_map(|name| {
        let value = env::var_os(name).filter(|v| !v.is_empty())?;
        Some((std::path::absolute(value).ok()?, name.to_string()))
    })
}

fn exe(name: &str) -> String {
    format!("{name}{}", env::consts::EXE_SUFFIX)
}

/// `36.1.0` → `[36, 1, 0]`; nada si tiene algo que no sea un número (`37.0.0-rc1`).
fn numbers(version: &str) -> Option<Vec<u32>> {
    version.split('.').map(|n| n.parse().ok()).collect()
}

/// La subcarpeta con la versión más nueva.
fn newest(dir: &Path) -> Option<(Vec<u32>, PathBuf)> {
    let entries = fs::read_dir(dir).ok()?.flatten();
    entries.filter_map(|e| Some((numbers(e.file_name().to_str()?)?, e.path()))).max()
}

fn godot() -> Result<Found> {
    let path = runtime::installed()?;
    Ok(Found { version: runtime::check(&path)?, path, from: "chroma multiple install".into() })
}

fn java() -> Result<Found> {
    const GET: &str = "Install JDK 17 or 21 (https://adoptium.net/temurin/releases/?version=17) and set JAVA_HOME to its folder.";
    let var = first_var(&["JAVA_HOME"]);
    let bin = var.as_ref().map_or("java".into(), |(home, _)| home.join("bin").join(exe("java")));
    let out = Command::new(&bin).args(["-XshowSettings:properties", "-version"]).output();
    let out = match (out, &var) {
        (Ok(out), _) if out.status.success() => out,
        (_, Some((home, _))) => return Err(format!("JAVA_HOME is {}, which has no working bin/java.\n{GET}", home.display())),
        (_, None) => return Err(format!("JAVA_HOME is not set and there is no java on PATH.\n{GET}")),
    };
    let text = String::from_utf8_lossy(&out.stderr);
    let property = |name: &str| text.lines().find_map(|l| l.trim().strip_prefix(name)?.trim().strip_prefix('=').map(|v| v.trim().to_string()));
    let version = property("java.version").unwrap_or_default();
    // Sin JAVA_HOME, la carpeta la dice Java: el `java` del PATH suele ser un enlace o un lanzador.
    let (path, from) = match var {
        Some(found) => found,
        None => (property("java.home").unwrap_or_default().into(), "java on PATH; JAVA_HOME is not set".into()),
    };
    let major = version.split(['.', '-', '+']).next().and_then(|n| n.parse().ok()).unwrap_or(0);
    if !JAVA.contains(&major) {
        let why = if major < *JAVA.start() { "too old" } else { "too new for the Gradle version of Godot 4.6" };
        return Err(format!("Java {version} ({from}: {}) is {why}.\n{GET}", path.display()));
    }
    if !path.join("bin").join(exe("javac")).is_file() {
        return Err(format!("{} ({from}) is only a Java runtime: it has no compiler (bin/javac).\n{GET}", path.display()));
    }
    Ok(Found { path, version, from })
}

fn sdk() -> Result<Found> {
    let usual = if cfg!(windows) {
        env::var_os("LOCALAPPDATA").map(|d| PathBuf::from(d).join("Android").join("Sdk"))
    } else {
        env::home_dir().map(|h| h.join(if cfg!(target_os = "macos") { "Library/Android/sdk" } else { "Android/Sdk" }))
    };
    let (path, from) = first_var(&["ANDROID_HOME", "ANDROID_SDK_ROOT"])
        .or_else(|| Some((usual?, "the usual folder; ANDROID_HOME is not set".into())))
        .ok_or("set ANDROID_HOME to the folder of the Android SDK")?;
    if !path.is_dir() {
        return Err(format!(
            "{} does not exist ({from}).\nInstall Android Studio or its command-line tools (https://developer.android.com/studio), set ANDROID_HOME, and run:\n{}",
            path.display(),
            sdkmanager(&path, &["platform-tools", &format!("platforms;android-{PLATFORM}"), "build-tools;36.0.0"])
        ));
    }
    if !adb(&path).is_file() {
        return Err(format!("{} ({from}) has no platform-tools (adb). Run:\n{}", path.display(), sdkmanager(&path, &["platform-tools"])));
    }
    Ok(Found { path, version: "with adb".into(), from })
}

fn adb(sdk: &Path) -> PathBuf {
    sdk.join("platform-tools").join(exe("adb"))
}

/// La orden exacta para instalar partes del SDK, con el `sdkmanager` de la persona si lo tiene.
fn sdkmanager(sdk: &Path, packages: &[&str]) -> String {
    let own = sdk.join("cmdline-tools/latest/bin").join(if cfg!(windows) { "sdkmanager.bat" } else { "sdkmanager" });
    let program = if own.is_file() { format!("\"{}\"", own.display()) } else { "sdkmanager".into() };
    format!("  {program} \"{}\"", packages.join("\" \""))
}

fn platform(sdk: &Path) -> Result<Found> {
    let name = format!("android-{PLATFORM}");
    let path = sdk.join("platforms").join(&name);
    if path.join("android.jar").is_file() {
        return Ok(Found { path, version: name, from: "the Android SDK".into() });
    }
    let others = fs::read_dir(sdk.join("platforms")).into_iter().flatten().flatten().filter_map(|e| e.file_name().into_string().ok());
    let mut others: Vec<String> = others.collect();
    others.sort();
    let others = if others.is_empty() { String::new() } else { format!(" (installed: {}; the build uses exactly {name})", others.join(", ")) };
    Err(format!("platforms/{name} is not in the SDK{others}. Run:\n{}", sdkmanager(sdk, &[&format!("platforms;{name}")])))
}

fn build_tools(sdk: &Path) -> Result<Found> {
    let get = sdkmanager(sdk, &["build-tools;36.0.0"]);
    match newest(&sdk.join("build-tools")) {
        Some((v, path)) if v.len() == 3 && v[0] >= 35 => {
            let version = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
            Ok(Found { path, version, from: "the Android SDK (the newest installed)".into() })
        }
        Some((_, path)) => Err(format!("{} is too old: 35.0.0 or newer is needed. Run:\n{get}", path.display())),
        None => Err(format!("the SDK has no build-tools. Run:\n{get}")),
    }
}

fn ndk(sdk: Option<&Path>) -> Result<Found> {
    let get = format!(
        "Get NDK 27 or newer from https://developer.android.com/ndk/downloads and set ANDROID_NDK_HOME to its folder, or run:\n{}",
        sdkmanager(sdk.unwrap_or(Path::new("")), &["ndk;27.0.12077973"])
    );
    let (path, from) = match first_var(&["ANDROID_NDK_HOME", "ANDROID_NDK_ROOT"]) {
        Some(found) => found,
        None => match sdk.and_then(|sdk| newest(&sdk.join("ndk"))) {
            Some((_, path)) => (path, "the newest in the Android SDK".into()),
            None => return Err(format!("ANDROID_NDK_HOME is not set and the Android SDK has no ndk folder.\n{get}")),
        },
    };
    let properties = fs::read_to_string(path.join("source.properties"))
        .map_err(|_| format!("{} ({from}) is not an NDK: it has no source.properties.\n{get}", path.display()))?;
    let version = properties.lines().find_map(|l| l.strip_prefix("Pkg.Revision")?.trim().strip_prefix('=')).unwrap_or("").trim().to_string();
    if version.split('.').next().and_then(|n| n.parse::<u32>().ok()).unwrap_or(0) < 27 {
        return Err(format!("NDK {version} ({from}: {}) is too old.\n{get}", path.display()));
    }
    let clang = clang(&path, &ABIS[0], "clang");
    if !clang.is_file() {
        return Err(format!("the NDK in {} ({from}) is incomplete or is for another system: {} does not exist.\n{get}", path.display(), clang.display()));
    }
    Ok(Found { path, version, from })
}

fn ndk_bin(ndk: &Path) -> PathBuf {
    // El NDK de macOS es universal, aunque la carpeta diga x86_64.
    let host = if cfg!(windows) { "windows-x86_64" } else if cfg!(target_os = "macos") { "darwin-x86_64" } else { "linux-x86_64" };
    ndk.join("toolchains/llvm/prebuilt").join(host).join("bin")
}

fn clang(ndk: &Path, abi: &Abi, suffix: &str) -> PathBuf {
    ndk_bin(ndk).join(format!("{}{API}-{suffix}{}", abi.triple, if cfg!(windows) { ".cmd" } else { "" }))
}

fn templates() -> Result<Found> {
    let wanted = runtime::templates_version();
    let data = if cfg!(windows) {
        env::var_os("APPDATA").map(|d| PathBuf::from(d).join("Godot"))
    } else if cfg!(target_os = "macos") {
        env::home_dir().map(|h| h.join("Library/Application Support/Godot"))
    } else {
        env::var_os("XDG_DATA_HOME").map(PathBuf::from).or_else(|| Some(env::home_dir()?.join(".local/share"))).map(|d| d.join("godot"))
    };
    let (path, from) = first_var(&["CHROMA_MULTIPLE_TEMPLATES"])
        .or_else(|| Some((data?.join("export_templates").join(&wanted), "Godot's usual folder; CHROMA_MULTIPLE_TEMPLATES is not set".into())))
        .ok_or("set CHROMA_MULTIPLE_TEMPLATES to the folder of the Godot export templates")?;
    let get = format!(
        "Download {} (a zip file, about 1.2 GB), extract android_source.zip and version.txt from its templates folder, and set CHROMA_MULTIPLE_TEMPLATES to the folder that has them.",
        runtime::templates_url()
    );
    let version = fs::read_to_string(path.join("version.txt")).unwrap_or_default().trim().to_string();
    if !path.join("android_source.zip").is_file() || version.is_empty() {
        return Err(format!("{} ({from}) has no android_source.zip and version.txt.\n{get}", path.display()));
    }
    if version != wanted {
        return Err(format!("the templates in {} ({from}) are for Godot {version}, not {wanted}.\n{get}", path.display()));
    }
    Ok(Found { path, version, from })
}

fn rust_target(dir: &Path, abi: &Abi) -> Result<Found> {
    let out = Command::new("rustc").args(["--print", "sysroot"]).current_dir(dir).output();
    let out = out.ok().filter(|o| o.status.success()).ok_or("rustc does not run. Install Rust from https://rustup.rs")?;
    let path = Path::new(String::from_utf8_lossy(&out.stdout).trim()).join("lib/rustlib").join(abi.triple);
    if !path.join("lib").is_dir() {
        return Err(format!("the standard library for {} is not installed. Run:\n  rustup target add {}", abi.triple, abi.triple));
    }
    Ok(Found { path, version: abi.triple.into(), from: "the active Rust toolchain".into() })
}

const SIGNING: [&str; 3] = ["GODOT_ANDROID_KEYSTORE_RELEASE_PATH", "GODOT_ANDROID_KEYSTORE_RELEASE_USER", "GODOT_ANDROID_KEYSTORE_RELEASE_PASSWORD"];

/// La clave de publicación. La contraseña se queda en su variable: no se escribe en ningún archivo ni mensaje.
pub struct Signing {
    pub path: PathBuf,
    pub user: String,
}

/// Nada si no se dio ninguna variable; error si está a medias.
pub fn signing() -> Result<Option<Signing>> {
    let set = |name: &&str| env::var_os(name).is_some_and(|v| !v.is_empty());
    if !SIGNING.iter().any(&set) {
        return Ok(None);
    }
    if let Some(name) = SIGNING.iter().find(|n| !set(n)) {
        return Err(format!("{name} is not set (the three are needed: {})", SIGNING.join(", ")));
    }
    let (path, _) = first_var(&SIGNING[..1]).ok_or("the keystore path is not valid")?;
    if !path.is_file() {
        return Err(format!("the keystore {} does not exist ({})", path.display(), SIGNING[0]));
    }
    Ok(Some(Signing { path, user: env::var(SIGNING[1]).map_err(|_| format!("{} is not valid text", SIGNING[1]))? }))
}

/// La clave de publicación, probada: mejor saber ahora que la contraseña no vale que después de compilar.
pub fn release_key(tools: &Tools) -> Result<Signing> {
    let keytool = "keytool -genkeypair -keystore my-release.keystore -alias my-app -keyalg RSA -keysize 2048 -validity 10000";
    let signing = signing()?.ok_or_else(|| {
        format!(
            "a release build must be signed with your own key. Set {}.\nCreate a key once, and keep it safe (Google Play asks for the same one in every update):\n  {keytool}\nTo try the app without a key, build it without --release.",
            SIGNING.join(", ")
        )
    })?;
    let out = Command::new(tools.java_bin("keytool")).arg("-list").arg("-keystore").arg(&signing.path).args(["-alias", &signing.user, "-storepass:env", SIGNING[2]]).output();
    let out = out.map_err(|e| format!("keytool does not run: {e}"))?;
    if !out.status.success() {
        let text = String::from_utf8_lossy(&out.stdout);
        return Err(format!("the release key cannot be opened with {} and {}: {}", SIGNING[1], SIGNING[2], text.lines().next().unwrap_or("keytool failed")));
    }
    Ok(signing)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_compare_as_numbers() {
        assert_eq!(numbers("36.1.0"), Some(vec![36, 1, 0]));
        assert_eq!(numbers("37.0.0-rc1"), None);
        assert!(numbers("27.0.12077973") > numbers("9.0.1"));
    }
}
