//! Apps para Android. Todo se genera en `<app>/build/android/` y el resultado queda en `<app>/dist/`; el proyecto, la
//! configuración de Godot y el SDK de la persona no se tocan.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::{env, fs};

use serde_json::Value;

use crate::manifest::{self, Declared};
use crate::project::{cargo, cargo_build};
use crate::tools::{self, ABIS, Abi, PLATFORM, Tools};
use crate::{Result, runtime};

#[derive(Default)]
pub struct Options {
    pub release: bool,
    pub aab: bool,
    pub abis: Option<Vec<&'static Abi>>,
}

/// `arm64,x86_64` → las arquitecturas.
pub fn abis(list: &str) -> Result<Vec<&'static Abi>> {
    let find = |name: &str| ABIS.iter().find(|a| a.name == name).ok_or(format!("unknown architecture \"{name}\" (valid: arm64, x86_64)"));
    let mut abis: Vec<&Abi> = list.split(',').map(|n| find(n.trim())).collect::<Result<_>>()?;
    abis.sort_by_key(|a| a.name);
    abis.dedup_by_key(|a| a.name);
    Ok(abis)
}

/// Compila y exporta la app. Devuelve el archivo.
pub fn build(app: &Path, options: &Options) -> Result<PathBuf> {
    // En publicación solo arm64: x86_64 es para el emulador.
    let abis = options.abis.clone().unwrap_or_else(|| if options.release { vec![&ABIS[0]] } else { ABIS.iter().collect() });
    let tools = tools::find(app, &abis)?;
    let key = if options.release { Some(tools::release_key(&tools)?) } else { None };
    let info = Info::read(app)?;
    let work = app.join("build").join("android");
    let project = work.join("project");
    fs::create_dir_all(&project).map_err(at(&project))?;
    install_template(&tools, &work, &project)?;
    // Antes de compilar: un permiso mal escrito se avisa enseguida.
    let original = read(&work.join("template").join("AndroidManifest.xml"))?;
    write(&project.join("android/build/src/main/AndroidManifest.xml"), &manifest::render(&original, &info.declared, &info.library)?)?;
    let presets = read(&app.join("godot").join("export_presets.cfg"))?;
    let preset = Preset::find(&presets, options.aab)?;
    copy_project(app, &info, &work, &project)?;

    // La biblioteca de escritorio: Godot la carga para leer las escenas al importar y exportar.
    println!("Building the app for this computer (Godot loads it to export) ...");
    cargo_build(app, false)?;
    for abi in &abis {
        println!("Building the app for {} ...", abi.android);
        compile(app, &tools, &info, abi, options.release, &project)?;
    }
    let plugin = plugin(&tools, &info.library, &work, &project)?;
    write(&project.join("export_presets.cfg"), preset.configured(&abis, options.aab, &plugin))?;
    let out = export(&tools, &work, &preset.name, options, key.as_ref())?;

    let dist = app.join("dist");
    let file = dist.join(file_name(&info.name, options));
    fs::create_dir_all(&dist).and_then(|()| fs::rename(&out, &file)).map_err(at(&file))?;
    let size = fs::metadata(&file).map_err(at(&file))?.len();
    println!("{} ({:.1} MB)", file.display(), size as f64 / 1_000_000.0);
    Ok(file)
}

fn file_name(name: &str, options: &Options) -> String {
    match (options.aab, options.release) {
        (true, _) => format!("{name}-release.aab"),
        (_, true) => format!("{name}-release.apk"),
        _ => format!("{name}-debug.apk"),
    }
}

/// Lo que Cargo sabe de la app.
struct Info {
    name: String,
    /// Identificador del paquete: con varios miembros predeterminados, Cargo necesita saber cuál.
    id: String,
    /// Nombre de la biblioteca compilada, sin `lib` ni extensión.
    lib: String,
    target: PathBuf,
    /// La carpeta `android/` del framework, donde Cargo lo tenga: repositorio, copia local o registro.
    library: PathBuf,
    declared: Declared,
}

