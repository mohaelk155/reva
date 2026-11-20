//! Unity IL2CPP `global-metadata.dat` (v24 … v31, v35+, v38/v39): cabecera,
//! tabla de cadenas, imágenes (ensamblados), literales de cadena.
//!
//! Las versiones cambian el orden y la forma de la cabecera (pares
//! offset/tamaño hasta v31; ternas offset/tamaño/cuenta desde v38), así que
//! las secciones se localizan validando su contenido, no por posición fija.

use crate::util::{cstr_at, find, Rd};
use crate::{Input, Report};
use reva_core::evidence::{Coverage, Location};
use serde_json::{json, Value};

const MAGIC: [u8; 4] = [0xaf, 0x1b, 0xb1, 0xfa];

pub fn sniff(i: &Input) -> bool {
    i.bytes.starts_with(&MAGIC)
}

struct Sec {
    off: usize,
    size: usize,
    count: Option<usize>,
}

fn header(b: &[u8], stride: usize) -> Vec<Sec> {
    let mut v = Vec::new();
    let mut r = Rd::at(b, 8);
    // la cabecera nunca supera ~ 0x200 bytes
    while r.pos + stride <= 0x200.min(b.len()) {
        let (Some(o), Some(s)) = (r.u32le(), r.u32le()) else {
            break;
        };
        let c = if stride == 12 {
            r.u32le().map(|c| c as usize)
        } else {
            None
        };
        v.push(Sec {
            off: o as usize,
            size: s as usize,
            count: c,
        });
    }
    v
}

