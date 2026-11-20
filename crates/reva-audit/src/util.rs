//! Utilidades compartidas por las etapas.

use crate::{Ctx, Evidence};
use reva_analysis::{StringItem, StringKind, XrefKind};
use reva_arch::arm64::{decode, Flow, Op};
use reva_core::Va;
use std::collections::BTreeMap;

/// Uso de una API: instrucción que la llama y descripción (`func+0x10`).
#[derive(Debug, Clone)]
pub struct Site {
    pub api: String,
    pub at: Va,
    pub desc: String,
    /// Cómo se llega: `call`, `tailcall`, `indirect` (blr resuelto), `dlsym`, `msgSend`.
    pub via: &'static str,
}

impl Site {
    pub fn evidence(&self) -> Evidence {
        Evidence::at(
            self.at,
            format!("{} — {} ({})", self.api, self.desc, self.via),
        )
    }
}

/// Normaliza un nombre de import (`_ptrace` → `ptrace`).
pub fn bare(name: &str) -> &str {
    name.strip_prefix('_').unwrap_or(name)
}

impl Ctx<'_, '_> {
    /// Sitios donde se usa cualquiera de las APIs (`names` sin `_` inicial):
    /// llamadas a stubs, `blr` resueltos y cadenas pasadas a `dlsym`.
    pub fn api_sites(&self, names: &[&str]) -> Vec<Site> {
        let mut out = Vec::new();
        for st in &self.an.stubs {
            let b = bare(&st.name);
            if !names.contains(&b) {
                continue;
            }
            for x in self.an.xrefs_to(st.address) {
                if matches!(x.kind, XrefKind::Call | XrefKind::TailCall) {
                    out.push(Site {
                        api: b.to_string(),
                        at: x.from,
                        desc: self.an.describe(x.from),
                        via: if x.kind == XrefKind::Call {
                            "call"
                        } else {
                            "tailcall"
                        },
                    });
                }
            }
        }
        for (&at, n) in &self.an.indirect_names {
            let b = bare(n);
            if names.contains(&b) {
                out.push(Site {
                    api: b.to_string(),
                    at,
                    desc: self.an.describe(at),
                    via: "indirect",
                });
            }
        }
        // Símbolos resueltos dinámicamente: string con el nombre exacto usada en código.
        let dyn_lookup = self
            .an
            .stubs
            .iter()
            .any(|s| matches!(bare(&s.name), "dlsym" | "dlopen"));
        if dyn_lookup {
            for s in &self.an.strings {
                if names.contains(&s.value.as_str()) {
                    for x in self.an.string_xrefs(s) {
                        if !matches!(x.kind, XrefKind::DataPtr) {
                            out.push(Site {
                                api: s.value.clone(),
                                at: x.from,
                                desc: self.an.describe(x.from),
                                via: "dlsym",
                            });
                        }
                    }
                }
            }
        }
        out.sort_by_key(|s| s.at);
        out.dedup_by_key(|s| (s.at, s.api.clone()));
        out
    }

    /// `objc_msgSend` con alguno de esos selectores (o receptor de esas clases si `classes` no está vacío).
    pub fn msg_sites(&self, selectors: &[&str], classes: &[&str]) -> Vec<Site> {
        self.an
            .msgsends
            .iter()
            .filter(|m| {
                selectors.contains(&m.selector.as_str())
                    || match &m.receiver {
                        reva_analysis::Receiver::Class(c)
                        | reva_analysis::Receiver::Instance(c) => classes.contains(&c.as_str()),
                        _ => false,
                    }
            })
            .map(|m| Site {
                api: m.label.clone(),
                at: m.call,
                desc: self.an.describe(m.call),
                via: "msgSend",
            })
            .collect()
    }

    /// ¿Implementa el binario este selector (en alguna clase)?
    pub fn implements(&self, selector: &str) -> Vec<(String, Va)> {
        let mut v = Vec::new();
        for c in &self.objc.classes {
            for (k, m) in c.all_methods() {
                if m.name == selector {
                    if let Some(imp) = m.imp {
                        v.push((format!("{k}[{} {}]", c.name, m.name), imp));
                    }
                }
            }
        }
        v
    }

