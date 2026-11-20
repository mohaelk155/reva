//! Archivos ASAR de Electron (cabecera Pickle + JSON + datos concatenados).

use serde::Serialize;
use serde_json::Value;

#[derive(Debug, Clone, Serialize)]
pub struct Entry {
    pub path: String,
    pub size: u64,
    pub offset: u64,
    pub unpacked: bool,
    pub executable: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub integrity: Option<String>,
}

pub struct Asar {
    pub header_json_len: usize,
    pub data_start: usize,
    pub entries: Vec<Entry>,
    pub header_hash_input: Vec<u8>,
}

fn u32le(b: &[u8], o: usize) -> Option<u32> {
    b.get(o..o + 4)
        .and_then(|x| x.try_into().ok())
        .map(u32::from_le_bytes)
}

pub fn is_asar(b: &[u8]) -> bool {
    u32le(b, 0) == Some(4)
        && b.get(16) == Some(&b'{')
        && b.get(16..26).is_some_and(|x| x.starts_with(b"{\"files\""))
}

pub fn parse(b: &[u8]) -> Result<Asar, String> {
    if u32le(b, 0) != Some(4) {
        return Err("no es un ASAR (cabecera Pickle inválida)".into());
    }
    let header_size = u32le(b, 4).ok_or("ASAR truncado")? as usize;
    let json_len = u32le(b, 12).ok_or("ASAR truncado")? as usize;
    let json = b
        .get(16..16 + json_len)
        .ok_or("cabecera JSON del ASAR truncada")?;
    let v: Value = serde_json::from_slice(json)
        .map_err(|e| format!("cabecera JSON del ASAR inválida: {e}"))?;
    let mut entries = Vec::new();
    walk(&v, "", &mut entries, 0);
    Ok(Asar {
        header_json_len: json_len,
        data_start: 8 + header_size,
        entries,
        header_hash_input: json.to_vec(),
    })
}

fn walk(v: &Value, prefix: &str, out: &mut Vec<Entry>, depth: usize) {
    if depth > 64 || out.len() > 500_000 {
        return;
    }
    let Some(files) = v.get("files").and_then(Value::as_object) else {
        return;
    };
    for (name, node) in files {
        let path = if prefix.is_empty() {
            name.clone()
        } else {
            format!("{prefix}/{name}")
        };
        if node.get("files").is_some() {
            walk(node, &path, out, depth + 1);
        } else if node.get("link").is_some() {
            continue;
        } else {
            out.push(Entry {
                size: node.get("size").and_then(Value::as_u64).unwrap_or(0),
                offset: node
                    .get("offset")
                    .and_then(|o| {
                        o.as_str()
                            .and_then(|s| s.parse().ok())
                            .or_else(|| o.as_u64())
                    })
                    .unwrap_or(0),
                unpacked: node
                    .get("unpacked")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
                executable: node
                    .get("executable")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
                integrity: node
                    .get("integrity")
                    .and_then(|i| i.get("hash"))
                    .and_then(Value::as_str)
                    .map(str::to_string),
                path,
            });
        }
    }
}

impl Asar {
    /// Contenido de un fichero empaquetado (los `unpacked` están fuera del ASAR).
    pub fn read<'a>(&self, b: &'a [u8], e: &Entry) -> Option<&'a [u8]> {
        if e.unpacked {
            return None;
        }
        let s = self.data_start.checked_add(e.offset as usize)?;
        b.get(s..s.checked_add(e.size as usize)?)
    }
}
