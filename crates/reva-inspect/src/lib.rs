//! Punto único para inspeccionar cualquier fichero o carpeta: detecta el
//! formato (el más específico gana) y devuelve un `Report` con evidencias.
// `Value[..]` de serde_json devuelve Null si falta la clave: no entra en pánico.
#![allow(clippy::indexing_slicing)]

use reva_artifacts::{Input, Kind, Report};
use serde_json::{json, Value};
use std::path::Path;

/// Todos los formatos de fichero, del más específico al más genérico.
pub fn kinds() -> Vec<Kind> {
    let mut v = Vec::new();
    v.extend(reva_capture::kinds()); // pcap/har/saz/sigrok/plist… (cabeceras inequívocas)
    v.extend(reva_web::kinds().into_iter().filter(|k| k.id == "asar"));
    v.extend(
        reva_dotnet::kinds()
            .into_iter()
            .filter(|k| k.id == "dotnet_bundle"),
    );
    v.extend(
        reva_dotnet::kinds()
            .into_iter()
            .filter(|k| k.id == "dotnet"),
    );
    // APK: Flutter > análisis Android completo > recursos/firma sueltos
    let arts = reva_artifacts::kinds();
    v.extend(
        arts.iter()
            .filter(|k| k.id == "flutter_apk")
            .map(clone_kind),
    );
    v.extend(reva_android::kinds());
    v.extend(
        arts.iter()
            .filter(|k| k.id != "flutter_apk")
            .map(clone_kind),
    );
    v.extend(
        reva_web::kinds()
            .into_iter()
            .filter(|k| k.id == "javascript"),
    );
    v.extend(reva_firmware::kinds());
    v
}

fn clone_kind(k: &Kind) -> Kind {
    Kind {
        id: k.id,
        title: k.title,
        inspect: k.inspect,
        sniff: k.sniff,
    }
}

/// Formatos aplicables a un fichero (todos los que lo reconocen).
pub fn candidates(i: &Input) -> Vec<&'static str> {
    kinds()
        .into_iter()
        .filter(|k| (k.sniff)(i))
        .map(|k| k.id)
        .collect()
}

pub fn detect(i: &Input) -> Option<&'static str> {
    kinds().into_iter().find(|k| (k.sniff)(i)).map(|k| k.id)
}

/// Tipos de carpeta soportados.
pub const DIR_KINDS: &[(&str, &str)] = &[
    (
        "apple_bundle",
        "Apple .app/.framework bundle (Info.plist, provisioning, entitlements)",
    ),
    (
        "javascript_application",
        "JavaScript/Electron application folder",
    ),
    ("website", "Saved website (HTML + JS)"),
    ("installation", "Desktop installation inventory"),
];

fn dir_kind(p: &Path) -> &'static str {
    let name = p
        .file_name()
        .map(|n| n.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    if name.ends_with(".app")
        || name.ends_with(".framework")
        || name.ends_with(".appex")
        || p.join("Info.plist").is_file()
        || p.join("Contents/Info.plist").is_file()
    {
        return "apple_bundle";
    }
    if p.join("package.json").is_file()
        || p.join("app.asar").is_file()
        || reva_web::find_electron_exe(p).is_some()
    {
        return "javascript_application";
    }
    if p.join("index.html").is_file() {
        return "website";
    }
    "installation"
}

/// Inspecciona un fichero o carpeta. `kind` fuerza el formato.
pub fn inspect_path(path: &Path, kind: Option<&str>) -> Result<Report, String> {
    if path.is_dir() {
        let k = kind.unwrap_or_else(|| dir_kind(path));
        let to_report = |id: &str, summary: String, data: Value| Report::new(id, summary, data);
        return match k {
            "apple_bundle" => {
                let v = reva_capture::apple::inspect_bundle(path)?;
                let s = format!(
                    "bundle {} {}",
                    v["summary"]["bundle_id"].as_str().unwrap_or("?"),
                    v["summary"]["version"].as_str().unwrap_or("")
                );
                Ok(to_report("apple_bundle", s, v))
            }
            "javascript_application" | "javascript" | "asar" => reva_web::analyze_path(path),
            "website" => {
                let v = reva_capture::site::inspect_website(path)?;
                let s = format!(
                    "web: {} páginas — {}",
                    v["pages"].as_array().map_or(0, Vec::len),
                    v["javascript_summary"].as_str().unwrap_or("")
                );
                Ok(to_report("website", s, v))
            }
            "installation" => {
                let v = reva_capture::site::inspect_installation(path, &|i| {
                    detect(i).map(str::to_string).or_else(|| {
                        reva_artifacts::is_native(&i.bytes).then(|| "native".to_string())
                    })
                })?;
                let s = format!(
                    "instalación: {} ficheros, stack {}",
                    v["files"],
                    v["stack"]
                        .as_array()
                        .map(|a| a
                            .iter()
                            .filter_map(Value::as_str)
                            .collect::<Vec<_>>()
                            .join(", "))
                        .unwrap_or_default()
                );
                Ok(to_report("installation", s, v))
            }
            other => Err(format!(
                "tipo de carpeta desconocido: {other} (disponibles: {})",
                DIR_KINDS.iter().map(|d| d.0).collect::<Vec<_>>().join(", ")
            )),
        };
    }
    let i = Input::from_path(path)?;
    let ks = kinds();
    let k = match kind {
        Some(id) => ks.iter().find(|k| k.id == id).ok_or_else(|| {
            format!(
                "formato desconocido: {id} (disponibles: {})",
                ks.iter().map(|k| k.id).collect::<Vec<_>>().join(", ")
            )
        })?,
        None => ks
            .iter()
            .find(|k| (k.sniff)(&i))
            .ok_or("formato no reconocido: usa --kind o el análisis nativo (reva info/audit)")?,
    };
    (k.inspect)(&i)
}

/// Catálogo de formatos (para `reva capabilities` y MCP).
pub fn catalog() -> Value {
    json!({
        "files": kinds().iter().map(|k| json!({ "id": k.id, "title": k.title })).collect::<Vec<_>>(),
        "directories": DIR_KINDS.iter().map(|(id, t)| json!({ "id": id, "title": t })).collect::<Vec<_>>(),
    })
}