/// De las opciones de la persona, las que `cargo metadata` también admite. `--config` puede cambiar de dónde sale el framework.
fn metadata_flags(flags: &str) -> Vec<&str> {
    let mut words = flags.split_whitespace();
    let mut kept = vec![];
    while let Some(f) = words.next() {
        if f == "--config" {
            kept.push(f);
            kept.extend(words.next());
        } else if ["--offline", "--locked", "--frozen"].contains(&f) || f.starts_with("--config=") {
            kept.push(f);
        }
    }
    kept
}

impl Info {
    fn read(app: &Path) -> Result<Self> {
        let flags = env::var("CARGO_FLAGS").unwrap_or_default();
        let flags = metadata_flags(&flags);
        let out = cargo(app).args(["metadata", "--format-version", "1", "--filter-platform", ABIS[0].triple]).args(flags).output();
        let out = out.map_err(|e| format!("cargo does not run: {e}"))?;
        if !out.status.success() {
            return Err(format!("cargo cannot read the app: {}", String::from_utf8_lossy(&out.stderr).trim()));
        }
        let data: Value = serde_json::from_slice(&out.stdout).map_err(|e| format!("cargo metadata: {e}"))?;
        Self::from(&data)
    }

    fn from(data: &Value) -> Result<Self> {
        let packages = data["packages"].as_array().ok_or("cargo metadata has no packages")?;
        let app = packages.iter().find(|p| p["id"] == data["resolve"]["root"]).ok_or("the app's Cargo.toml has no [package]")?;
        let targets = app["targets"].as_array().into_iter().flatten();
        let mut libs = targets.filter(|t| t["kind"].as_array().is_some_and(|k| k.iter().any(|k| k == "cdylib")));
        let lib = libs.next().and_then(|t| t["name"].as_str()).ok_or("the app needs crate-type = [\"cdylib\"] in the [lib] of its Cargo.toml")?;
        let library = packages.iter().find(|p| p["name"] == "chroma-multiple").and_then(|p| p["manifest_path"].as_str());
        let library = library.ok_or("the app does not depend on chroma-multiple")?;
        // El crate está en crates/chroma-multiple del repositorio y `android/` en su raíz.
        let found = Path::new(library).ancestors().skip(1).take(3).map(|d| d.join("android")).find(|d| d.join("capabilities").is_dir());
        let library = found.ok_or(format!("this version of chroma-multiple ({library}) has no Android support. Update it with: cargo update chroma-multiple"))?;
        let declared = manifest::declared(&app["metadata"])?;
        if declared.is_none() {
            println!("note: Cargo.toml has no [package.metadata.chroma-multiple.android]; the app is built without any capability (not even internet)");
        }
        Ok(Self {
            name: app["name"].as_str().unwrap_or_default().into(),
            id: app["id"].as_str().unwrap_or_default().into(),
            lib: lib.replace('-', "_"),
            target: data["target_directory"].as_str().unwrap_or_default().into(),
            library,
            declared: declared.unwrap_or_default(),
        })
    }
}

/// La biblioteca de la app para una arquitectura, en el proyecto que exporta Godot.
fn compile(app: &Path, tools: &Tools, info: &Info, abi: &Abi, release: bool, project: &Path) -> Result<()> {
    let profile = if release { "release" } else { "android-dev" };
    let (lower, upper) = (abi.triple.replace('-', "_"), abi.triple.replace('-', "_").to_uppercase());
    let mut cargo = cargo(app);
    cargo.args(["rustc", "--lib", "--profile", profile, "--target", abi.triple, "--package", &info.id]).args(env::var("CARGO_FLAGS").unwrap_or_default().split_whitespace());
    // Páginas de 16 KB: las exigen Android 15 y Google Play. Va aquí y no en `rustflags`, que RUSTFLAGS anularía.
    cargo.args(["--", "-C", "link-arg=-Wl,-z,max-page-size=16384"]);
    cargo
        .env(format!("CARGO_TARGET_{upper}_LINKER"), tools.clang(abi, "clang"))
        .env(format!("CC_{lower}"), tools.clang(abi, "clang"))
        .env(format!("CXX_{lower}"), tools.clang(abi, "clang++"))
        .env(format!("AR_{lower}"), tools.llvm_ar())
        .env("ANDROID_NDK_HOME", &tools.ndk)
        .env("ANDROID_NDK_ROOT", &tools.ndk);
    sdk_env(&mut cargo, tools);
    if !cargo.status().map_err(|e| format!("cargo does not run: {e}"))?.success() {
        return Err(format!("cargo could not build the app for {}", abi.android));
    }
    let lib = format!("lib{}.so", info.lib);
    copy(&info.target.join(abi.triple).join(profile).join(&lib), &project.join(extension_path(&app.join("godot"), &lib, abi, release)?)).map(|_| ())
}

