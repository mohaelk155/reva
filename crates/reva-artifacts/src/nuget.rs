//! Paquetes NuGet (.nupkg): .nuspec, dependencias por framework, ensamblados,
//! scripts de instalación y firma del paquete.

use crate::util::{is_zip, read_zip};
use crate::{Input, Report};
use quick_xml::events::Event;
use quick_xml::Reader;
use reva_core::evidence::Location;
use serde_json::{json, Value};

pub fn sniff(i: &Input) -> bool {
    is_zip(&i.bytes)
        && (i.ext() == "nupkg"
            || crate::util::find(&i.bytes, b".nuspec").is_some()
                && crate::util::find(&i.bytes, b"[Content_Types].xml").is_some())
}

fn attr(e: &quick_xml::events::BytesStart<'_>, k: &str) -> Option<String> {
    e.attributes()
        .flatten()
        .find(|a| a.key.local_name().as_ref() == k.as_bytes())
        .map(|a| String::from_utf8_lossy(&a.value).into_owned())
}

fn parse_nuspec(x: &str) -> Value {
    let mut rd = Reader::from_str(x);
    rd.config_mut().trim_text(true);
    let mut meta = serde_json::Map::new();
    let mut stack: Vec<String> = Vec::new();
    let mut groups: Vec<Value> = Vec::new();
    let mut cur_group: Option<(String, Vec<Value>)> = None;
    let mut fw_refs = Vec::new();
    let simple = [
        "id",
        "version",
        "title",
        "authors",
        "owners",
        "description",
        "summary",
        "projectUrl",
        "licenseUrl",
        "license",
        "repository",
        "tags",
        "copyright",
        "requireLicenseAcceptance",
        "developmentDependency",
        "releaseNotes",
        "icon",
        "readme",
        "language",
        "serviceable",
    ];
    loop {
        match rd.read_event() {
            Ok(Event::Start(e)) => {
                let n = String::from_utf8_lossy(e.local_name().as_ref()).into_owned();
                if n == "group" && stack.last().map(String::as_str) == Some("dependencies") {
                    cur_group = Some((
                        attr(&e, "targetFramework").unwrap_or_else(|| "any".into()),
                        vec![],
                    ));
                }
                if n == "repository" {
                    meta.insert("repository".into(), json!({ "type": attr(&e, "type"), "url": attr(&e, "url"), "commit": attr(&e, "commit") }));
                }
                stack.push(n);
            }
            Ok(Event::Empty(e)) => {
                let n = String::from_utf8_lossy(e.local_name().as_ref()).into_owned();
                match n.as_str() {
                    "dependency" => {
                        let d = json!({ "id": attr(&e, "id"), "version": attr(&e, "version"), "include": attr(&e, "include"), "exclude": attr(&e, "exclude") });
                        match &mut cur_group {
                            Some((_, v)) => v.push(d),
                            None => groups.push(json!({ "framework": "any", "dependencies": [d] })),
                        }
                    }
                    "group" if stack.last().map(String::as_str) == Some("dependencies") => {
                        groups.push(json!({ "framework": attr(&e, "targetFramework"), "dependencies": [] }));
                    }
                    "frameworkAssembly" | "frameworkReference" => fw_refs.push(json!({ "name": attr(&e, "assemblyName").or_else(|| attr(&e, "name")), "framework": attr(&e, "targetFramework") })),
                    "repository" => {
                        meta.insert("repository".into(), json!({ "type": attr(&e, "type"), "url": attr(&e, "url"), "commit": attr(&e, "commit") }));
                    }
                    _ => {}
                }
            }
            Ok(Event::Text(t)) => {
                if let Some(n) = stack.last() {
                    if simple.contains(&n.as_str()) && stack.iter().any(|s| s == "metadata") {
                        let v = t.unescape().map(|c| c.into_owned()).unwrap_or_default();
                        meta.insert(n.clone(), json!(v));
                    }
                }
            }
            Ok(Event::End(e)) => {
                let n = String::from_utf8_lossy(e.local_name().as_ref()).into_owned();
                if n == "group" {
                    if let Some((fw, deps)) = cur_group.take() {
                        groups.push(json!({ "framework": fw, "dependencies": deps }));
                    }
                }
                stack.pop();
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    meta.insert("dependency_groups".into(), json!(groups));
    meta.insert("framework_references".into(), json!(fw_refs));
    Value::Object(meta)
}

pub fn inspect(i: &Input) -> Result<Report, String> {
    let files = read_zip(
        &i.bytes,
        &|n| n.ends_with(".nuspec") || n.ends_with(".p7s") || n.ends_with(".ps1"),
        8 << 20,
    )?;
    let nuspec = files
        .iter()
        .find(|f| f.name.ends_with(".nuspec") && !f.name.contains('/'))
        .or_else(|| files.iter().find(|f| f.name.ends_with(".nuspec")));
    let mut rep = Report::new("nuget", "", Value::Null);
    let meta = match nuspec.and_then(|f| f.data.as_ref()) {
        Some(d) => parse_nuspec(&String::from_utf8_lossy(d)),
        None => {
            rep = rep.limit("no_nuspec", "el paquete no contiene .nuspec en la raíz");
            json!({})
        }
    };
    let mut assemblies = Vec::new();
    let mut content = Vec::new();
    let mut scripts = Vec::new();
    let mut frameworks: Vec<String> = Vec::new();
    for f in &files {
        let lower = f.name.to_ascii_lowercase();
        if lower.ends_with(".dll")
            || lower.ends_with(".exe")
            || lower.ends_with(".so")
            || lower.ends_with(".dylib")
        {
            let tfm = lower.split('/').nth(1).unwrap_or("").to_string();
            if (lower.starts_with("lib/") || lower.starts_with("ref/"))
                && !tfm.is_empty()
                && !frameworks.contains(&tfm)
            {
                frameworks.push(tfm.clone());
            }
            assemblies.push(json!({ "path": f.name, "size": f.size, "framework": tfm, "native": lower.starts_with("runtimes/") }));
        } else if lower.ends_with(".ps1") {
            scripts.push(json!({ "path": f.name, "size": f.size, "preview": f.data.as_ref().map(|d| String::from_utf8_lossy(&d[..d.len().min(400)]).into_owned()) }));
            rep = rep.loc(Location::file(f.name.clone()).fact(
                "script PowerShell del paquete (se ejecuta en instalación en clientes antiguos)",
            ));
        } else if lower.starts_with("content/")
            || lower.starts_with("contentfiles/")
            || lower.starts_with("build/")
            || lower.starts_with("buildtransitive/")
        {
            content.push(f.name.clone());
        }
    }
    let sig = files
        .iter()
        .find(|f| f.name == ".signature.p7s")
        .and_then(|f| f.data.as_ref())
        .and_then(|d| crate::der::signed_data(d));
    let id = meta["id"].as_str().unwrap_or("?").to_string();
    let ver = meta["version"].as_str().unwrap_or("?").to_string();
    let ndeps: usize = meta["dependency_groups"]
        .as_array()
        .map(|g| {
            g.iter()
                .map(|x| x["dependencies"].as_array().map_or(0, Vec::len))
                .sum()
        })
        .unwrap_or(0);
    rep.summary = format!(
        "{id} {ver}: {} ensamblados, {ndeps} dependencias, {}",
        assemblies.len(),
        if sig.is_some() {
            "firmado"
        } else {
            "sin firma"
        }
    );
    rep.data = json!({
        "metadata": meta, "frameworks": frameworks, "assemblies": assemblies, "install_scripts": scripts,
        "msbuild_and_content": content, "signature": sig, "entries": files.len(),
    });
    Ok(rep.limit(
        "not_verified",
        "la firma del paquete se decodifica pero no se verifica",
    ))
}
