//! Desenmarañado de nombres: Swift (`$s…`, `_$s…`, `_T0…`), C++ Itanium
//! (`_Z…`), MSVC (`?…`) y Rust (`_R…`/legacy).

use symbolic_common::{Language, Name, NameMangling};
use symbolic_demangle::{Demangle, DemangleOptions};

/// Lenguaje probable por el prefijo del símbolo mangled.
pub fn language(sym: &str) -> Option<&'static str> {
    let s = sym.strip_prefix('_').unwrap_or(sym);
    if s.starts_with("$s")
        || s.starts_with("$S")
        || s.starts_with("_T0")
        || s.starts_with("$e")
        || s.starts_with("Tt")
    {
        Some("swift")
    } else if s.starts_with("_Z") || sym.starts_with("_Z") {
        Some("c++")
    } else if sym.starts_with('?') {
        Some("msvc")
    } else if s.starts_with("_R") {
        Some("rust")
    } else {
        None
    }
}

/// Nombres de clase Swift en el runtime ObjC (`_TtC4Demo5Vault`, `_TtCC…`,
/// `_TtP…_`): identificadores con longitud delante.
fn legacy_objc_name(sym: &str) -> Option<String> {
    let rest = sym.strip_prefix("_Tt")?;
    let mut chars = rest.char_indices().peekable();
    // Prefijos de tipo (C clase, V struct, O enum, P protocolo; anidados: CC…).
    while let Some(&(_, c)) = chars.peek() {
        if matches!(c, 'C' | 'V' | 'O' | 'P') {
            chars.next();
        } else {
            break;
        }
    }
    let mut parts: Vec<String> = Vec::new();
    let mut i = chars.peek().map(|x| x.0)?;
    let b = rest.as_bytes();
    if b.get(i) == Some(&b's') {
        parts.push("Swift".into());
        i += 1;
    }
    while i < b.len() {
        let start = i;
        while b.get(i).is_some_and(u8::is_ascii_digit) {
            i += 1;
        }
        if i == start {
            break;
        }
        let n: usize = rest.get(start..i)?.parse().ok()?;
        parts.push(rest.get(i..i + n)?.to_string());
        i += n;
    }
    let tail = rest.get(i..).unwrap_or("");
    if parts.len() < 2 || !(tail.is_empty() || tail == "_") {
        return None;
    }
    Some(parts.join("."))
}

/// Nombre legible, o `None` si no es un símbolo mangled reconocible.
pub fn demangle(sym: &str) -> Option<String> {
    language(sym)?;
    if let Some(n) = legacy_objc_name(sym) {
        return Some(n);
    }
    let lang = match language(sym) {
        Some("swift") => Language::Swift,
        Some("c++") => Language::Cpp,
        Some("rust") => Language::Rust,
        _ => Language::Unknown,
    };
    // Mach-O añade un `_` delante de los símbolos C/Swift.
    let candidates: [&str; 2] = [sym, sym.strip_prefix('_').unwrap_or(sym)];
    for c in candidates {
        let name = Name::new(c, NameMangling::Mangled, lang);
        if let Some(d) = name.demangle(DemangleOptions::complete()) {
            if d != c && !d.is_empty() {
                return Some(d);
            }
        }
    }
    None
}

/// Versión corta (sin tipos de parámetros) para listados.
pub fn demangle_short(sym: &str) -> Option<String> {
    if let Some(n) = legacy_objc_name(sym) {
        return Some(n);
    }
    let lang = match language(sym)? {
        "swift" => Language::Swift,
        "c++" => Language::Cpp,
        "rust" => Language::Rust,
        _ => Language::Unknown,
    };
    for c in [sym, sym.strip_prefix('_').unwrap_or(sym)] {
        let name = Name::new(c, NameMangling::Mangled, lang);
        if let Some(d) = name.demangle(DemangleOptions::name_only()) {
            if d != c && !d.is_empty() {
                return Some(d);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn swift_cpp_rust_msvc() {
        let s = demangle("_$s4Demo5VaultC6unlockySbSSF").unwrap();
        assert!(s.contains("Demo.Vault.unlock"), "{s}");
        assert_eq!(
            demangle_short("_$s4Demo5VaultC6unlockySbSSF").unwrap(),
            "Vault.unlock"
        );
        assert_eq!(demangle("_ZN3foo3barEv").unwrap(), "foo::bar()");
        assert!(demangle("?bar@foo@@QEAAXXZ").unwrap().contains("foo::bar"));
        assert!(demangle("_main").is_none());
        assert_eq!(demangle("_TtC4Demo5Vault").unwrap(), "Demo.Vault");
    }
}