pub fn inspect(i: &Input) -> Result<Report, String> {
    let b = &i.bytes;
    if !sniff(i) {
        return Err(
            "no es global-metadata.dat (magic 0xFAB11BAF ausente: ¿cifrado u ofuscado?)".into(),
        );
    }
    let mut r = Rd::at(b, 4);
    let version = r.i32le().ok_or("cabecera truncada")?;
    let mut rep = Report::new("il2cpp_metadata", "", Value::Null);
    if !(16..=45).contains(&version) {
        rep = rep.limit(
            "unknown_version",
            format!("versión {version} fuera del rango conocido"),
        );
    }
    let stride = if version >= 38 { 12 } else { 8 };
    let secs = header(b, stride);
    let in_bounds = |s: &Sec| {
        s.size > 0 && s.off >= 8 && s.off.checked_add(s.size).is_some_and(|e| e <= b.len())
    };
    // 1) Tabla de cadenas: la sección que contiene "<Module>\0".
    let strings_idx = secs
        .iter()
        .position(|s| in_bounds(s) && find(&b[s.off..s.off + s.size], b"<Module>\0").is_some())
        .ok_or("no se encontró la tabla de cadenas (metadatos protegidos/modificados)")?;
    let st = &secs[strings_idx];
    let str_at = |idx: i64| -> Option<String> {
        if idx < 0 || idx as usize >= st.size {
            return None;
        }
        cstr_at(b, st.off + idx as usize, 1024)
    };
    // 2) Imágenes: entradas cuyo primer campo (nameIndex) apunta a "*.dll".
    let mut images: Vec<Value> = Vec::new();
    let mut img_sec = None;
    'outer: for (k, s) in secs.iter().enumerate() {
        if !in_bounds(s) || k == strings_idx {
            continue;
        }
        for esz in [40usize, 32, 36, 44, 48] {
            if s.size % esz != 0 || s.size / esz == 0 || s.size / esz > 100_000 {
                continue;
            }
            let n = s.size / esz;
            let mut found = Vec::new();
            for e in 0..n {
                let mut er = Rd::at(b, s.off + e * esz);
                let (Some(name_ix), Some(asm), Some(ts), Some(tc)) =
                    (er.i32le(), er.i32le(), er.i32le(), er.u32le())
                else {
                    break;
                };
                match str_at(i64::from(name_ix)) {
                    Some(nm) if nm.ends_with(".dll") || nm.ends_with(".exe") => {
                        found.push(json!({ "name": nm, "assembly_index": asm, "type_start": ts, "type_count": tc }));
                    }
                    _ => break,
                }
            }
            if found.len() == n {
                images = found;
                img_sec = Some((k, esz));
                break 'outer;
            }
        }
    }
    if images.is_empty() {
        rep = rep.limit(
            "images_not_found",
            "no se localizaron las definiciones de imágenes",
        );
    }
    // 3) Literales de cadena: la primera sección (v24–v31: {length,dataIndex}).
    let mut literals: Vec<Value> = Vec::new();
    let mut literal_count = None;
    if let (Some(tab), Some(data)) = (secs.first(), secs.get(1)) {
        if stride == 8 && in_bounds(tab) && in_bounds(data) && tab.size % 8 == 0 {
            let n = tab.size / 8;
            literal_count = Some(n);
            let mut ok = true;
            for e in 0..n.min(500) {
                let mut lr = Rd::at(b, tab.off + e * 8);
                let (Some(len), Some(di)) = (lr.u32le(), lr.u32le()) else {
                    break;
                };
                let Some(s) = b
                    .get(data.off + di as usize..data.off + di as usize + len as usize)
                    .filter(|_| (di as usize + len as usize) <= data.size)
                else {
                    ok = false;
                    break;
                };
                literals.push(json!(String::from_utf8_lossy(s)));
            }
            if !ok {
                literals.clear();
                rep = rep.limit(
                    "literals_layout",
                    "la tabla de literales no tiene el formato {length,dataIndex} esperado",
                );
            }
        } else if stride == 12 {
            literal_count = tab.count;
            rep = rep.limit(
                "literals_v38",
                "v38+: los literales se cuentan pero no se decodifican (formato de índice nuevo)",
            );
        }
    }
    let type_total: u64 = images.iter().filter_map(|x| x["type_count"].as_u64()).sum();
    let unity = match version {
        24 => "Unity 2018.3–2019.x (v24.x)",
        27 => "Unity 2020.2–2021.1 (v27.x)",
        29 => "Unity 2021.2–2022.x (v29.x)",
        31 => "Unity 2022.3+/2023.1 (v31)",
        35..=37 => "Unity 2023.2+/6 preview",
        38 | 39 => "Unity 6 (v38/v39)",
        _ => "desconocido",
    };
    rep = rep.loc(
        Location::at_offset(st.off as u64).fact(format!("tabla de cadenas ({} bytes)", st.size)),
    );
    if let Some((k, esz)) = img_sec {
        if let Some(s) = secs.get(k) {
            rep = rep.loc(
                Location::at_offset(s.off as u64)
                    .fact(format!("{} imágenes × {esz} bytes", images.len())),
            );
        }
    }
    let mscorlib = images.iter().any(|x| x["name"] == "mscorlib.dll");
    rep.summary = format!(
        "IL2CPP metadata v{version} ({unity}): {} ensamblados, {type_total} tipos{}",
        images.len(),
        literal_count
            .map(|n| format!(", {n} literales"))
            .unwrap_or_default()
    );
    rep.data = json!({
        "version": version, "unity_hint": { "value": unity, "kind": "inferred" }, "header_layout": if stride == 12 { "offset/size/count" } else { "offset/size" },
        "sections": secs.iter().map(|s| json!({ "offset": s.off, "size": s.size, "count": s.count })).collect::<Vec<_>>(),
        "string_table": { "offset": st.off, "size": st.size }, "images": images, "type_definitions_total": type_total,
        "string_literal_count": literal_count, "string_literals_sample": literals, "has_mscorlib": mscorlib,
    });
    rep.coverage = Coverage::complete(1);
    Ok(rep.limit(
        "no_binary",
        "sin libil2cpp.so/GameAssembly.dll no se pueden asociar métodos a direcciones",
    ))
}