/// Dónde espera Godot la biblioteca, según el `.gdextension` de la app.
fn extension_path(godot: &Path, lib: &str, abi: &Abi, release: bool) -> Result<String> {
    let build = if release { "release" } else { "debug" };
    for file in fs::read_dir(godot).map_err(at(godot))?.flatten().map(|f| f.path()).filter(|p| p.extension().is_some_and(|e| e == "gdextension")) {
        let text = read(&file)?;
        let entries = text.lines().filter_map(|l| l.split_once('=')).map(|(k, v)| (k.trim(), v.trim().trim_matches('"')));
        let mut paths = entries.filter(|(key, _)| key.split('.').eq(["android", build, abi.name])).filter_map(|(_, v)| v.strip_prefix("res://"));
        if let Some(path) = paths.find(|p| p.rsplit('/').next() == Some(lib)) {
            return Ok(path.into());
        }
    }
    Err(format!("no .gdextension file in the app's godot folder has the line:\n  android.{build}.{} = \"res://bin/android/{}/{lib}\"", abi.name, abi.android))
}

/// Copia del proyecto Godot de la app: la suya no se toca.
fn copy_project(app: &Path, info: &Info, work: &Path, project: &Path) -> Result<()> {
    let godot = app.join("godot");
    let mut ours: Vec<String> = [".godot", "android", "export_presets.cfg"].map(String::from).into();
    let lib = format!("lib{}.so", info.lib);
    ours.extend(ABIS.iter().flat_map(|abi| [true, false].map(|release| extension_path(&godot, &lib, abi, release))).flatten());
    let ours = |rel: &Path| ours.iter().any(|p| rel == Path::new(p));
    // La copia queda dos carpetas más adentro que `godot/`: las rutas que salen de ella se corrigen.
    let deeper = |rel: &Path, bytes: Vec<u8>| {
        if rel.extension().is_none_or(|e| e != "gdextension") {
            return bytes;
        }
        String::from_utf8_lossy(&bytes).replace("res://../", "res://../../../").into_bytes()
    };
    if sync(&godot, project, &ours, &deeper)? {
        remove(&work.join("import.ok"))?;
    }
    Ok(())
}

fn sdk_env(command: &mut Command, tools: &Tools) {
    command.env("JAVA_HOME", &tools.java).env("ANDROID_HOME", &tools.sdk).env("ANDROID_SDK_ROOT", &tools.sdk);
}

/// Plantilla de Gradle de Godot, como «Install Android Build Template» del editor, preparada para este SDK.
fn install_template(tools: &Tools, work: &Path, project: &Path) -> Result<()> {
    let (android, original) = (project.join("android"), work.join("template"));
    let (build, stamp) = (android.join("build"), android.join(".build_version"));
    let version = runtime::templates_version();
    if fs::read_to_string(&stamp).ok().as_ref() != Some(&version) {
        println!("Installing the Android build template of Godot {version} ...");
        remove(&build)?;
        fs::create_dir_all(&build).map_err(at(&build))?;
        runtime::unzip(&tools.templates.join("android_source.zip"), &build)?;
        // Los originales de lo que se cambia, para partir siempre de ellos.
        copy(&build.join("src/main/AndroidManifest.xml"), &original.join("AndroidManifest.xml"))?;
        copy(&build.join("config.gradle"), &original.join("config.gradle"))?;
        copy(&build.join("gradle.properties"), &original.join("gradle.properties"))?;
        write(&build.join(".gdignore"), "")?;
        write(&stamp, &version)?;
    }
    let config = read(&original.join("config.gradle"))?;
    let sdk = format!("\next.versions.compileSdk = {PLATFORM}\next.versions.buildTools = '{}'\n", tools.build_tools);
    write(&build.join("config.gradle"), &(config + &sdk))?;
    // Sin lo primero, el plugin de Android para Gradle instala en el SDK de la persona lo que crea que falta. Lo demás evita
    // que queden procesos con varios GB de memoria al terminar.
    let properties = read(&original.join("gradle.properties"))?;
    let ours = "\nandroid.builder.sdkDownload=false\norg.gradle.daemon=false\nkotlin.compiler.execution.strategy=in-process\n";
    write(&build.join("gradle.properties"), &(properties + ours))?;
    Ok(())
}

