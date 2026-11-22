//! `reva setup`: registra Reva como servidor MCP en los agentes instalados
//! (Claude Code, Claude Desktop, Cursor, Codex, Gemini CLI, Grok Build) e instala la
//! skill. Muestra los cambios, pide confirmación y hace copia de seguridad.
// `Value[..]` de serde_json no entra en pánico.
#![allow(clippy::indexing_slicing)]

use crate::R;
use serde_json::{json, Value};
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};

pub const SKILL_ES: &str = include_str!("../../../docs/agent-skill/SKILL.md");
pub const SKILL_EN: &str = include_str!("../../../docs/agent-skill/SKILL.en.md");

#[derive(Clone, Copy, PartialEq)]
enum Fmt {
    JsonMcpServers,
    CodexToml,
}

struct Agent {
    id: &'static str,
    name: &'static str,
    config: PathBuf,
    fmt: Fmt,
    detected: bool,
    skill: Option<PathBuf>,
}

fn home() -> PathBuf {
    std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

fn on_path(names: &[&str]) -> bool {
    let Some(p) = std::env::var_os("PATH") else {
        return false;
    };
    let exts: &[&str] = if cfg!(windows) {
        &[".exe", ".cmd", ".bat", ""]
    } else {
        &[""]
    };
    std::env::split_paths(&p).any(|d| {
        names
            .iter()
            .any(|n| exts.iter().any(|e| d.join(format!("{n}{e}")).is_file()))
    })
}

fn agents() -> Vec<Agent> {
    let h = home();
    let desktop = if cfg!(windows) {
        std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| h.join("AppData").join("Roaming"))
            .join("Claude")
            .join("claude_desktop_config.json")
    } else if cfg!(target_os = "macos") {
        h.join("Library/Application Support/Claude/claude_desktop_config.json")
    } else {
        h.join(".config/Claude/claude_desktop_config.json")
    };
    vec![
        Agent {
            id: "claude-code",
            name: "Claude Code",
            config: h.join(".claude.json"),
            fmt: Fmt::JsonMcpServers,
            detected: h.join(".claude.json").exists()
                || h.join(".claude").is_dir()
                || on_path(&["claude"]),
            skill: Some(
                h.join(".claude")
                    .join("skills")
                    .join("reva")
                    .join("SKILL.md"),
            ),
        },
        Agent {
            id: "claude-desktop",
            name: "Claude Desktop",
            detected: desktop.parent().is_some_and(Path::is_dir),
            config: desktop,
            fmt: Fmt::JsonMcpServers,
            skill: None,
        },
        Agent {
            id: "cursor",
            name: "Cursor",
            config: h.join(".cursor").join("mcp.json"),
            fmt: Fmt::JsonMcpServers,
            detected: h.join(".cursor").is_dir() || on_path(&["cursor"]),
            skill: Some(h.join(".cursor").join("rules").join("reva.mdc")),
        },
        Agent {
            id: "codex",
            name: "Codex",
            config: h.join(".codex").join("config.toml"),
            fmt: Fmt::CodexToml,
            detected: h.join(".codex").is_dir() || on_path(&["codex"]),
            skill: Some(
                h.join(".codex")
                    .join("skills")
                    .join("reva")
                    .join("SKILL.md"),
            ),
        },
        Agent {
            id: "gemini",
            name: "Gemini CLI",
            config: h.join(".gemini").join("settings.json"),
            fmt: Fmt::JsonMcpServers,
            detected: h.join(".gemini").is_dir() || on_path(&["gemini"]),
            skill: None,
        },
        {
            let gh = std::env::var_os("GROK_HOME").map(PathBuf::from).unwrap_or_else(|| h.join(".grok"));
            Agent {
                id: "grok",
                name: "Grok Build",
                config: gh.join("config.toml"),
                fmt: Fmt::CodexToml,
                detected: gh.is_dir() || on_path(&["grok"]),
                skill: Some(gh.join("skills").join("reva").join("SKILL.md")),
            }
        },
    ]
}

fn reva_args() -> Vec<String> {
    let mut a = Vec::new();
    if reva_core::i18n::is_en() {
        a.push("--lang".into());
        a.push("en".into());
    }
    a.push("mcp".into());
    a
}

fn exe() -> String {
    std::env::current_exe()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|_| "reva".into())
}

