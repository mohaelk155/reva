//! Modelos de IA: GGUF (metadatos KV, tensores, cuantización) y safetensors
//! (cabecera JSON, dtypes, formas, parámetros).

use crate::util::Rd;
use crate::{Input, Report};
use reva_core::evidence::{Coverage, Location};
use serde_json::{json, Map, Value};

pub fn sniff_gguf(i: &Input) -> bool {
    i.bytes.starts_with(b"GGUF")
}

pub fn sniff_safetensors(i: &Input) -> bool {
    let b = &i.bytes;
    if b.len() < 10 {
        return false;
    }
    let n = u64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]) as usize;
    n > 1 && n < 100 << 20 && n + 8 <= b.len() && b[8] == b'{'
}

fn gguf_type(t: u32) -> &'static str {
    match t {
        0 => "F32",
        1 => "F16",
        2 => "Q4_0",
        3 => "Q4_1",
        6 => "Q5_0",
        7 => "Q5_1",
        8 => "Q8_0",
        9 => "Q8_1",
        10 => "Q2_K",
        11 => "Q3_K",
        12 => "Q4_K",
        13 => "Q5_K",
        14 => "Q6_K",
        15 => "Q8_K",
        16 => "IQ2_XXS",
        17 => "IQ2_XS",
        18 => "IQ3_XXS",
        19 => "IQ1_S",
        20 => "IQ4_NL",
        21 => "IQ3_S",
        22 => "IQ2_S",
        23 => "IQ4_XS",
        24 => "I8",
        25 => "I16",
        26 => "I32",
        27 => "I64",
        28 => "F64",
        29 => "IQ1_M",
        30 => "BF16",
        34 => "TQ1_0",
        35 => "TQ2_0",
        39 => "MXFP4",
        _ => "?",
    }
}

fn gguf_str(r: &mut Rd<'_>) -> Option<String> {
    let n = r.u64le()? as usize;
    if n > 64 << 20 {
        return None;
    }
    Some(String::from_utf8_lossy(r.bytes(n)?).into_owned())
}

fn gguf_val(r: &mut Rd<'_>, t: u32, depth: usize) -> Option<Value> {
    Some(match t {
        0 => json!(r.u8()?),
        1 => json!(r.u8()? as i8),
        2 => json!(r.u16le()?),
        3 => json!(r.u16le()? as i16),
        4 => json!(r.u32le()?),
        5 => json!(r.i32le()?),
        6 => json!(f32::from_bits(r.u32le()?)),
        7 => json!(r.u8()? != 0),
        8 => json!(gguf_str(r)?),
        9 => {
            if depth > 4 {
                return None;
            }
            let et = r.u32le()?;
            let n = r.u64le()?;
            let mut v = Vec::new();
            let mut shown = 0u64;
            for _ in 0..n {
                let x = gguf_val(r, et, depth + 1)?;
                if shown < 64 {
                    v.push(x);
                    shown += 1;
                }
            }
            if n > 64 {
                json!({ "array_len": n, "first": v })
            } else {
                json!(v)
            }
        }
        10 => json!(r.u64le()?),
        11 => json!(r.u64le()? as i64),
        12 => json!(f64::from_bits(r.u64le()?)),
        _ => return None,
    })
}