/// El plugin de Android del framework, compilado desde una copia de sus fuentes. Devuelve los nombres para el preset.
fn plugin(tools: &Tools, library: &Path, work: &Path, project: &Path) -> Result<Vec<String>> {
    let (source, stamp) = (work.join("plugin"), work.join("plugin.ok"));
    let output = source.join("plugins");
    let generated = |rel: &Path| rel.file_name().is_some_and(|n| ["build", ".gradle", ".kotlin", "plugins", "local.properties"].iter().any(|g| n == *g));
    let changed = sync(library, &source, &generated, &|_, bytes| bytes)?;
    once(&stamp, &tools.build_tools, changed, || {
        println!("Building the Android plugin (the first time, Gradle downloads what it needs) ...");
        remove(&output)?;
        let gradlew = project.join("android/build").join(if cfg!(windows) { "gradlew.bat" } else { "gradlew" });
        let mut gradle = Command::new(gradlew);
        gradle.arg("-p").arg(&source).args(["--no-daemon", "-Pandroid.builder.sdkDownload=false", "-Pkotlin.compiler.execution.strategy=in-process", "exportAar"]);
        sdk_env(&mut gradle, tools);
        logged(gradle.current_dir(&source), &work.join("plugin.log"))
            .map_err(|e| format!("the Android plugin was not built. If it was a network failure, run the command again: what was downloaded is kept.\n{e}"))
    })?;
    sync(&output, &project.join("android/plugins"), &|_| false, &|_, bytes| bytes)?;
    let files = fs::read_dir(&output).map_err(at(&output))?.flatten();
    Ok(files.filter_map(|f| f.file_name().to_str()?.strip_suffix(".gdap").map(String::from)).collect())
}

fn export(tools: &Tools, work: &Path, preset: &str, options: &Options, key: Option<&tools::Signing>) -> Result<PathBuf> {
    let project = &work.join("project");
    let config = editor_settings(tools, work)?;
    let godot = || {
        let mut godot = Command::new(&tools.godot);
        sdk_env(&mut godot, tools);
        godot.envs(config.iter().cloned()).arg("--headless").arg("--path").arg(project);
        godot
    };
    once(&work.join("import.ok"), "", !project.join(".godot/extension_list.cfg").is_file(), || {
        println!("Importing the project ...");
        // La primera importación de un proyecto puede cerrarse mal aunque deje todo listo: se repite una vez.
        let import = || logged(godot().arg("--import"), &work.join("import.log"));
        import().or_else(|_| import()).map_err(|e| format!("Godot could not import the project.\n{e}"))
    })?;

    println!("Exporting (the first time, Gradle downloads what it needs) ...");
    let out = work.join(if options.aab { "app.aab" } else { "app.apk" });
    remove(&out)?;
    let log = work.join("export.log");
    let mut export = godot();
    export.arg(if options.release { "--export-release" } else { "--export-debug" }).arg(preset).arg(&out);
    if let Some(key) = key {
        // Absoluta: Godot no se ejecuta en la carpeta de la persona.
        export.env("GODOT_ANDROID_KEYSTORE_RELEASE_PATH", &key.path);
    }
    let result = logged(&mut export, &log);
    // Godot puede terminar bien sin haber exportado, y al revés: manda el archivo y lo que diga el registro.
    let text = String::from_utf8_lossy(&fs::read(&log).unwrap_or_default()).into_owned();
    if !out.is_file() || text.contains("ERROR:") {
        return Err(format!("Godot could not export the app.\n{}", result.err().unwrap_or_else(|| tail(&log))));
    }
    Ok(out)
}