    /// Strings "de usuario" (sin metadatos ObjC ni bytes que respaldan CFStrings).
    pub fn user_strings(&self) -> impl Iterator<Item = &StringItem> {
        self.an.strings.iter().filter(|s| {
            !self.an.is_cfstring_backing(s)
                && !matches!(
                    s.kind,
                    StringKind::ObjcMethName | StringKind::ObjcClassName | StringKind::ObjcMethType
                )
        })
    }

    /// Instrucciones de código que usan la string.
    pub fn string_users(&self, s: &StringItem) -> Vec<Va> {
        self.an
            .string_xrefs(s)
            .into_iter()
            .filter(|x| x.kind != XrefKind::DataPtr)
            .map(|x| x.from)
            .collect()
    }

    pub fn string_evidence(&self, s: &StringItem) -> Evidence {
        let users = self.string_users(s);
        let who: Vec<String> = users.iter().take(3).map(|&u| self.an.describe(u)).collect();
        let tail = if who.is_empty() {
            " (sin referencias en código)".to_string()
        } else {
            format!(" ← {}", who.join(", "))
        };
        Evidence::at(s.address, format!("\"{}\"{tail}", short(&s.value, 120)))
    }

    /// Valores inmediatos de registros justo antes de una llamada (`mov wN, #imm`),
    /// buscando hacia atrás dentro de la misma función (máx. 16 instrucciones).
    pub fn const_args(&self, call: Va, regs: &[u8]) -> BTreeMap<u8, u64> {
        let mut out = BTreeMap::new();
        let Some(f) = self.an.function_containing(call) else {
            return out;
        };
        let mut pc = call;
        let mut killed: Vec<u8> = Vec::new();
        for _ in 0..16 {
            if pc <= f.start {
                break;
            }
            pc -= 4;
            let Some(w) = self.img.read_u32(pc) else {
                break;
            };
            let s = decode(pc, w);
            if matches!(
                s.flow,
                Flow::Call(_) | Flow::IndirectCall(_) | Flow::Return | Flow::Jump(_)
            ) {
                break;
            }
            if let Op::MovImm { rd, imm } = s.op {
                if regs.contains(&rd) && !out.contains_key(&rd) && !killed.contains(&rd) {
                    out.insert(rd, imm);
                }
            }
            for r in s.defs.iter() {
                if !out.contains_key(&r) {
                    killed.push(r);
                }
            }
        }
        out
    }

    /// Funciones (inicio) de una lista de sitios, sin repetir.
    pub fn owners(&self, sites: &[Site]) -> Vec<String> {
        let mut v: Vec<String> = sites
            .iter()
            .filter_map(|s| self.an.function_containing(s.at).map(|f| f.name.clone()))
            .collect();
        v.sort();
        v.dedup();
        v
    }
}

/// Entropía de Shannon en bits por byte.
pub fn entropy(b: &[u8]) -> f64 {
    if b.is_empty() {
        return 0.0;
    }
    let mut c = [0u32; 256];
    for &x in b {
        if let Some(v) = c.get_mut(x as usize) {
            *v += 1;
        }
    }
    let n = b.len() as f64;
    c.iter()
        .filter(|&&v| v > 0)
        .map(|&v| {
            let p = f64::from(v) / n;
            -p * p.log2()
        })
        .sum()
}

pub fn short(s: &str, n: usize) -> String {
    let clean: String = s.chars().map(|c| if c == '\n' { '⏎' } else { c }).collect();
    if clean.chars().count() > n {
        format!("{}…", clean.chars().take(n).collect::<String>())
    } else {
        clean
    }
}