/// Contenido nuevo del fichero de configuración.
fn updated(fmt: Fmt, agent: &str, old: &str) -> R<String> {
    match fmt {
        Fmt::JsonMcpServers => {
            let mut v: Value = if old.trim().is_empty() {
                json!({})
            } else {
                serde_json::from_str(old).map_err(|e| format!("JSON inválido, no se toca: {e}"))?
            };
            if !v.is_object() {
                return Err("el fichero no contiene un objeto JSON".into());
            }
            let mut entry = json!({ "command": exe(), "args": reva_args() });
            if agent == "claude-code" {
                entry["type"] = json!("stdio");
            }
            if !v["mcpServers"].is_object() {
                v["mcpServers"] = json!({});
            }
            v["mcpServers"]["reva"] = entry;
            Ok(serde_json::to_string_pretty(&v).map_err(|e| e.to_string())? + "\n")
        }
        Fmt::CodexToml => {
            let args = reva_args()
                .iter()
                .map(|a| format!("\"{a}\""))
                .collect::<Vec<_>>()
                .join(", ");
            let block = format!(
                "[mcp_servers.reva]\ncommand = \"{}\"\nargs = [{args}]\n",
                exe().replace('\\', "\\\\")
            );
            let mut out = String::new();
            let mut skipping = false;
            let mut replaced = false;
            for line in old.lines() {
                let t = line.trim();
                if t.starts_with('[') {
                    if t == "[mcp_servers.reva]" {
                        skipping = true;
                        replaced = true;
                        out.push_str(&block);
                        continue;
                    }
                    skipping = false;
                }
                if !skipping {
                    out.push_str(line);
                    out.push('\n');
                }
            }
            if !replaced {
                if !out.is_empty() && !out.ends_with("\n\n") {
                    out.push('\n');
                }
                out.push_str(&block);
            }
            Ok(out)
        }
    }
}

/// Diff de líneas sencillo (prefijo/sufijo comunes).
fn diff(old: &str, new: &str) -> Vec<String> {
    let a: Vec<&str> = old.lines().collect();
    let b: Vec<&str> = new.lines().collect();
    let pre = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let suf = a
        .iter()
        .rev()
        .zip(b.iter().rev())
        .take_while(|(x, y)| x == y)
        .count()
        .min(a.len() - pre)
        .min(b.len() - pre);
    let mut out = Vec::new();
    for l in &a[pre..a.len() - suf] {
        out.push(format!("- {l}"));
    }
    for l in &b[pre..b.len() - suf] {
        out.push(format!("+ {l}"));
    }
    out
}

fn backup(p: &Path) -> R<Option<PathBuf>> {
    if !p.exists() {
        return Ok(None);
    }
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let mut b = p.as_os_str().to_owned();
    b.push(format!(".bak-reva-{ts}"));
    let b = PathBuf::from(b);
    std::fs::copy(p, &b).map_err(|e| format!("copia de seguridad de {}: {e}", p.display()))?;
    Ok(Some(b))
}

fn confirm() -> bool {
    errln!("¿Aplicar estos cambios? [s/N]");
    let mut s = String::new();
    let _ = std::io::stdin().lock().read_line(&mut s);
    matches!(
        s.trim().to_lowercase().as_str(),
        "s" | "si" | "sí" | "y" | "yes"
    )
}

pub fn run(only: &[String], dry_run: bool, yes: bool) -> R<()> {
    let all = agents();
    for o in only {
        if !all.iter().any(|a| a.id == o) {
            return Err(format!(
                "agente desconocido: {o} (claude-code, claude-desktop, cursor, codex, gemini, grok)"
            ));
        }
    }
    let chosen: Vec<&Agent> = all
        .iter()
        .filter(|a| {
            if only.is_empty() {
                a.detected
            } else {
                only.iter().any(|o| o == a.id)
            }
        })
        .collect();
    if chosen.is_empty() {
        outln!("No se detectó ningún agente (Claude Code, Claude Desktop, Cursor, Codex, Gemini CLI, Grok Build). Usa --agent para forzarlo.");
        return Ok(());
    }
    let skill = if reva_core::i18n::is_en() {
        SKILL_EN
    } else {
        SKILL_ES
    };
    let mut plan: Vec<(PathBuf, String, String)> = Vec::new(); // (ruta, antiguo, nuevo)
    for a in &chosen {
        let old = std::fs::read_to_string(&a.config).unwrap_or_default();
        match updated(a.fmt, a.id, &old) {
            Ok(new) if new == old => {
                outln!("✓ {}: ya configurado ({})", a.name, a.config.display())
            }
            Ok(new) => {
                outln!("● {}: {}", a.name, a.config.display());
                for l in diff(&old, &new) {
                    outln!("    {l}");
                }
                plan.push((a.config.clone(), old, new));
            }
            Err(e) => outln!("✗ {}: {e} ({})", a.name, a.config.display()),
        }
        if let Some(sp) = &a.skill {
            let content = if sp.extension().is_some_and(|e| e == "mdc") {
                format!("---\ndescription: Reva (análisis de binarios) vía MCP\nalwaysApply: false\n---\n{skill}")
            } else {
                skill.to_string()
            };
            let old = std::fs::read_to_string(sp).unwrap_or_default();
            if old == content {
                outln!("✓ {}: skill al día ({})", a.name, sp.display());
            } else {
                outln!("● {}: skill → {}", a.name, sp.display());
                plan.push((sp.clone(), old, content));
            }
        }
    }
    if plan.is_empty() {
        outln!("Nada que cambiar.");
        return Ok(());
    }
    if dry_run {
        outln!("--dry-run: no se ha escrito nada.");
        return Ok(());
    }
    if !yes && !confirm() {
        outln!("Cancelado.");
        return Ok(());
    }
    for (p, _, new) in &plan {
        if let Some(parent) = p.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        let b = backup(p)?;
        let mut f = std::fs::File::create(p).map_err(|e| format!("{}: {e}", p.display()))?;
        f.write_all(new.as_bytes()).map_err(|e| e.to_string())?;
        match b {
            Some(b) => outln!("escrito {} (copia: {})", p.display(), b.display()),
            None => outln!("creado {}", p.display()),
        }
    }
    outln!("Listo. Reinicia el agente para que cargue el servidor MCP «reva».");
    Ok(())
}

