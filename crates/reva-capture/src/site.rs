//! Webs guardadas (HTML + JS) e instalaciones de escritorio (inventario).

use regex::Regex;
use reva_artifacts::Input;
use serde_json::{json, Value};
use std::path::Path;

/// HTML: scripts, formularios, enlaces externos, iframes, CSP, handlers inline.
pub fn html_summary(path: &str, html: &str) -> Value {
    let rx = |p: &str| Regex::new(p).ok();
    let (Some(script), Some(form), Some(link), Some(iframe), Some(csp), Some(inline), Some(input)) = (
        rx(r#"(?is)<script\b([^>]*)>(.*?)</script>"#),
        rx(r#"(?is)<form\b([^>]*)>"#),
        rx(r#"(?i)\b(?:href|src)\s*=\s*["']((?:https?:)?//[^"']+)["']"#),
        rx(r#"(?i)<iframe\b[^>]*\bsrc\s*=\s*["']([^"']+)["']"#),
        rx(
            r#"(?i)<meta[^>]+http-equiv\s*=\s*["']Content-Security-Policy["'][^>]+content\s*=\s*(?:"([^"]+)"|'([^']+)')"#,
        ),
        rx(r#"(?i)\son(click|load|error|mouseover|submit|focus)\s*="#),
        rx(r#"(?i)<input\b[^>]*type\s*=\s*["'](password|hidden)["'][^>]*>"#),
    ) else {
        return Value::Null;
    };
    let attr = |a: &str, n: &str| {
        Regex::new(&format!(r#"(?i)\b{n}\s*=\s*["']([^"']*)["']"#))
            .ok()
            .and_then(|r| r.captures(a))
            .and_then(|c| c.get(1))
            .map(|m| m.as_str().to_string())
    };
    let mut scripts = Vec::new();
    let mut inline_js = Vec::new();
    for c in script.captures_iter(html) {
        let a = c.get(1).map_or("", |m| m.as_str());
        let body = c.get(2).map_or("", |m| m.as_str());
        match attr(a, "src") {
            Some(s) => scripts.push(json!({ "src": s, "integrity": attr(a, "integrity"), "crossorigin": attr(a, "crossorigin") })),
            None if !body.trim().is_empty() => inline_js.push(body.to_string()),
            None => {}
        }
    }
    let forms: Vec<Value> = form.captures_iter(html).map(|c| { let a = c.get(1).map_or("", |m| m.as_str()); json!({ "action": attr(a, "action"), "method": attr(a, "method").map(|m| m.to_ascii_uppercase()) }) }).collect();
    let ext: std::collections::BTreeSet<String> = link
        .captures_iter(html)
        .filter_map(|c| c.get(1))
        .map(|m| m.as_str().to_string())
        .collect();
    let third: Vec<&String> = scripts
        .iter()
        .filter_map(|s| s["src"].as_str())
        .filter(|s| s.starts_with("http") || s.starts_with("//"))
        .filter_map(|s| ext.get(s))
        .collect();
    let sri_missing = scripts
        .iter()
        .filter(|s| {
            s["src"]
                .as_str()
                .is_some_and(|x| x.starts_with("http") || x.starts_with("//"))
                && s["integrity"].is_null()
        })
        .count();
    json!({
        "path": path, "scripts": scripts, "inline_scripts": inline_js.len(), "forms": forms, "external_links": ext,
        "third_party_scripts": third, "third_party_without_sri": sri_missing, "iframes": iframe.captures_iter(html).filter_map(|c| c.get(1)).map(|m| m.as_str().to_string()).collect::<Vec<_>>(),
        "csp_meta": csp.captures(html).and_then(|c| c.get(1).or(c.get(2))).map(|m| m.as_str().to_string()), "inline_event_handlers": inline.find_iter(html).count(),
        "sensitive_inputs": input.captures_iter(html).filter_map(|c| c.get(1)).map(|m| m.as_str().to_ascii_lowercase()).collect::<Vec<_>>(),
        "_inline_js": inline_js,
    })
}

/// Web guardada (directorio o fichero HTML).
pub fn inspect_website(path: &Path) -> Result<Value, String> {
    let mut pages = Vec::new();
    let mut vfiles = Vec::new();
    let mut visit = |p: &Path, rel: String| {
        let Ok(b) = std::fs::read(p) else { return };
        let l = rel.to_ascii_lowercase();
        if l.ends_with(".html") || l.ends_with(".htm") {
            let mut s = html_summary(&rel, &String::from_utf8_lossy(&b));
            if let Some(js) = s.get_mut("_inline_js").map(Value::take) {
                for (k, code) in js.as_array().into_iter().flatten().enumerate() {
                    vfiles.push(reva_web::VFile {
                        path: format!("{rel}#inline{k}.js"),
                        bytes: code.as_str().unwrap_or("").as_bytes().to_vec(),
                        origin: "inline".into(),
                    });
                }
            }
            if let Some(o) = s.as_object_mut() {
                o.remove("_inline_js");
            }
            pages.push(s);
        } else if l.ends_with(".js")
            || l.ends_with(".mjs")
            || l.ends_with(".map")
            || l.ends_with(".json")
        {
            vfiles.push(reva_web::VFile {
                path: rel,
                bytes: b,
                origin: "site".into(),
            });
        }
    };
    if path.is_dir() {
        let mut stack = vec![path.to_path_buf()];
        let mut n = 0;
        while let Some(d) = stack.pop() {
            for e in std::fs::read_dir(&d).map_err(|e| e.to_string())?.flatten() {
                let p = e.path();
                if p.is_dir() {
                    stack.push(p);
                } else {
                    n += 1;
                    if n > 50_000 {
                        break;
                    }
                    let rel = p
                        .strip_prefix(path)
                        .unwrap_or(&p)
                        .to_string_lossy()
                        .replace('\\', "/");
                    visit(&p, rel);
                }
            }
        }
    } else {
        visit(
            path,
            path.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
        );
    }
    if pages.is_empty() && vfiles.is_empty() {
        return Err("no se encontraron páginas HTML ni JavaScript".into());
    }
    let js = reva_web::analyze_files(&vfiles, None);
    Ok(json!({ "pages": pages, "javascript": js.data, "javascript_summary": js.summary }))
}

/// Inventario de una instalación de escritorio. `detect` clasifica cada
/// fichero (lo aporta el agregador para no acoplar crates).
pub fn inspect_installation(
    dir: &Path,
    detect: &dyn Fn(&Input) -> Option<String>,
) -> Result<Value, String> {
    if !dir.is_dir() {
        return Err("se esperaba un directorio de instalación".into());
    }
    let mut items = Vec::new();
    let mut by_kind: std::collections::BTreeMap<String, u64> = Default::default();
    let mut configs = Vec::new();
    let mut updaters = Vec::new();
    let mut total = 0u64;
    let mut stack = vec![dir.to_path_buf()];
    let mut count = 0usize;
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else {
            continue;
        };
        for e in rd.flatten() {
            let p = e.path();
            let rel = p
                .strip_prefix(dir)
                .unwrap_or(&p)
                .to_string_lossy()
                .replace('\\', "/");
            if p.is_dir() {
                if !rel.contains("node_modules") {
                    stack.push(p);
                }
                continue;
            }
            count += 1;
            if count > 100_000 {
                break;
            }
            let size = e.metadata().map(|m| m.len()).unwrap_or(0);
            total += size;
            let l = rel.to_ascii_lowercase();
            if l.ends_with("app-update.yml")
                || l.ends_with("update.exe")
                || l.contains("squirrel")
                || l.ends_with("sparkle.framework")
                || l.contains("updater")
            {
                updaters.push(rel.clone());
            }
            if l.ends_with(".json")
                || l.ends_with(".ini")
                || l.ends_with(".yml")
                || l.ends_with(".yaml")
                || l.ends_with(".config")
                || l.ends_with(".xml")
                || l.ends_with(".plist")
            {
                if size < 4 << 20 {
                    if let Ok(t) = std::fs::read_to_string(&p) {
                        let lt = t.to_ascii_lowercase();
                        let keys: Vec<&str> = [
                            "password",
                            "secret",
                            "apikey",
                            "api_key",
                            "token",
                            "connectionstring",
                            "private_key",
                        ]
                        .into_iter()
                        .filter(|k| lt.contains(k))
                        .collect();
                        if !keys.is_empty() {
                            configs.push(json!({ "path": rel, "sensitive_keys": keys }));
                        }
                    }
                }
                continue;
            }
            if !(64..=1 << 30).contains(&size) {
                continue;
            }
            let Ok(inp) = Input::from_path(&p) else {
                continue;
            };
            if let Some(k) = detect(&inp) {
                *by_kind.entry(k.clone()).or_default() += 1;
                if items.len() < 20_000 {
                    items.push(json!({ "path": rel, "size": size, "kind": k, "sha256": reva_artifacts::util::sha256(&inp.bytes) }));
                }
            }
        }
    }
    let electron = items.iter().any(|i| i["kind"] == "asar");
    let dotnet = by_kind.get("dotnet").copied().unwrap_or(0);
    let mut stack_hint = Vec::new();
    if electron {
        stack_hint.push("Electron");
    }
    if dotnet > 0 {
        stack_hint.push(".NET");
    }
    if by_kind.contains_key("pyinstaller") {
        stack_hint.push("Python (PyInstaller)");
    }
    if by_kind.contains_key("go_binary") {
        stack_hint.push("Go");
    }
    if by_kind.contains_key("rust_binary") {
        stack_hint.push("Rust");
    }
    Ok(
        json!({ "root": dir.to_string_lossy(), "files": count, "bytes": total, "by_kind": by_kind, "stack": stack_hint, "items": items, "updaters": updaters, "configs_with_secrets": configs }),
    )
}