/// Configuración propia del editor de Godot (SDK, JDK y clave de pruebas) y las variables que lo mandan a usarla.
fn editor_settings(tools: &Tools, work: &Path) -> Result<Vec<(&'static str, OsString)>> {
    let keystore = work.join("debug.keystore");
    if !keystore.is_file() {
        let mut keytool = Command::new(tools.java_bin("keytool"));
        keytool.args(["-genkeypair", "-alias", "androiddebugkey", "-storepass", "android", "-keypass", "android", "-keyalg", "RSA", "-keysize", "2048"]);
        keytool.args(["-validity", "10000", "-dname", "CN=Android Debug,O=Android,C=US", "-keystore"]).arg(&keystore);
        logged(&mut keytool, &work.join("keytool.log")).map_err(|e| format!("the debug key was not created.\n{e}"))?;
    }
    let home = work.join("editor");
    // Dónde busca Godot su configuración en cada sistema.
    let (folder, vars) = if cfg!(windows) {
        (home.join("Godot"), vec!["APPDATA", "LOCALAPPDATA"])
    } else if cfg!(target_os = "macos") {
        (home.join("Library/Application Support/Godot"), vec!["HOME"])
    } else {
        (home.join("godot"), vec!["XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_CACHE_HOME"])
    };
    let quoted = |path: &Path| format!("{:?}", path.display().to_string().replace('\\', "/"));
    let settings = format!(
        "[gd_resource type=\"EditorSettings\" format=3]\n\n[resource]\n\
         export/android/java_sdk_path = {}\nexport/android/android_sdk_path = {}\n\
         export/android/debug_keystore = {}\nexport/android/debug_keystore_user = \"androiddebugkey\"\nexport/android/debug_keystore_pass = \"android\"\n\
         export/android/shutdown_adb_on_exit = false\n",
        quoted(&tools.java),
        quoted(&tools.sdk),
        quoted(&keystore)
    );
    let version: String = runtime::templates_version().split('.').take(2).collect::<Vec<_>>().join(".");
    write(&folder.join(format!("editor_settings-{version}.tres")), &settings)?;
    let mut vars: Vec<(&str, OsString)> = vars.into_iter().map(|v| (v, home.clone().into())).collect();
    // Con otro HOME (macOS), Gradle volvería a descargar todo dentro de cada app.
    if env::var_os("GRADLE_USER_HOME").is_none()
        && let Some(home) = env::home_dir()
    {
        vars.push(("GRADLE_USER_HOME", home.join(".gradle").into()));
    }
    Ok(vars)
}

/// El preset de Android de la app, dentro de su `export_presets.cfg`.
struct Preset<'a> {
    before: &'a str,
    text: &'a str,
    after: &'a str,
    name: String,
    /// Identificador de la app.
    id: String,
}

impl<'a> Preset<'a> {
    /// De los presets de Android, el que ya usa Gradle y exporta en este formato; si no hay, el más parecido.
    fn find(file: &'a str, aab: bool) -> Result<Self> {
        let mut starts: Vec<usize> = file.match_indices("[preset.").map(|(i, _)| i).collect();
        starts.retain(|&i| !file[i..].lines().next().unwrap_or("").contains(".options"));
        let ends = starts.iter().skip(1).copied().chain([file.len()]);
        let has = |text: &str, line: &str| text.lines().any(|l| l == line);
        let format = format!("gradle_build/export_format={}", if aab { 1 } else { 0 });
        let presets = starts.iter().copied().zip(ends).map(|(a, b)| (a, b, &file[a..b])).filter(|(_, _, t)| has(t, "platform=\"Android\""));
        let best = presets.min_by_key(|(_, _, t)| (!has(t, "gradle_build/use_gradle_build=true"), !has(t, &format)));
        let (start, end, text) = best.ok_or("godot/export_presets.cfg has no Android preset")?;
        let get = |key: &str| {
            let value = text.lines().find_map(|l| l.strip_prefix(key)?.strip_prefix('=')).map(|v| v.trim_matches('"').to_string());
            value.ok_or(format!("the Android preset of godot/export_presets.cfg has no {key}"))
        };
        Ok(Self { before: &file[..start], text, after: &file[end..], name: get("name")?, id: get("package/unique_name")? })
    }