pub fn hex(b: &[u8]) -> String {
    b.iter()
        .map(|x| format!("{x:02x}"))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Lector mínimo de plist XML: `clave → valor` (strings, booleanos, enteros;
/// arrays y dicts se resumen). Suficiente para Info.plist y entitlements.
pub fn plist_keys(xml: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut rest = xml;
    while let Some(k0) = rest.find("<key>") {
        let after = rest.get(k0 + 5..).unwrap_or("");
        let Some(k1) = after.find("</key>") else {
            break;
        };
        let key = after.get(..k1).unwrap_or("").trim().to_string();
        let tail = after.get(k1 + 6..).unwrap_or("").trim_start();
        let value = if tail.starts_with("<true/>") {
            "true".to_string()
        } else if tail.starts_with("<false/>") {
            "false".to_string()
        } else if let Some(v) = tail.strip_prefix("<string>") {
            v.split("</string>").next().unwrap_or("").to_string()
        } else if let Some(v) = tail.strip_prefix("<integer>") {
            v.split("</integer>").next().unwrap_or("").to_string()
        } else if tail.starts_with("<array") {
            let body = tail.split("</array>").next().unwrap_or("");
            let items: Vec<&str> = body
                .split("<string>")
                .skip(1)
                .filter_map(|x| x.split("</string>").next())
                .collect();
            format!("[{}]", items.join(", "))
        } else if tail.starts_with("<dict") {
            "{…}".to_string()
        } else {
            String::new()
        };
        out.push((key, value));
        rest = after.get(k1 + 6..).unwrap_or("");
    }
    out
}

/// Decodificación base64 estándar (para mostrar blobs embebidos).
pub fn base64_decode(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut buf = 0u32;
    let mut bits = 0;
    for c in s.trim().bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' => break,
            _ => return None,
        };
        buf = (buf << 6) | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buf >> bits) as u8);
            buf &= (1 << bits) - 1;
        }
    }
    Some(out)
}

pub fn printable_ratio(b: &[u8]) -> f64 {
    if b.is_empty() {
        return 0.0;
    }
    b.iter()
        .filter(|&&c| (0x20..0x7f).contains(&c) || c == b'\n' || c == b'\t')
        .count() as f64
        / b.len() as f64
}

/// IPv4 dentro de un texto (`a.b.c.d` con octetos ≤ 255), opcionalmente con `:puerto`.
pub fn find_ipv4(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    for tok in s.split(|c: char| !(c.is_ascii_digit() || c == '.' || c == ':')) {
        let (ip, port) = tok
            .split_once(':')
            .map(|(a, b)| (a, Some(b)))
            .unwrap_or((tok, None));
        let parts: Vec<&str> = ip.split('.').collect();
        if parts.len() == 4
            && parts
                .iter()
                .all(|p| !p.is_empty() && p.len() <= 3 && p.parse::<u16>().is_ok_and(|v| v <= 255))
            && ip != "0.0.0.0"
        {
            match port.filter(|p| !p.is_empty() && p.parse::<u16>().is_ok()) {
                Some(p) => out.push(format!("{ip}:{p}")),
                None => out.push(ip.to_string()),
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plist() {
        let x = "<plist><dict><key>get-task-allow</key><true/><key>application-identifier</key><string>ABCDE.com.x</string><key>keychain-access-groups</key><array><string>A.*</string><string>B</string></array></dict></plist>";
        let k = plist_keys(x);
        assert_eq!(k[0], ("get-task-allow".into(), "true".into()));
        assert_eq!(k[1].1, "ABCDE.com.x");
        assert_eq!(k[2].1, "[A.*, B]");
    }

    #[test]
    fn b64_and_ip() {
        assert_eq!(base64_decode("aG9sYQ==").as_deref(), Some(&b"hola"[..]));
        assert_eq!(
            find_ipv4("fallback 203.0.113.77:9001 y 10.0.0.1"),
            vec!["203.0.113.77:9001", "10.0.0.1"]
        );
        assert!(
            find_ipv4("version 1.2.3.4.5").is_empty() || find_ipv4("version 1.2.3.4.5").len() <= 1
        );
        assert!(find_ipv4("1.1.1").is_empty());
    }
}
