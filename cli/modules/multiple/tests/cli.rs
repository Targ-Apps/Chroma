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
        self.cli_with(&[], args)
    }

    /// Igual, con variables de entorno. Nada de lo que tenga configurado la máquina llega a la prueba.
    fn cli_with(&self, vars: &[(&str, &str)], args: &[&str]) -> (bool, String) {
        let mut command = Command::new(env!("CARGO_BIN_EXE_chroma-multiple"));
        for name in ["JAVA_HOME", "ANDROID_HOME", "ANDROID_SDK_ROOT", "ANDROID_NDK_HOME", "ANDROID_NDK_ROOT", "CHROMA_MULTIPLE_TEMPLATES", "XDG_DATA_HOME", "CARGO_FLAGS"] {
            command.env_remove(name);
        }
        for name in ["PATH", "USER", "PASSWORD"] {
            command.env_remove(format!("GODOT_ANDROID_KEYSTORE_RELEASE_{name}"));
        }
        let out = command
            .args(args)
            .current_dir(&self.0)
            .env("HOME", self.0.join("person"))
            .env("PATH", format!("{}:/usr/bin:/bin", self.0.join("bin").display()))
            .env("CHROMA_MULTIPLE_HOME", self.0.join("home"))
            .env("CATALOG_FORM", "phone")
            .env("CHROMA_CLI", "test")
            .env_remove("CHROMA_MULTIPLE_GODOT_VERSION")
            .envs(vars.iter().map(|(name, value)| (name, value.replace("@", self.0.to_str().unwrap()))))
            .output()
            .unwrap();
        (out.status.success(), format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)))
    }

    fn script(&self, name: &str, body: &str) {
        let path = self.0.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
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
    assert!(read("Cargo.toml").contains("[package.metadata.chroma-multiple.android]\ncapabilities = [\"internet\"]"));
    // Los permisos salen solo de `capabilities`: ninguna casilla del preset está marcada.
    assert!(!read("godot/export_presets.cfg").lines().any(|l| l.starts_with("permissions/") && l.ends_with("=true")));
    assert!(read("godot/project.godot").contains("config/name=\"Mi App\""));
    for file in ["Cargo.toml", ".gitignore", "src/lib.rs", "godot/project.godot", "godot/app.tscn", "godot/app.gdextension", "godot/export_presets.cfg", "godot/icon.svg"] {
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

/// Variables con todas las herramientas de mentira; `@` es la carpeta de la prueba.
const TOOLS: [(&str, &str); 4] = [("JAVA_HOME", "@/jdk"), ("ANDROID_HOME", "@/sdk"), ("ANDROID_NDK_HOME", "@/ndk"), ("CHROMA_MULTIPLE_TEMPLATES", "@/templates")];

impl Sandbox {
    fn write(&self, name: &str, text: &str) {
        let path = self.0.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn read(&self, name: &str) -> String {
        fs::read_to_string(self.0.join(name)).unwrap_or_else(|e| panic!("{name}: {e}"))
    }

    fn jdk(&self, dir: &str, version: &str) {
        let home = self.0.join(dir);
        self.script(&format!("{dir}/bin/java"), &format!("echo '    java.home = {}' >&2; echo '    java.version = {version}' >&2", home.display()));
        self.script(&format!("{dir}/bin/javac"), "");
        // Crea la clave de pruebas y solo abre la de publicación con su contraseña.
        self.script(
            &format!("{dir}/bin/keytool"),
            "case \"$1\" in -genkeypair) for f; do :; done; echo key >\"$f\" ;; *) [ \"$GODOT_ANDROID_KEYSTORE_RELEASE_PASSWORD\" = secret ] || { echo 'keytool error: password was incorrect'; exit 1; } ;; esac",
        );
    }

    fn sdk(&self, dir: &str) {
        self.script(&format!("{dir}/platform-tools/adb"), "echo \"adb $*\" >>\"$HOME/calls\"; case \"$*\" in devices) printf 'List of devices attached\\n'; cat \"$HOME/devices\" ;; *getprop*) echo x86_64 ;; esac");
        self.write(&format!("{dir}/platforms/android-36/android.jar"), "");
        self.write(&format!("{dir}/build-tools/36.1.0/zipalign"), "");
        self.write(&format!("{dir}/build-tools/9.0.0/zipalign"), "");
    }

    fn ndk(&self, dir: &str, version: &str) {
        self.write(&format!("{dir}/source.properties"), &format!("Pkg.Desc = Android NDK\nPkg.Revision = {version}\n"));
        let host = if cfg!(target_os = "macos") { "darwin-x86_64" } else { "linux-x86_64" };
        for name in ["aarch64-linux-android24-clang", "x86_64-linux-android24-clang", "llvm-ar"] {
            self.script(&format!("{dir}/toolchains/llvm/prebuilt/{host}/bin/{name}"), "");
        }
    }

    /// Todas las herramientas son scripts que anotan cómo se las llamó en `person/calls`.
    fn android(&self) {
        fs::create_dir_all(self.0.join("person")).unwrap();
        self.jdk("jdk", "17.0.21");
        self.sdk("sdk");
        self.ndk("ndk", "27.0.12077973");
        self.write("templates/version.txt", "4.6.stable\n");
        self.write("templates/android_source.zip", "");
        for triple in ["aarch64-linux-android", "x86_64-linux-android"] {
            fs::create_dir_all(self.0.join("rust/lib/rustlib").join(triple).join("lib")).unwrap();
        }
        self.script("bin/rustc", &format!("echo {}", self.0.join("rust").display()));
        self.script(
            "bin/cargo",
            "[ \"$1\" = metadata ] && exec cat metadata.json\necho \"cargo $*\" >>\"$HOME/calls\"\n[ \"$1\" = rustc ] || exit 0\n\
             mkdir -p \"target/$6/$4\"; echo \"$6 $4\" >\"target/$6/$4/libapp.so\"\n\
             echo \"linker $CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER$CARGO_TARGET_X86_64_LINUX_ANDROID_LINKER\" >>\"$HOME/calls\"",
        );
        // `unzip` entrega la plantilla de Gradle; su `gradlew` hace de Gradle.
        self.script("bin/unzip", &format!("cp -R {}/. \"$5\"", self.0.join("source").display()));
        self.write(
            "source/src/main/AndroidManifest.xml",
            "<manifest>\n    <application\n        android:label=\"x\">\n        <activity android:configChanges=\"locale\" />\n    </application>\n</manifest>\n",
        );
        self.write("source/config.gradle", "ext.versions = [compileSdk: 35, buildTools: '35.0.1']\n");
        self.write("source/gradle.properties", "android.useAndroidX=true\n");
        self.script("source/gradlew", "echo \"gradle $* JAVA_HOME=$JAVA_HOME ANDROID_HOME=$ANDROID_HOME\" >>\"$HOME/calls\"; mkdir -p \"$2/plugins\"; echo aar >\"$2/plugins/Plug-1.aar\"; echo >\"$2/plugins/Plug.gdap\"");
        self.script(
            "godot",
            "[ \"$1\" = --version ] && { echo 4.6.stable.fake; exit; }\necho \"godot $* CONFIG=$XDG_CONFIG_HOME\" >>\"$HOME/calls\"\n\
             case \"$4\" in --import) mkdir -p \"$3/.godot\"; echo >\"$3/.godot/extension_list.cfg\" ;; *) echo app >\"$6\" ;; esac",
        );
        let (ok, out) = self.cli(&["install", "--from", "godot"]);
        assert!(ok, "{out}");

        self.write("framework/crates/chroma-multiple/Cargo.toml", "name = \"chroma-multiple\"");
        self.write("framework/android/code.kt", "v1");
        for name in ["internet", "location"] {
            self.write(&format!("framework/android/capabilities/{name}.xml"), &format!("    <uses-permission android:name=\"{name}\" />\n"));
        }
        self.write("framework/android/links.xml", "        <activity-alias name=\"__SCHEME__\" hosts=\"__HOSTS_CSV__\">\n__HOST_FILTER__\n        </activity-alias>\n");
        assert!(self.cli(&["new", "app", "--library", "framework/crates/chroma-multiple"]).0);
        self.declare(r#"{ "capabilities": ["internet"] }"#);
    }

    /// Lo que `cargo metadata` dirá de la app.
    fn declare(&self, android: &str) {
        let root = self.0.display();
        self.write(
            "app/metadata.json",
            &format!(
                r#"{{ "packages": [
                    {{ "id": "lib", "name": "chroma-multiple", "manifest_path": "{root}/framework/crates/chroma-multiple/Cargo.toml", "targets": [], "metadata": null }},
                    {{ "id": "app", "name": "app", "manifest_path": "{root}/app/Cargo.toml", "targets": [{{ "name": "app", "kind": ["cdylib"] }}],
                       "metadata": {{ "chroma-multiple": {{ "android": {android} }} }} }}],
                  "resolve": {{ "root": "app" }}, "target_directory": "{root}/app/target" }}"#
            ),
        );
    }

    /// Las llamadas a las herramientas desde la última vez.
    fn calls(&self) -> String {
        let calls = fs::read_to_string(self.0.join("person/calls")).unwrap_or_default();
        let _ = fs::remove_file(self.0.join("person/calls"));
        calls.replace(self.0.to_str().unwrap(), "@")
    }
}

const MANIFEST: &str = "app/build/android/project/android/build/src/main/AndroidManifest.xml";

#[test]
fn android_tools_are_found_in_order() {
    let s = Sandbox::new("tools");
    s.android();
    let has = |vars: &[(&str, &str)], path: &str| {
        let (ok, out) = s.cli_with(vars, &["android"]);
        assert!(ok && out.contains(&format!("{}\n", s.0.join(path).display())), "{path}: {out}");
        out
    };
    let out = has(&TOOLS, "jdk");
    assert!(out.contains("from JAVA_HOME") && out.contains("36.1.0") && out.contains("only --release needs it"), "{out}");

    // Sin variables: el `java` del PATH, y las carpetas de siempre para lo demás.
    s.jdk("other", "21.0.1");
    std::os::unix::fs::symlink(s.0.join("other/bin/java"), s.0.join("bin/java")).unwrap();
    let (sdk, templates) = if cfg!(target_os = "macos") { ("person/Library/Android/sdk", "person/Library/Application Support/Godot") } else { ("person/Android/Sdk", "person/.local/share/godot") };
    s.sdk(sdk);
    for version in ["9.0.1", "27.0.12077973", "27.0.9"] {
        s.ndk(&format!("{sdk}/ndk/{version}"), version);
    }
    let templates = format!("{templates}/export_templates/4.6.stable");
    s.write(&format!("{templates}/version.txt"), "4.6.stable");
    s.write(&format!("{templates}/android_source.zip"), "");
    for path in ["other", sdk, &format!("{sdk}/ndk/27.0.12077973"), &templates] {
        has(&[], path);
    }

    // El segundo nombre de cada variable solo vale si falta el primero; una vacía no cuenta.
    s.sdk("sdk2");
    s.ndk("ndk2", "28.0.1");
    has(&[("ANDROID_SDK_ROOT", "@/sdk2"), ("ANDROID_NDK_ROOT", "@/ndk2")], "sdk2");
    has(&[("ANDROID_HOME", ""), ("ANDROID_SDK_ROOT", "@/sdk2"), ("ANDROID_NDK_ROOT", "@/ndk2")], "ndk2");
    has(&[("ANDROID_HOME", "@/sdk"), ("ANDROID_SDK_ROOT", "@/sdk2"), ("ANDROID_NDK_ROOT", "@/ndk2")], "sdk");
    has(&[("ANDROID_NDK_HOME", "@/ndk"), ("ANDROID_NDK_ROOT", "@/ndk2")], "ndk");
}

#[test]
fn each_missing_android_tool_says_how_to_get_it() {
    let s = Sandbox::new("missing");
    s.android();
    s.jdk("jdk11", "11.0.2");
    s.jdk("jdk25", "25");
    s.jdk("jre", "17.0.1");
    fs::remove_file(s.0.join("jre/bin/javac")).unwrap();
    s.ndk("ndk26", "26.1.10909125");
    s.sdk("newer");
    fs::rename(s.0.join("newer/platforms/android-36"), s.0.join("newer/platforms/android-37.0")).unwrap();
    s.sdk("old");
    fs::remove_dir_all(s.0.join("old/build-tools/36.1.0")).unwrap();
    s.write("templates45/version.txt", "4.5.stable");
    s.write("templates45/android_source.zip", "");
    for (name, value, says) in [
        ("JAVA_HOME", "@/jdk11", "Java 11.0.2 (JAVA_HOME"),
        ("JAVA_HOME", "@/jdk25", "too new"),
        ("JAVA_HOME", "@/jre", "no compiler"),
        ("JAVA_HOME", "@/nope", "no working bin/java"),
        ("ANDROID_HOME", "@/nope", "\"platform-tools\" \"platforms;android-36\" \"build-tools;36.0.0\""),
        ("ANDROID_HOME", "@/newer", "installed: android-37.0; the build uses exactly android-36"),
        ("ANDROID_HOME", "@/old", "sdkmanager \"build-tools;36.0.0\""),
        ("ANDROID_NDK_HOME", "@/ndk26", "NDK 26.1.10909125"),
        ("ANDROID_NDK_HOME", "@/sdk", "is not an NDK"),
        ("CHROMA_MULTIPLE_TEMPLATES", "@/templates45", "are for Godot 4.5.stable, not 4.6.stable"),
        ("CHROMA_MULTIPLE_TEMPLATES", "@/nope", "Godot_v4.6-stable_export_templates.tpz"),
    ] {
        let vars: Vec<_> = TOOLS.iter().map(|&(n, v)| (n, if n == name { value } else { v })).collect();
        let (ok, out) = s.cli_with(&vars, &["android"]);
        assert!(!ok && out.contains(says) && out.contains("1 of "), "{name}={value}: {out}");
        let (ok, out) = s.cli_with(&vars, &["build", "app", "--android"]);
        assert!(!ok && out.contains(says) && out.contains("chroma multiple android"), "{name}={value}: {out}");
    }
    fs::remove_dir_all(s.0.join("rust/lib/rustlib/x86_64-linux-android")).unwrap();
    let (ok, out) = s.cli_with(&TOOLS, &["android"]);
    assert!(!ok && out.contains("rustup target add x86_64-linux-android"), "{out}");
    // Nada de esto llegó a compilar.
    assert_eq!(s.calls(), "");
    assert!(!s.0.join("app/build").exists());
}

#[test]
fn android_build_passes_the_tools_and_repeats_only_what_changed() {
    let s = Sandbox::new("android");
    s.android();
    s.write("app/godot/data/old.txt", "old");
    let build = |args: &[&str]| {
        let (ok, out) = s.cli_with(&TOOLS, &[&["build", "app", "--android"], args].concat());
        assert!(ok, "{out}");
        s.calls()
    };
    let calls = build(&[]);
    let expected = "cargo build\n\
        cargo rustc --lib --profile android-dev --target aarch64-linux-android --package app -- -C link-arg=-Wl,-z,max-page-size=16384\n\
        linker @/ndk/toolchains/llvm/prebuilt/HOST/bin/aarch64-linux-android24-clang\n\
        cargo rustc --lib --profile android-dev --target x86_64-linux-android --package app -- -C link-arg=-Wl,-z,max-page-size=16384\n\
        linker @/ndk/toolchains/llvm/prebuilt/HOST/bin/x86_64-linux-android24-clang\n\
        gradle -p @/app/build/android/plugin --no-daemon -Pandroid.builder.sdkDownload=false -Pkotlin.compiler.execution.strategy=in-process exportAar JAVA_HOME=@/jdk ANDROID_HOME=@/sdk\n\
        godot --headless --path @/app/build/android/project --import CONFIG=@/app/build/android/editor\n\
        godot --headless --path @/app/build/android/project --export-debug Android @/app/build/android/app.apk CONFIG=@/app/build/android/editor\n";
    let host = if cfg!(target_os = "macos") { "darwin-x86_64" } else { "linux-x86_64" };
    if cfg!(target_os = "linux") {
        assert_eq!(calls, expected.replace("HOST", host));
        let settings = s.read("app/build/android/editor/godot/editor_settings-4.6.tres");
        for (key, value) in [("java_sdk_path", "@/jdk"), ("android_sdk_path", "@/sdk"), ("debug_keystore", "@/app/build/android/debug.keystore")] {
            assert!(settings.contains(&format!("export/android/{key} = \"{}\"", value.replace('@', s.0.to_str().unwrap()))), "{settings}");
        }
    }
    assert_eq!(s.read("app/dist/app-debug.apk"), "app\n");
    assert_eq!(s.read("app/build/android/project/bin/android/arm64-v8a/libapp.so"), "aarch64-linux-android android-dev\n");
    assert!(s.read("app/build/android/project/app.gdextension").contains("\"res://../../../target/debug/libapp.so\""));
    assert!(s.read("app/build/android/project/export_presets.cfg").contains("plugins/Plug=true"));
    // El SDK se usa como está: compila con lo instalado y Gradle no puede añadir nada.
    let gradle = "app/build/android/project/android/build";
    assert!(s.read(&format!("{gradle}/config.gradle")).ends_with("ext.versions.compileSdk = 36\next.versions.buildTools = '36.1.0'\n"));
    assert!(s.read(&format!("{gradle}/gradle.properties")).contains("\nandroid.builder.sdkDownload=false\norg.gradle.daemon=false\n"));
    // El proyecto de la persona no cambia.
    assert!(!s.0.join("app/godot/android").exists() && !s.0.join("app/godot/bin").exists());
    let manifest = s.read(MANIFEST);
    assert!(manifest.contains("fontScale") && manifest.contains("\n    <uses-permission android:name=\"internet\" />\n    <application"), "{manifest}");

    // Repetir: ni plugin ni importación, y el mismo manifiesto.
    let calls = build(&["--abis", "x86_64"]);
    assert!(!calls.contains("gradle") && !calls.contains("--import") && !calls.contains("aarch64") && calls.contains("--export-debug"), "{calls}");
    assert_eq!(s.read(MANIFEST), manifest);
    assert!(s.read("app/build/android/project/export_presets.cfg").contains("architectures/arm64-v8a=false"));

    // Lo que cambia se rehace; lo que se quita, desaparece.
    s.declare(r#"{ "capabilities": ["location"], "links": { "scheme": "myapp", "hosts": ["a.example.com", "b.example.com"] } }"#);
    s.write("framework/android/code.kt", "v2");
    fs::remove_dir_all(s.0.join("app/godot/data")).unwrap();
    let calls = build(&[]);
    assert!(calls.contains("gradle") && calls.contains("--import"), "{calls}");
    assert!(!s.0.join("app/build/android/project/data").exists());
    let linked = s.read(MANIFEST);
    assert!(!linked.contains("\"internet\"") && linked.contains("\"location\""), "{linked}");
    assert!(linked.contains("name=\"myapp\" hosts=\"a.example.com,b.example.com\"") && !linked.contains("__"), "{linked}");
    assert!(linked.matches("autoVerify").count() == 1 && linked.contains("android:scheme=\"https\" android:host=\"b.example.com\""), "{linked}");
    s.declare(r#"{ "capabilities": ["internet"] }"#);
    build(&[]);
    assert_eq!(s.read(MANIFEST), manifest);

    // Los nombres salen de la app: otro archivo .gdextension y otra carpeta para sus bibliotecas.
    let extension = s.read("app/godot/app.gdextension").replace("res://bin/android/x86_64/", "res://native/");
    fs::remove_file(s.0.join("app/godot/app.gdextension")).unwrap();
    s.write("app/godot/other.gdextension", &extension);
    build(&["--abis", "x86_64"]);
    assert_eq!(s.read("app/build/android/project/native/libapp.so"), "x86_64-linux-android android-dev\n");
    assert!(!s.0.join("app/build/android/project/app.gdextension").exists());
    s.write("app/godot/other.gdextension", "[libraries]\n");
    let (ok, out) = s.cli_with(&TOOLS, &["build", "app", "--android"]);
    assert!(!ok && out.contains("android.debug.arm64 = \"res://bin/android/arm64-v8a/libapp.so\""), "{out}");
    s.calls();

    for (table, says) in [
        (r#"{ "capabilities": ["camera"] }"#, "unknown capability \"camera\" (valid: internet, location)"),
        (r#"{ "links": { "scheme": "https" } }"#, "not a valid link scheme"),
        (r#"{ "links": { "scheme": "a", "hosts": ["https://a.com"] } }"#, "not a valid host"),
    ] {
        s.declare(table);
        let (ok, out) = s.cli_with(&TOOLS, &["build", "app", "--android"]);
        assert!(!ok && out.contains(says), "{out}");
        assert!(!s.calls().contains("cargo"), "se avisa antes de compilar");
    }
}

#[test]
fn a_release_needs_the_persons_key() {
    let s = Sandbox::new("release");
    s.android();
    s.write("my.keystore", "");
    let key = |password| [("GODOT_ANDROID_KEYSTORE_RELEASE_PATH", "@/my.keystore"), ("GODOT_ANDROID_KEYSTORE_RELEASE_USER", "me"), ("GODOT_ANDROID_KEYSTORE_RELEASE_PASSWORD", password)];
    let build = |key: &[(&str, &str)], option: &str| s.cli_with(&[&TOOLS[..], key].concat(), &["build", "app", "--android", option]);
    for (vars, says) in [(vec![], "must be signed with your own key"), (key("secret")[..2].to_vec(), "RELEASE_PASSWORD is not set"), (key("bad").to_vec(), "cannot be opened")] {
        for option in ["--release", "--aab"] {
            let (ok, out) = build(&vars, option);
            assert!(!ok && out.contains(says) && !out.contains("secret"), "{out}");
        }
    }
    assert!(!s.calls().contains("cargo"));

    let (ok, out) = build(&key("secret"), "--release");
    let calls = s.calls();
    assert!(ok && calls.contains("--profile release --target aarch64") && !calls.contains("--target x86_64") && calls.contains("--export-release Android"), "{out}{calls}");
    let (ok, out) = build(&key("secret"), "--aab");
    assert!(ok && s.calls().contains("--export-release Android @/app/build/android/app.aab"), "{out}");
    assert!(s.read("app/build/android/project/export_presets.cfg").contains("gradle_build/export_format=1"));
    assert!(s.0.join("app/dist/app-release.apk").is_file() && s.0.join("app/dist/app-release.aab").is_file());

    for bad in [&["build", "app", "--aab"][..], &["build", "app", "--android", "--abis", "mips"], &["run", "app", "--device", "A1"], &["run", "app", "--android", "--scene", "x"]] {
        assert!(!s.cli_with(&TOOLS, bad).0, "{bad:?}");
    }
}

#[test]
fn run_on_android_builds_for_the_device_and_opens_the_app() {
    let s = Sandbox::new("device");
    s.android();
    for (devices, args, says) in [
        ("", &[][..], "no Android device is connected"),
        ("A1\tunauthorized\n", &[], "accept the question"),
        ("A1\tdevice\nB2\tdevice\n", &[], "choose one with --device"),
        ("A1\tdevice\n", &["--device", "C3"], "C3 is not ready"),
    ] {
        s.write("person/devices", devices);
        let (ok, out) = s.cli_with(&TOOLS, &[&["run", "app", "--android"], args].concat());
        assert!(!ok && out.contains(says), "{out}");
        assert!(!s.calls().contains("cargo"));
    }
    s.write("person/devices", "A1\tdevice\nB2\tdevice\n");
    let (ok, out) = s.cli_with(&TOOLS, &["run", "app", "--android", "--device", "B2"]);
    let calls = s.calls();
    assert!(ok && calls.contains("--target x86_64") && !calls.contains("--target aarch64"), "{out}{calls}");
    assert!(calls.ends_with("adb -s B2 install -r -t @/app/dist/app-debug.apk\nadb -s B2 shell am start -n xyz.targapps.multiple.app/com.godot.game.GodotAppLauncher\n"), "{calls}");
    let (ok, out) = s.cli_with(&TOOLS, &["run", "app", "--android", "--device", "B2", "--no-build"]);
    assert!(ok && !s.calls().contains("cargo"), "{out}");
}
