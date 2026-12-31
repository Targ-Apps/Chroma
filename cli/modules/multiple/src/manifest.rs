//! Lo que una app declara para Android en su Cargo.toml (`[package.metadata.chroma-multiple.android]`) y cómo llega al
//! manifiesto: los textos salen de la biblioteca (android/capabilities/*.xml y android/links.xml).

use std::fs;
use std::path::Path;

use serde_json::{Map, Value};

use crate::Result;

const TABLE: &str = "[package.metadata.chroma-multiple.android] in Cargo.toml";

#[derive(Default, Debug, PartialEq)]
pub struct Declared {
    pub capabilities: Vec<String>,
    /// Esquema y dominios de los enlaces que abren la app.
    pub links: Option<(String, Vec<String>)>,
}

/// Lee `package.metadata`. Nada si la app no tiene la tabla.
pub fn declared(metadata: &Value) -> Result<Option<Declared>> {
    let Some(table) = metadata.pointer("/chroma-multiple/android") else { return Ok(None) };
    let table = table.as_object().ok_or(format!("{TABLE} must be a table"))?;
    only(table, &["capabilities", "links"])?;
    let capabilities = strings(table.get("capabilities"), "capabilities")?;
    let links = match table.get("links") {
        None => None,
        Some(links) => {
            let links = links.as_object().ok_or(format!("links must be a table like {{ scheme = \"myapp\" }}: {TABLE}"))?;
            only(links, &["scheme", "hosts"])?;
            let scheme = links.get("scheme").and_then(Value::as_str).ok_or(format!("links needs a scheme, like {{ scheme = \"myapp\" }}: {TABLE}"))?;
            check_scheme(scheme)?;
            let hosts = strings(links.get("hosts"), "links.hosts")?;
            hosts.iter().try_for_each(|h| check_host(h))?;
            Some((scheme.to_string(), hosts))
        }
    };
    Ok(Some(Declared { capabilities, links }))
}

/// Un nombre mal escrito no se ignora: la app se quedaría sin lo que pidió.
fn only(table: &Map<String, Value>, known: &[&str]) -> Result<()> {
    match table.keys().find(|k| !known.contains(&k.as_str())) {
        Some(key) => Err(format!("unknown key \"{key}\" (valid: {}): {TABLE}", known.join(", "))),
        None => Ok(()),
    }
}

fn strings(value: Option<&Value>, name: &str) -> Result<Vec<String>> {
    let Some(value) = value else { return Ok(vec![]) };
    let list = value.as_array().and_then(|a| a.iter().map(|v| v.as_str().map(String::from)).collect::<Option<Vec<_>>>());
    let mut list = list.ok_or(format!("{name} must be a list of texts: {TABLE}"))?;
    list.sort();
    list.dedup();
    Ok(list)
}

fn check_scheme(scheme: &str) -> Result<()> {
    let ok = scheme.starts_with(|c: char| c.is_ascii_lowercase())
        && scheme.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "+.-".contains(c))
        && !scheme.contains("--")
        && !["http", "https", "file", "content"].contains(&scheme);
    if ok { Ok(()) } else { Err(format!("\"{scheme}\" is not a valid link scheme: use one of your own in lowercase, like \"myapp\" (web addresses go in hosts): {TABLE}")) }
}

fn check_host(host: &str) -> Result<()> {
    let part = |p: &str| !p.is_empty() && !p.starts_with('-') && !p.ends_with('-') && p.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    if host.contains('.') && host.split('.').all(part) {
        return Ok(());
    }
    Err(format!("\"{host}\" is not a valid host: write only the domain in lowercase, like \"example.com\" (no https://, port or path): {TABLE}"))
}

/// El manifiesto de la app: el de la plantilla de Godot más lo declarado. Siempre parte del original, así que repetirlo no
/// duplica nada y quitar una capacidad la quita.
pub fn render(original: &str, declared: &Declared, library: &Path) -> Result<String> {
    let folder = library.join("capabilities");
    let mut fragments = String::new();
    for name in &declared.capabilities {
        let known = known(&folder)?;
        if !known.contains(name) {
            return Err(format!("unknown capability \"{name}\" (valid: {}): {TABLE}", known.join(", ")));
        }
        fragments += &read(&folder.join(format!("{name}.xml")))?;
    }
    let mut text = original.to_string();
    // Sin `fontScale`, cambiar el tamaño de letra en Ajustes destruye la actividad y Godot cierra la app.
    if !text.contains("fontScale") {
        text = text.replace("android:configChanges=\"", "android:configChanges=\"fontScale|");
    }
    if !fragments.is_empty() {
        text = insert(&text, "<application", &fragments)?;
    }
    if let Some((scheme, hosts)) = &declared.links {
        let links = read(&library.join("links.xml"))?
            .replace("__SCHEME__", scheme)
            .replace("__HOSTS_CSV__", &hosts.join(","))
            .replace("__HOST_FILTER__", &host_filter(hosts));
        text = insert(&text, "</application>", &links)?;
    }
    Ok(text)
}

/// Pone `what` en líneas propias antes de la línea que empieza con `mark`.
fn insert(text: &str, mark: &str, what: &str) -> Result<String> {
    let at = text.find(mark).ok_or(format!("the Android manifest of the Godot templates has no {mark}"))?;
    let at = text[..at].rfind('\n').map_or(0, |n| n + 1);
    Ok(format!("{}{}\n{}", &text[..at], what.trim_end(), &text[at..]))
}

fn host_filter(hosts: &[String]) -> String {
    if hosts.is_empty() {
        return String::new();
    }
    let data: String = hosts.iter().map(|h| format!("                <data android:scheme=\"https\" android:host=\"{h}\" />\n")).collect();
    format!(
        "            <intent-filter android:autoVerify=\"true\">
                <action android:name=\"android.intent.action.VIEW\" />
                <category android:name=\"android.intent.category.DEFAULT\" />
                <category android:name=\"android.intent.category.BROWSABLE\" />
{data}            </intent-filter>"
    )
}

fn known(folder: &Path) -> Result<Vec<String>> {
    let entries = fs::read_dir(folder).map_err(|e| format!("{}: {e}", folder.display()))?.flatten();
    let mut names: Vec<String> = entries.filter_map(|e| e.file_name().to_str()?.strip_suffix(".xml").map(String::from)).collect();
    names.sort();
    Ok(names)
}

fn read(path: &Path) -> Result<String> {
    fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn table(value: Value) -> Result<Option<Declared>> {
        declared(&json!({ "chroma-multiple": { "android": value } }))
    }

    #[test]
    fn declarations_are_checked() {
        assert_eq!(declared(&Value::Null), Ok(None));
        let ok = table(json!({ "capabilities": ["location", "internet", "internet"], "links": { "scheme": "my-app", "hosts": ["a.example.com"] } }));
        assert_eq!(ok, Ok(Some(Declared { capabilities: vec!["internet".into(), "location".into()], links: Some(("my-app".into(), vec!["a.example.com".into()])) })));
        for bad in [json!({ "capabilites": [] }), json!({ "capabilities": "internet" }), json!({ "links": {} }), json!({ "links": { "scheme": "a", "host": [] } })] {
            assert!(table(bad.clone()).is_err(), "{bad}");
        }
        for bad in ["", "MyApp", "my app", "1app", "https", "my--app", "a\"b", "myapp://"] {
            assert!(check_scheme(bad).is_err(), "{bad}");
        }
        for bad in ["", "localhost", "https://example.com", "example.com/x", "example.com:80", "Example.com", "*.example.com", "a..com", "-a.com"] {
            assert!(check_host(bad).is_err(), "{bad}");
        }
    }
}