    /// El archivo con el preset de esta compilación: siempre con Gradle y con el plugin; sin él no funciona nada del dispositivo.
    fn configured(&self, abis: &[&Abi], aab: bool, plugins: &[String]) -> String {
        let mut set: Vec<(String, String)> = vec![
            ("gradle_build/use_gradle_build".into(), "true".into()),
            ("gradle_build/export_format".into(), if aab { "1" } else { "0" }.into()),
            ("package/signed".into(), "true".into()),
        ];
        for arch in ["armeabi-v7a", "arm64-v8a", "x86", "x86_64"] {
            set.push((format!("architectures/{arch}"), abis.iter().any(|a| a.android == arch).to_string()));
        }
        set.extend(plugins.iter().map(|p| (format!("plugins/{p}"), "true".into())));
        let ours = |line: &str| line.split_once('=').is_some_and(|(k, _)| set.iter().any(|(s, _)| s == k));
        let mut text: String = self.text.lines().filter(|l| !ours(l)).map(|l| format!("{l}\n")).collect();
        text.truncate(text.trim_end().len());
        set.iter().for_each(|(k, v)| text += &format!("\n{k}={v}"));
        format!("{}{text}\n\n{}", self.before, self.after)
    }
}

/// `chroma multiple run --android`.
pub fn run(app: &Path, serial: Option<&str>, compile: bool) -> Result<()> {
    let tools = tools::find(app, &[])?;
    let id = Preset::find(&read(&app.join("godot").join("export_presets.cfg"))?, false)?.id;
    let serial = device(&adb(&tools, None, &["devices"])?, serial)?;
    let cpu = adb(&tools, Some(&serial), &["shell", "getprop", "ro.product.cpu.abi"])?;
    let abi = ABIS.iter().find(|a| a.android == cpu.trim()).ok_or(format!("{serial} is {}; apps run on arm64-v8a and x86_64 only", cpu.trim()))?;
    let options = Options { abis: Some(vec![abi]), ..Options::default() };
    let file = if compile { build(app, &options)? } else { app.join("dist").join(file_name(&Info::read(app)?.name, &options)) };
    let path = file.to_str().filter(|_| file.is_file()).ok_or(format!("{} does not exist; run without --no-build", file.display()))?;
    println!("Installing on {serial} ...");
    adb(&tools, Some(&serial), &["install", "-r", "-t", path]).map_err(|e| {
        if e.contains("INSTALL_FAILED_UPDATE_INCOMPATIBLE") {
            format!("{id} is already on {serial}, signed with another key. Remove it (its data is lost) and run again:\n  \"{}\" -s {serial} uninstall {id}", tools.adb().display())
        } else {
            e
        }
    })?;
    let started = adb(&tools, Some(&serial), &["shell", "am", "start", "-n", &format!("{id}/com.godot.game.GodotAppLauncher")])?;
    if started.contains("Error") {
        return Err(format!("the app was installed but did not open: {}", started.trim()));
    }
    println!("{id} is open on {serial}. Its messages: \"{}\" -s {serial} logcat -s godot", tools.adb().display());
    Ok(())
}

/// Qué dispositivo usar, de lo que responde `adb devices`.
fn device(list: &str, wanted: Option<&str>) -> Result<String> {
    let devices: Vec<(&str, &str)> = list.lines().skip_while(|l| !l.starts_with("List of devices")).skip(1).filter_map(|l| l.split_once('\t')).collect();
    let ready: Vec<&str> = devices.iter().filter(|(_, state)| state.trim() == "device").map(|(serial, _)| *serial).collect();
    let all = || devices.iter().map(|(serial, state)| format!("\n  {serial}  {}", state.trim())).collect::<String>();
    match (wanted, &ready[..]) {
        (Some(w), _) if ready.contains(&w) => Ok(w.into()),
        (Some(w), _) => Err(format!("the device {w} is not ready. adb sees:{}", if devices.is_empty() { " none".into() } else { all() })),
        (None, [one]) => Ok(one.to_string()),
        (None, []) if devices.is_empty() => {
            Err("no Android device is connected. Connect a phone with USB debugging on (Settings > Developer options), or start an emulator.".into())
        }
        (None, []) => Err(format!("no device is ready. If it says unauthorized, accept the question on its screen:{}", all())),
        (None, _) => Err(format!("several devices are connected; choose one with --device:{}", all())),
    }
}

