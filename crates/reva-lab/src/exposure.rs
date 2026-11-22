//! `audit-release-exposure`: qué expone una release (carpeta, app, APK, IPA,
//! ZIP, web descargada o binario) que no debería: source maps con el código
//! fuente, información de depuración, secretos y claves, ficheros de
//! desarrollo (.git, .env, copias de seguridad), rutas y nombres de usuario
//! del equipo de compilación, y hosts internos o de staging.

use regex::Regex;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::OnceLock;

struct Rule {
    id: &'static str,
    severity: &'static str,
    re: &'static str,
    what: &'static str,
}

const RULES: &[Rule] = &[
    Rule { id: "private_key", severity: "critical", re: r"-----BEGIN (?:RSA |EC |DSA |OPENSSH |ENCRYPTED )?PRIVATE KEY-----", what: "clave privada" },
    Rule { id: "aws_access_key", severity: "critical", re: r"\b(?:AKIA|ASIA)[0-9A-Z]{16}\b", what: "clave de acceso de AWS" },
    Rule { id: "github_token", severity: "critical", re: r"\b(?:ghp|gho|ghs|ghr|github_pat)_[A-Za-z0-9_]{30,}\b", what: "token de GitHub" },
    Rule { id: "slack_token", severity: "high", re: r"\bxox[abprs]-[A-Za-z0-9-]{10,}\b", what: "token de Slack" },
    Rule { id: "stripe_secret", severity: "critical", re: r"\b(?:sk|rk)_live_[A-Za-z0-9]{20,}\b", what: "clave secreta de Stripe" },
    Rule { id: "google_api_key", severity: "medium", re: r"\bAIza[0-9A-Za-z_\-]{35}\b", what: "API key de Google (revisa sus restricciones)" },
    Rule { id: "openai_key", severity: "critical", re: r"\bsk-(?:proj-)?[A-Za-z0-9_\-]{32,}\b", what: "API key de OpenAI" },
    Rule { id: "anthropic_key", severity: "critical", re: r"\bsk-ant-[A-Za-z0-9_\-]{32,}\b", what: "API key de Anthropic" },
    Rule { id: "jwt", severity: "medium", re: r"\beyJ[A-Za-z0-9_-]{10,}\.eyJ[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}", what: "JWT embebido" },
    Rule { id: "password_assignment", severity: "high", re: r#"(?i)\b(?:password|passwd|pwd|secret|api_?key|client_?secret)\s*[:=]\s*["'][^"'\s]{6,}["']"#, what: "contraseña o secreto asignado en el código" },
    Rule { id: "connection_string", severity: "high", re: r"\b(?:mongodb(?:\+srv)?|postgres(?:ql)?|mysql|redis|amqp)://[^\s:@/]+:[^\s@/]+@[^\s/]+", what: "cadena de conexión con credenciales" },
    Rule { id: "firebase_db", severity: "low", re: r"https://[a-z0-9-]+\.firebaseio\.com", what: "base de datos de Firebase (comprueba sus reglas)" },
    Rule { id: "internal_host", severity: "low", re: r"\bhttps?://(?:localhost|127\.0\.0\.1|10\.\d+\.\d+\.\d+|192\.168\.\d+\.\d+|172\.(?:1[6-9]|2\d|3[01])\.\d+\.\d+|[a-z0-9.-]+\.(?:internal|local|lan|corp))(?::\d+)?\b", what: "host interno o de red privada" },
    Rule { id: "staging_host", severity: "low", re: r"\bhttps?://(?:staging|stage|dev|test|qa|uat|preprod)[.-][a-z0-9.-]+", what: "entorno de staging/desarrollo" },
    Rule { id: "build_user_path", severity: "low", re: r"(?:/Users/|/home/|C:\\Users\\)[A-Za-z0-9._-]{2,}[/\\]", what: "ruta del equipo de compilación (revela el usuario)" },
    Rule { id: "source_map_ref", severity: "medium", re: r"//[#@] sourceMappingURL=\S+\.map", what: "referencia a source map" },
];

fn rules() -> &'static Vec<(&'static Rule, Regex)> {
    static R: OnceLock<Vec<(&'static Rule, Regex)>> = OnceLock::new();
    R.get_or_init(|| RULES.iter().filter_map(|r| Regex::new(r.re).ok().map(|x| (r, x))).collect())
}

fn redact(s: &str) -> String {
    let n = s.chars().count();
    if n <= 10 {
        return s.to_string();
    }
    let head: String = s.chars().take(8).collect();
    format!("{head}… [{n} caracteres]")
}

struct Ctx {
    findings: Vec<Value>,
    files: u64,
    bytes: u64,
    by_rule: BTreeMap<String, u64>,
}

impl Ctx {
    fn add(&mut self, id: &str, sev: &str, path: &str, what: &str, evidence: Option<String>, fix: &str) {
        *self.by_rule.entry(id.to_string()).or_default() += 1;
        if self.by_rule.get(id).copied().unwrap_or(0) > 200 {
            return;
        }
        self.findings.push(json!({ "rule": id, "severity": sev, "path": path, "finding": what, "evidence": evidence, "fix": fix }));
    }
}

fn is_texty(name: &str, b: &[u8]) -> bool {
    let l = name.to_lowercase();
    [".js", ".mjs", ".cjs", ".ts", ".json", ".html", ".htm", ".xml", ".plist", ".txt", ".env", ".yml", ".yaml", ".properties", ".config", ".cfg", ".ini", ".map", ".css", ".md", ".sh", ".py", ".rb", ".php", ".strings", ".gradle", ".toml", ".conf"]
        .iter()
        .any(|e| l.ends_with(e))
        || b.iter().take(512).all(|c| *c == b'\n' || *c == b'\r' || *c == b'\t' || (0x20..0x7f).contains(c))
}

fn scan_text(ctx: &mut Ctx, path: &str, text: &str) {
    for (r, re) in rules() {
        for m in re.find_iter(text).take(20) {
            let fix = match r.id {
                "source_map_ref" => "no publiques los .map o quita la referencia sourceMappingURL en producción",
                "internal_host" | "staging_host" => "elimina URLs internas/de staging de la build de producción",
                "build_user_path" => "compila con rutas relativas (-fdebug-prefix-map, -trimpath, --remap-path-prefix)",
                _ => "revoca y rota el secreto, y muévelo a un servidor o almacén de secretos",
            };
            ctx.add(r.id, r.severity, path, r.what, Some(redact(m.as_str())), fix);
        }
    }
}

fn scan_binary(ctx: &mut Ctx, path: &str, b: &[u8]) {
    // información de depuración
    let secs = reva_artifacts_sections(b);
    if secs.iter().any(|s| s.starts_with(".debug_info") || s == "__debug_info") {
        ctx.add("debug_info", "medium", path, "el binario incluye DWARF (nombres, tipos, rutas de fuentes)", None, "distribuye binarios sin depuración (strip / -g0) y guarda los símbolos aparte");
    }
    if let Some(p) = find(b, b"RSDS") {
        if let Some(pdb) = b.get(p + 24..(p + 24 + 260).min(b.len())) {
            let s: String = pdb.iter().take_while(|c| **c != 0).map(|c| *c as char).collect();
            if s.to_lowercase().ends_with(".pdb") {
                ctx.add("pdb_path", "low", path, "ruta del PDB en el binario (revela rutas del equipo de compilación)", Some(s), "usa /PDBALTPATH o rutas relativas");
            }
        }
    }
    // texto dentro del binario (strings)
    let mut cur = Vec::new();
    let mut text = String::new();
    for &c in b.iter().take(64 << 20) {
        if (0x20..0x7f).contains(&c) {
            cur.push(c);
        } else {
            if cur.len() >= 8 {
                text.push_str(&String::from_utf8_lossy(&cur));
                text.push('\n');
            }
            cur.clear();
        }
    }
    scan_text(ctx, path, &text);
}

fn reva_artifacts_sections(b: &[u8]) -> Vec<String> {
    match goblin::Object::parse(b) {
        Ok(goblin::Object::Elf(e)) => e.section_headers.iter().filter_map(|s| e.shdr_strtab.get_at(s.sh_name).map(str::to_string)).collect(),
        Ok(goblin::Object::Mach(goblin::mach::Mach::Binary(m))) => m.segments.sections().flatten().filter_map(Result::ok).map(|(s, _)| s.name().unwrap_or("").to_string()).collect(),
        _ => vec![],
    }
}

fn find(h: &[u8], n: &[u8]) -> Option<usize> {
    h.windows(n.len()).position(|w| w == n)
}

fn check_name(ctx: &mut Ctx, path: &str) {
    let l = path.to_lowercase().replace('\\', "/");
    let base = l.rsplit('/').next().unwrap_or(&l).to_string();
    let rules: &[(&str, &str, bool, &str, &str)] = &[
        (".git/config", "critical", l.contains(".git/") , "repositorio .git publicado (historial y posibles secretos)", "excluye .git de la release"),
        (".env", "critical", base == ".env" || base.starts_with(".env."), "fichero .env publicado", "no incluyas .env en la release"),
        ("source_map", "medium", base.ends_with(".js.map") || base.ends_with(".css.map") || base.ends_with(".mjs.map"), "source map publicado", "no publiques los .map en producción"),
        ("backup_file", "low", base.ends_with(".bak") || base.ends_with(".orig") || base.ends_with(".swp") || base.ends_with('~') || base.ends_with(".old"), "copia de seguridad o temporal", "límpiala antes de publicar"),
        ("ds_store", "low", base == ".ds_store", ".DS_Store (lista ficheros de la carpeta)", "excluye .DS_Store"),
        ("private_key_file", "critical", base.ends_with(".pem") || base.ends_with(".p12") || base.ends_with(".pfx") || base.ends_with(".keystore") || base.ends_with(".jks") || base == "id_rsa" || base.ends_with(".key"), "fichero de clave o certificado con clave privada", "no distribuyas claves; revócalas si ya se publicaron"),
        ("dsym", "medium", l.contains(".dsym/"), "dSYM publicado (símbolos completos)", "sube los dSYM solo al servicio de crashes"),
        ("pdb_file", "medium", base.ends_with(".pdb"), "PDB publicado (símbolos completos)", "no distribuyas PDBs"),
        ("npmrc", "high", base == ".npmrc" || base == ".pypirc" || base == ".netrc", "configuración con posibles tokens de registro", "elimínala de la release"),
        ("sql_dump", "high", base.ends_with(".sql") || base.ends_with(".sqlite") || base.ends_with(".db"), "base de datos o volcado SQL", "comprueba que no contiene datos reales"),
        ("test_files", "info", l.contains("/test/") || l.contains("/tests/") || l.contains("__tests__"), "ficheros de test en la release", "exclúyelos del empaquetado"),
    ];
    for (id, sev, hit, what, fix) in rules {
        if *hit {
            ctx.add(id, sev, path, what, None, fix);
        }
    }
}

fn scan_blob(ctx: &mut Ctx, path: &str, b: &[u8], depth: usize) {
    ctx.files += 1;
    ctx.bytes += b.len() as u64;
    check_name(ctx, path);
    let l = path.to_lowercase();
    if l.ends_with(".map") {
        if let Ok(v) = serde_json::from_slice::<Value>(b) {
            let n = v["sourcesContent"].as_array().map_or(0, |a| a.iter().filter(|x| x.is_string()).count());
            if n > 0 {
                ctx.add("source_map_sources", "high", path, "el source map incluye el código fuente original (sourcesContent)", Some(format!("{n} ficheros fuente")), "genera los mapas sin sourcesContent o no los publiques");
            }
        }
    }
    let is_zip = b.starts_with(b"PK\x03\x04");
    if is_zip && depth < 3 {
        if let Ok(mut z) = zip::ZipArchive::new(std::io::Cursor::new(b)) {
            for k in 0..z.len().min(100_000) {
                let Ok(mut f) = z.by_index(k) else { continue };
                if f.is_dir() || f.size() > 64 << 20 {
                    continue;
                }
                let name = format!("{path}!/{}", f.name());
                let mut data = Vec::new();
                use std::io::Read;
                if f.read_to_end(&mut data).is_ok() {
                    scan_blob(ctx, &name, &data, depth + 1);
                }
            }
        }
        return;
    }
    if b.starts_with(b"\x7fELF") || b.starts_with(b"MZ") || b.get(..4).is_some_and(|m| m == [0xcf, 0xfa, 0xed, 0xfe] || m == [0xca, 0xfe, 0xba, 0xbe]) || l.ends_with(".dex") || l.ends_with(".dll") || l.ends_with(".so") || l.ends_with(".dylib") {
        scan_binary(ctx, path, b);
    } else if is_texty(path, b) && b.len() <= 32 << 20 {
        scan_text(ctx, path, &String::from_utf8_lossy(b));
    }
}

/// Audita una ruta (fichero o carpeta).
pub fn audit(path: &Path) -> Result<Value, String> {
    let mut ctx = Ctx { findings: vec![], files: 0, bytes: 0, by_rule: BTreeMap::new() };
    if path.is_dir() {
        let mut stack = vec![path.to_path_buf()];
        while let Some(d) = stack.pop() {
            let Ok(rd) = std::fs::read_dir(&d) else { continue };
            for e in rd.flatten() {
                let p = e.path();
                let rel = p.strip_prefix(path).unwrap_or(&p).to_string_lossy().replace('\\', "/");
                if p.is_dir() {
                    let n = e.file_name().to_string_lossy().to_string();
                    if n == ".git" {
                        ctx.add(".git/config", "critical", &rel, "repositorio .git publicado (historial y posibles secretos)", std::fs::read_to_string(p.join("config")).ok().and_then(|c| c.lines().find(|l| l.trim_start().starts_with("url")).map(|l| l.trim().to_string())), "excluye .git de la release");
                        continue;
                    }
                    if n == "node_modules" {
                        ctx.add("node_modules", "info", &rel, "node_modules incluido (revisa dependencias de desarrollo)", None, "empaqueta solo dependencias de producción");
                        continue;
                    }
                    if ctx.files < 200_000 {
                        stack.push(p);
                    }
                } else if let Ok(md) = e.metadata() {
                    if md.len() <= 256 << 20 {
                        if let Ok(b) = std::fs::read(&p) {
                            scan_blob(&mut ctx, &rel, &b, 0);
                        }
                    }
                }
            }
        }
    } else {
        let b = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        scan_blob(&mut ctx, &name, &b, 0);
    }
    let order = |s: &str| match s {
        "critical" => 0,
        "high" => 1,
        "medium" => 2,
        "low" => 3,
        _ => 4,
    };
    ctx.findings.sort_by_key(|f| order(f["severity"].as_str().unwrap_or("")));
    let mut sev: BTreeMap<String, u64> = BTreeMap::new();
    for f in &ctx.findings {
        *sev.entry(f["severity"].as_str().unwrap_or("").to_string()).or_default() += 1;
    }
    let worst = ctx.findings.first().and_then(|f| f["severity"].as_str()).unwrap_or("none").to_string();
    Ok(json!({
        "path": path.to_string_lossy(), "files_scanned": ctx.files, "bytes_scanned": ctx.bytes,
        "verdict": match worst.as_str() { "critical" | "high" => "exposes_sensitive_material", "medium" => "review_recommended", "none" => "nothing_found", _ => "minor_issues" },
        "by_severity": sev, "by_rule": ctx.by_rule, "findings": ctx.findings,
        "note": "detección estática por patrones: confirma cada hallazgo; los secretos se muestran recortados",
    }))
}
