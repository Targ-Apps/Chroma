//! `chroma multiple`: parte de Chroma-CLI. `chroma` lo ejecuta desde su propia carpeta y pone `CHROMA_CLI`; por su cuenta no
//! funciona.

mod project;
mod runtime;

use std::process::ExitCode;

/// Error listo para mostrar a la persona.
type Result<T> = std::result::Result<T, String>;

const HELP: &str = "\
chroma multiple — native desktop and Android apps with Chroma-Multiple (Rust + Godot 4.6)

  chroma multiple install [--from <godot-binary>] [--force]
      Install the runtime: the official Godot binary, downloaded once and verified against SHA512-SUMS.txt.
      --from adopts a binary you already have (it must report the pinned version).
  chroma multiple new <dir> [--id <android.package.id>] [--library <path>]
      Create an app. It uses the chroma-multiple framework from its repository; --library takes a local copy.
  chroma multiple run [dir] [--scene res://x.tscn] [--no-build] [-- <godot args>]
      Build the app and open it. Environment variables reach the app (CATALOG_FORM=phone, APP_MODE=dark, ...).
  chroma multiple build [dir] [--release]
      Build the app only.
  chroma multiple path          Print the runtime binary (for scripts and Android export).
  chroma multiple version       Print the runtime version.

Environment: CHROMA_MULTIPLE_HOME (install dir, default ~/.local/share/chroma/multiple),
CHROMA_MULTIPLE_GODOT_VERSION (default 4.6-stable), CARGO_FLAGS (for example --offline).
";

fn main() -> ExitCode {
    if std::env::var_os("CHROMA_CLI").is_none() {
        eprintln!("error: this program is part of Chroma-CLI; run: chroma multiple");
        return ExitCode::FAILURE;
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    match dispatch(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn dispatch(args: &[String]) -> Result<()> {
    let (command, rest) = args.split_first().map_or(("help", args), |(c, r)| (c.as_str(), r));
    match command {
        "install" => runtime::install(rest),
        "path" => runtime::installed().map(|bin| println!("{}", bin.display())),
        "version" => runtime::installed().and_then(|bin| runtime::check(&bin)).map(|v| println!("{v}")),
        "new" => project::new(rest),
        "build" => project::build(rest),
        "run" => project::run(rest),
        "help" | "--help" | "-h" => {
            print!("{HELP}");
            Ok(())
        }
        other => Err(unknown(other)),
    }
}

fn unknown(what: &str) -> String {
    format!("unknown option or command: {what} (try: chroma multiple help)")
}

/// El valor que sigue a una opción.
fn value<'a>(it: &mut std::slice::Iter<'a, String>, option: &str) -> Result<&'a str> {
    it.next().map(String::as_str).ok_or_else(|| format!("{option} needs a value"))
}