fn adb(tools: &Tools, serial: Option<&str>, args: &[&str]) -> Result<String> {
    let mut adb = Command::new(tools.adb());
    if let Some(serial) = serial {
        adb.args(["-s", serial]);
    }
    let out = adb.args(args).output().map_err(|e| format!("adb does not run: {e}"))?;
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    if out.status.success() { Ok(text) } else { Err(format!("adb {} failed: {}", args[0], text.trim())) }
}

fn at<E: std::fmt::Display>(path: &Path) -> impl Fn(E) -> String {
    move |e| format!("{}: {e}", path.display())
}

fn read(path: &Path) -> Result<String> {
    fs::read_to_string(path).map_err(at(path))
}

/// Escribe solo si cambia: así Godot y Gradle no rehacen trabajo. Dice si cambió.
fn write(path: &Path, contents: impl AsRef<[u8]>) -> Result<bool> {
    let contents = contents.as_ref();
    if fs::read(path).is_ok_and(|old| old == contents) {
        return Ok(false);
    }
    fs::create_dir_all(path.parent().unwrap_or(path)).and_then(|()| fs::write(path, contents)).map_err(at(path))?;
    Ok(true)
}

fn copy(from: &Path, to: &Path) -> Result<bool> {
    write(to, fs::read(from).map_err(at(from))?)
}

fn remove(path: &Path) -> Result<()> {
    let done = if path.is_dir() { fs::remove_dir_all(path) } else { fs::remove_file(path) };
    done.or_else(|e| if e.kind() == std::io::ErrorKind::NotFound { Ok(()) } else { Err(e) }).map_err(at(path))
}

/// Qué archivos no toca `sync`, por su ruta dentro de la carpeta.
type Skip<'a> = &'a dyn Fn(&Path) -> bool;
type Edit<'a> = &'a dyn Fn(&Path, Vec<u8>) -> Vec<u8>;

/// Deja `to` igual que `from`: copia lo que cambió (pasado por `edit`) y borra lo que ya no está. Dice si cambió algo.
fn sync(from: &Path, to: &Path, skip: Skip, edit: Edit) -> Result<bool> {
    fn copy_in(from: &Path, to: &Path, rel: &Path, skip: Skip, edit: Edit) -> Result<bool> {
        let mut changed = false;
        for rel in inside(from, rel)?.into_iter().filter(|rel| !skip(rel)) {
            let path = from.join(&rel);
            changed |= if path.is_dir() { copy_in(from, to, &rel, skip, edit)? } else { write(&to.join(&rel), edit(&rel, fs::read(&path).map_err(at(&path))?))? };
        }
        Ok(changed)
    }
    fn clean(from: &Path, to: &Path, rel: &Path, skip: Skip) -> Result<bool> {
        let mut changed = false;
        for rel in inside(to, rel)?.into_iter().filter(|rel| !skip(rel)) {
            let path = to.join(&rel);
            // Godot escribe `x.import` y `x.uid` junto a cada recurso.
            let beside = rel.extension().is_some_and(|e| e == "import" || e == "uid") && from.join(rel.with_extension("")).exists();
            if path.is_dir() {
                changed |= clean(from, to, &rel, skip)?;
                // Solo se va si quedó vacía.
                let _ = fs::remove_dir(&path);
            } else if !beside && !from.join(&rel).is_file() {
                remove(&path)?;
                changed = true;
            }
        }
        Ok(changed)
    }
    fs::create_dir_all(to).map_err(at(to))?;
    // Primero se limpia: donde había una carpeta puede venir ahora un archivo.
    let cleaned = clean(from, to, Path::new(""), skip)?;
    Ok(copy_in(from, to, Path::new(""), skip, edit)? || cleaned)
}

/// Lo que hay en `root/rel`, con la ruta desde `root`.
fn inside(root: &Path, rel: &Path) -> Result<Vec<PathBuf>> {
    let dir = root.join(rel);
    let entries = fs::read_dir(&dir).map_err(at(&dir))?;
    entries.map(|e| e.map(|e| rel.join(e.file_name())).map_err(at(&dir))).collect()
}

/// Hace un paso solo si cambió algo o si la última vez no terminó. `key`: de qué más depende.
fn once(stamp: &Path, key: &str, changed: bool, step: impl FnOnce() -> Result<()>) -> Result<()> {
    if !changed && fs::read_to_string(stamp).is_ok_and(|k| k == key) {
        return Ok(());
    }
    remove(stamp)?;
    step()?;
    write(stamp, key).map(|_| ())
}