pub fn inspect_gguf(i: &Input) -> Result<Report, String> {
    let b = &i.bytes;
    let mut r = Rd::at(b, 4);
    let ver = r.u32le().ok_or("cabecera GGUF truncada")?;
    let (nt, nkv) = if ver == 1 {
        (
            u64::from(r.u32le().unwrap_or(0)),
            u64::from(r.u32le().unwrap_or(0)),
        )
    } else {
        (r.u64le().unwrap_or(0), r.u64le().unwrap_or(0))
    };
    let mut rep = Report::new("gguf", "", Value::Null);
    let mut kv = Map::new();
    for _ in 0..nkv.min(100_000) {
        let Some(k) = gguf_str(&mut r) else { break };
        let Some(t) = r.u32le() else { break };
        let Some(v) = gguf_val(&mut r, t, 0) else {
            rep = rep.limit("kv_parse", format!("valor ilegible en la clave {k}"));
            break;
        };
        kv.insert(k, v);
    }
    let mut tensors = Vec::new();
    let mut types: std::collections::BTreeMap<String, u64> = Default::default();
    let mut params: u128 = 0;
    for _ in 0..nt.min(1_000_000) {
        let Some(name) = gguf_str(&mut r) else { break };
        let Some(nd) = r.u32le() else { break };
        let dims: Option<Vec<u64>> = (0..nd.min(8)).map(|_| r.u64le()).collect();
        let Some(dims) = dims else { break };
        let (Some(t), Some(off)) = (r.u32le(), r.u64le()) else {
            break;
        };
        let n: u128 = dims
            .iter()
            .try_fold(1u128, |a, &d| a.checked_mul(u128::from(d)))
            .unwrap_or(0);
        params = params.saturating_add(n);
        *types.entry(gguf_type(t).into()).or_default() += 1;
        if tensors.len() < 2000 {
            tensors
                .push(json!({ "name": name, "shape": dims, "type": gguf_type(t), "offset": off }));
        }
    }
    if tensors.len() as u64 != nt {
        rep = rep.limit(
            "tensor_list",
            format!(
                "se leyeron {} de {nt} tensores (lista recortada o truncada)",
                tensors.len()
            ),
        );
    }
    let arch = kv
        .get("general.architecture")
        .and_then(Value::as_str)
        .unwrap_or("?")
        .to_string();
    let name = kv
        .get("general.name")
        .and_then(Value::as_str)
        .map(str::to_string);
    let tmpl = kv.get("tokenizer.chat_template").is_some();
    // Los tokens del vocabulario se recortan arriba (array > 64).
    rep = rep.loc(Location::at_offset(0).fact(format!("GGUF v{ver}")));
    rep.summary = format!(
        "GGUF v{ver} {arch}{}: {nt} tensores, {} parámetros",
        name.as_ref().map(|n| format!(" ({n})")).unwrap_or_default(),
        human(params)
    );
    rep.data = json!({ "version": ver, "architecture": arch, "name": name, "tensor_count": nt, "kv_count": nkv, "parameters": params.to_string(), "tensor_types": types, "has_chat_template": tmpl, "metadata": kv, "tensors": tensors });
    rep.coverage = Coverage::complete(nt);
    Ok(rep)
}

pub fn inspect_safetensors(i: &Input) -> Result<Report, String> {
    let b = &i.bytes;
    if !sniff_safetensors(i) {
        return Err("no es un fichero safetensors".into());
    }
    let n = u64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]) as usize;
    let hdr: Map<String, Value> =
        serde_json::from_slice(&b[8..8 + n]).map_err(|e| format!("cabecera JSON inválida: {e}"))?;
    let mut rep = Report::new("safetensors", "", Value::Null);
    let mut tensors = Vec::new();
    let mut params: u128 = 0;
    let mut dtypes: std::collections::BTreeMap<String, u64> = Default::default();
    let mut bad = 0;
    let data_len = (b.len() - 8 - n) as u64;
    for (k, v) in &hdr {
        if k == "__metadata__" {
            continue;
        }
        let shape: Vec<u64> = v["shape"]
            .as_array()
            .map(|a| a.iter().filter_map(Value::as_u64).collect())
            .unwrap_or_default();
        let dt = v["dtype"].as_str().unwrap_or("?").to_string();
        let off = v["data_offsets"]
            .as_array()
            .map(|a| a.iter().filter_map(Value::as_u64).collect::<Vec<_>>())
            .unwrap_or_default();
        if off.len() != 2 || off[1] > data_len || off[0] > off[1] {
            bad += 1;
        }
        params = params.saturating_add(
            shape
                .iter()
                .try_fold(1u128, |a, &d| a.checked_mul(u128::from(d)))
                .unwrap_or(0),
        );
        *dtypes.entry(dt.clone()).or_default() += 1;
        if tensors.len() < 2000 {
            tensors.push(json!({ "name": k, "dtype": dt, "shape": shape, "data_offsets": off }));
        }
    }
    if bad > 0 {
        rep = rep.limit("bad_offsets", format!("{bad} tensores con offsets fuera del bloque de datos (fichero truncado o fragmento)"));
    }
    rep = rep.loc(Location::at_offset(8).fact(format!("cabecera JSON ({n} bytes)")));
    rep.summary = format!(
        "safetensors: {} tensores, {} parámetros, dtypes {}",
        hdr.len()
            .saturating_sub(usize::from(hdr.contains_key("__metadata__"))),
        human(params),
        dtypes.keys().cloned().collect::<Vec<_>>().join("/")
    );
    rep.data = json!({ "header_size": n, "metadata": hdr.get("__metadata__"), "parameters": params.to_string(), "dtypes": dtypes, "tensors": tensors });
    rep.coverage = Coverage::complete(hdr.len() as u64);
    Ok(rep)
}

fn human(n: u128) -> String {
    let f = n as f64;
    if f >= 1e9 {
        format!("{:.2}B", f / 1e9)
    } else if f >= 1e6 {
        format!("{:.1}M", f / 1e6)
    } else {
        n.to_string()
    }
}