/// Plugin de Claude Code: marketplace local con el plugin «reva» (servidor
/// MCP + skill). Se instala con `/plugin marketplace add <carpeta>` y
/// `/plugin install reva@reva`.
pub fn plugin(dir: &Path) -> R<()> {
    let skill = if reva_core::i18n::is_en() { SKILL_EN } else { SKILL_ES };
    let root = dir.join("reva");
    let files: Vec<(PathBuf, String)> = vec![
        (
            dir.join(".claude-plugin").join("marketplace.json"),
            serde_json::to_string_pretty(&json!({
                "name": "reva", "owner": { "name": "Kabra (@KabraxKing)" },
                "plugins": [{ "name": "reva", "source": "./reva", "description": "Reva: ingeniería inversa de binarios, apps y comportamiento en ejecución por MCP" }]
            })).map_err(|e| e.to_string())?,
        ),
        (
            root.join(".claude-plugin").join("plugin.json"),
            serde_json::to_string_pretty(&json!({
                "name": "reva", "version": env!("CARGO_PKG_VERSION"),
                "description": "Reva: análisis de binarios (Mach-O/ELF/PE), APK, .NET, Electron, iOS, firmware, capturas y ejecución en vivo, con evidencias",
                "author": { "name": "Kabra (@KabraxKing)" }, "license": "MIT OR Apache-2.0", "keywords": ["reverse-engineering", "mcp", "ios", "android", "binary-analysis"]
            })).map_err(|e| e.to_string())?,
        ),
        (
            root.join(".mcp.json"),
            serde_json::to_string_pretty(&json!({ "mcpServers": { "reva": { "type": "stdio", "command": exe(), "args": reva_args() } } })).map_err(|e| e.to_string())?,
        ),
        (root.join("skills").join("reva").join("SKILL.md"), skill.to_string()),
    ];
    for (p, c) in &files {
        if let Some(parent) = p.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        std::fs::write(p, c).map_err(|e| format!("{}: {e}", p.display()))?;
        outln!("escrito {}", p.display());
    }
    outln!("Plugin listo. En Claude Code: /plugin marketplace add {} y después /plugin install reva@reva", dir.display());
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn json_merge_keeps_other_servers() {
        let old = r#"{"mcpServers":{"other":{"command":"x"}},"theme":"dark"}"#;
        let new = updated(Fmt::JsonMcpServers, "cursor", old).unwrap();
        let v: Value = serde_json::from_str(&new).unwrap();
        assert_eq!(v["mcpServers"]["other"]["command"], "x");
        assert_eq!(v["theme"], "dark");
        assert_eq!(v["mcpServers"]["reva"]["args"][0], "mcp");
        // idempotente
        assert_eq!(updated(Fmt::JsonMcpServers, "cursor", &new).unwrap(), new);
        assert!(updated(Fmt::JsonMcpServers, "cursor", "{no json").is_err());
    }

    #[test]
    fn codex_toml_replace_and_append() {
        let old = "model = \"o3\"\n\n[mcp_servers.reva]\ncommand = \"old\"\nargs = []\n\n[other]\nx = 1\n";
        let new = updated(Fmt::CodexToml, "codex", old).unwrap();
        assert!(new.contains("[other]\nx = 1"));
        assert_eq!(new.matches("[mcp_servers.reva]").count(), 1);
        assert!(!new.contains("\"old\""));
        let fresh = updated(Fmt::CodexToml, "codex", "model = \"o3\"\n").unwrap();
        assert!(fresh.ends_with("args = [\"mcp\"]\n"));
        assert_eq!(updated(Fmt::CodexToml, "codex", &new).unwrap(), new);
    }

    #[test]
    fn grok_uses_toml_and_plugin_writes_files() {
        assert!(agents().iter().any(|a| a.id == "grok" && a.fmt == Fmt::CodexToml));
        let d = std::env::temp_dir().join(format!("reva-plugin-{}", std::process::id()));
        plugin(&d).unwrap();
        let m: Value = serde_json::from_str(&std::fs::read_to_string(d.join(".claude-plugin/marketplace.json")).unwrap()).unwrap();
        assert_eq!(m["plugins"][0]["source"], "./reva");
        let mcp: Value = serde_json::from_str(&std::fs::read_to_string(d.join("reva/.mcp.json")).unwrap()).unwrap();
        assert_eq!(mcp["mcpServers"]["reva"]["args"][0], "mcp");
        assert!(d.join("reva/skills/reva/SKILL.md").is_file());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn diff_shows_changes() {
        let d = diff("a\nb\nc\n", "a\nx\nc\n");
        assert_eq!(d, vec!["- b".to_string(), "+ x".to_string()]);
    }
}