/// Ejecuta con la salida en un archivo; si falla, el error trae el final. (A un archivo y no a una tubería: `adb` y Gradle
/// dejan procesos vivos que la mantendrían abierta.)
fn logged(command: &mut Command, log: &Path) -> Result<()> {
    let file = fs::File::create(log).map_err(at(log))?;
    let copy = file.try_clone().map_err(at(log))?;
    let status = command.stdin(std::process::Stdio::null()).stdout(file).stderr(copy).status();
    let status = status.map_err(|e| format!("{}: {e}", command.get_program().display()))?;
    if status.success() { Ok(()) } else { Err(tail(log)) }
}

fn tail(log: &Path) -> String {
    let text = String::from_utf8_lossy(&fs::read(log).unwrap_or_default()).into_owned();
    let lines: Vec<&str> = text.lines().collect();
    format!("{}\nFull log: {}", lines[lines.len().saturating_sub(30)..].join("\n"), log.display())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn metadata_takes_the_flags_that_choose_the_framework() {
        assert_eq!(metadata_flags("--offline --features a/b --config patch.x.path='/y' -v"), ["--offline", "--config", "patch.x.path='/y'"]);
        assert_eq!(metadata_flags("--config=net.offline=true --release --config"), ["--config=net.offline=true", "--config"]);
        assert!(metadata_flags("").is_empty());
    }

    #[test]
    fn preset_is_chosen_by_what_it_does_and_the_others_stay() {
        let preset = |n: u8, name: &str, platform: &str, options: &str| {
            format!("[preset.{n}]\n\nname=\"{name}\"\nplatform=\"{platform}\"\n\n[preset.{n}.options]\n\npackage/unique_name=\"a.b\"\narchitectures/x86=true\n{options}\n\n")
        };
        let gradle = |format: u8| format!("gradle_build/use_gradle_build=true\ngradle_build/export_format={format}");
        // Los tres presets de las apps anteriores: sin Gradle, AAB y APK con Gradle.
        let file = [
            preset(0, "Web", "Web", ""),
            preset(1, "Android", "Android", "gradle_build/use_gradle_build=false\ngradle_build/export_format=0"),
            preset(2, "Bundle", "Android", &gradle(1)),
            preset(3, "Phone", "Android", &gradle(0)),
        ];
        let name = |file: &str, aab| Preset::find(file, aab).map(|p| p.name).unwrap_or_default();
        let all = file.concat();
        assert_eq!((name(&all, false).as_str(), name(&all, true).as_str()), ("Phone", "Bundle"));
        assert_eq!(name(&file[..2].concat(), true), "Android");
        assert!(Preset::find(&file[0], false).is_err());

        let out = Preset::find(&all, true).unwrap().configured(&[&ABIS[0]], true, &["Extra".into()]);
        assert!(out.starts_with(&file[..2].concat()) && out.ends_with(&file[3]), "{out}");
        let ours = Preset::find(&out, true).unwrap();
        for line in ["architectures/arm64-v8a=true", "architectures/x86=false", "architectures/x86_64=false", "gradle_build/export_format=1", "plugins/Extra=true"] {
            assert_eq!(ours.text.lines().filter(|l| *l == line).count(), 1, "{line}: {out}");
        }
        assert_eq!(ours.configured(&[&ABIS[0]], true, &["Extra".into()]), out);
    }

    #[test]
    fn device_is_never_guessed() {
        let list = |body: &str| format!("* daemon started successfully\nList of devices attached\n{body}\n");
        assert_eq!(device(&list("A1\tdevice\nB2\toffline"), None).as_deref(), Ok("A1"));
        assert_eq!(device(&list("A1\tdevice\nB2\tdevice"), Some("B2")).as_deref(), Ok("B2"));
        for (body, wanted, says) in [("", None, "no Android device"), ("A1\tunauthorized", None, "accept"), ("A1\tdevice\nB2\tdevice", None, "--device"), ("A1\tdevice", Some("C3"), "C3 is not ready")] {
            let error = device(&list(body), wanted).unwrap_err();
            assert!(error.contains(says), "{error}");
        }
    }
}
