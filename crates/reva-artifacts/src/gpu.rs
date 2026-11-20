//! Código GPU embebido: CUDA fatbin (`.nv_fatbin`, magic 0xBA55ED50) con cubins
//! SM y PTX, y HIP/ROCm (`.hip_fatbin`, bundles clang offload con code objects AMDGPU).

use crate::util::{find, find_all, Rd};
use crate::{Input, Report};
use reva_core::evidence::{Coverage, Location};
use serde_json::{json, Value};

const CUDA_MAGIC: [u8; 4] = [0x50, 0xed, 0x55, 0xba];
const HIP_MAGIC: &[u8] = b"__CLANG_OFFLOAD_BUNDLE__";

pub fn sniff(i: &Input) -> bool {
    let b = &i.bytes;
    find(b, HIP_MAGIC).is_some()
        || (crate::util::section(b, &[".nv_fatbin", "__nv_fatbin", ".nvFatBinSegment"]).is_some())
        || b.starts_with(&CUDA_MAGIC)
}

fn cuda(b: &[u8], base: usize, rep: &mut Report) -> Vec<Value> {
    let mut out = Vec::new();
    for p in find_all(b, &CUDA_MAGIC, 512) {
        let mut r = Rd::at(b, p + 4);
        let (Some(ver), Some(hsz), Some(fsz)) = (r.u16le(), r.u16le(), r.u64le()) else {
            continue;
        };
        if ver != 1 || hsz != 16 {
            continue;
        }
        let mut e = p + 16;
        let end = (p + 16 + fsz as usize).min(b.len());
        let mut parts = Vec::new();
        while e + 64 <= end && parts.len() < 4096 {
            let mut h = Rd::at(b, e);
            let (Some(kind), Some(_v), Some(hs), Some(psz)) =
                (h.u16le(), h.u16le(), h.u32le(), h.u64le())
            else {
                break;
            };
            let _ = h.skip(8); // unknown/compressed size
            let (Some(_u), Some(minor), Some(major), Some(arch)) =
                (h.u32le(), h.u16le(), h.u16le(), h.u32le())
            else {
                break;
            };
            let _ = h.skip(8);
            let flags = h.u64le().unwrap_or(0);
            let kind_s = match kind {
                1 => "ptx",
                2 => "cubin",
                4 => "ltoir",
                _ => "?",
            };
            parts.push(json!({ "kind": kind_s, "sm": format!("sm_{arch}"), "version": format!("{major}.{minor}"), "size": psz, "compressed": flags & 0x2000 != 0, "offset": base + e }));
            e += hs as usize + psz as usize;
            if hs == 0 {
                break;
            }
        }
        rep.locations.push(
            Location::at_offset((base + p) as u64)
                .fact(format!("fatbin CUDA ({} entradas)", parts.len())),
        );
        out.push(json!({ "offset": base + p, "size": fsz, "entries": parts }));
    }
    out
}

fn hip(b: &[u8], base: usize, rep: &mut Report) -> Vec<Value> {
    let mut out = Vec::new();
    for p in find_all(b, HIP_MAGIC, 512) {
        let mut r = Rd::at(b, p + HIP_MAGIC.len());
        let Some(n) = r.u64le() else { continue };
        let mut targets = Vec::new();
        for _ in 0..n.min(1024) {
            let (Some(off), Some(size), Some(tl)) = (r.u64le(), r.u64le(), r.u64le()) else {
                break;
            };
            let Some(t) = r.bytes(tl as usize) else { break };
            let triple = String::from_utf8_lossy(t).into_owned();
            let gfx = triple
                .rsplit('-')
                .next()
                .filter(|s| s.starts_with("gfx"))
                .map(str::to_string);
            targets.push(json!({ "target": triple, "gfx": gfx, "offset": base + p + off as usize, "size": size }));
        }
        rep.locations.push(
            Location::at_offset((base + p) as u64)
                .fact(format!("bundle HIP ({} objetivos)", targets.len())),
        );
        out.push(json!({ "offset": base + p, "targets": targets }));
    }
    out
}

pub fn inspect(i: &Input) -> Result<Report, String> {
    let b = &i.bytes;
    let mut rep = Report::new("gpu", "", Value::Null);
    let cuda_b = cuda(b, 0, &mut rep);
    let hip_b = hip(b, 0, &mut rep);
    // Nombres de kernels: símbolos _Z… referenciados en __cudaRegisterFunction / __hipRegisterFunction.
    let kernels: Vec<String> = crate::util::ascii_strings(b, 6, 200_000)
        .into_iter()
        .map(|(_, s)| s)
        .filter(|s| s.starts_with("_Z") && s.len() < 256 && !s.contains(' '))
        .take(2000)
        .collect();
    let runtime: Vec<&str> = [
        ("cudaLaunchKernel", "CUDA runtime"),
        ("__cudaRegisterFatBinary", "CUDA registration"),
        ("hipLaunchKernel", "HIP runtime"),
        ("__hipRegisterFatBinary", "HIP registration"),
        ("cuModuleLoadData", "CUDA driver API"),
    ]
    .iter()
    .filter(|(s, _)| find(b, s.as_bytes()).is_some())
    .map(|(_, d)| *d)
    .collect();
    let ptx_texts: Vec<String> = find_all(b, b".target sm_", 64)
        .iter()
        .filter_map(|&p| crate::util::cstr_at(b, p + 8, 16))
        .map(|s| s.split_whitespace().next().unwrap_or("").to_string())
        .collect();
    if cuda_b.iter().any(|f| {
        f["entries"]
            .as_array()
            .is_some_and(|e| e.iter().any(|x| x["compressed"] == json!(true)))
    }) {
        rep = rep.limit(
            "compressed_entries",
            "algunas entradas del fatbin están comprimidas: no se extraen sus kernels",
        );
    }
    if cuda_b.is_empty() && hip_b.is_empty() {
        rep = rep.limit(
            "no_container",
            "no se encontró contenedor fatbin; solo cadenas",
        );
    }
    let sms: std::collections::BTreeSet<String> = cuda_b
        .iter()
        .flat_map(|f| f["entries"].as_array().cloned().unwrap_or_default())
        .filter_map(|e| e["sm"].as_str().map(str::to_string))
        .collect();
    let gfx: std::collections::BTreeSet<String> = hip_b
        .iter()
        .flat_map(|f| f["targets"].as_array().cloned().unwrap_or_default())
        .filter_map(|e| e["gfx"].as_str().map(str::to_string))
        .collect();
    rep.summary = format!(
        "GPU: {} fatbins CUDA [{}], {} bundles HIP [{}], {} kernels",
        cuda_b.len(),
        sms.iter().cloned().collect::<Vec<_>>().join(" "),
        hip_b.len(),
        gfx.iter().cloned().collect::<Vec<_>>().join(" "),
        kernels.len()
    );
    rep.data = json!({ "cuda_fatbins": cuda_b, "hip_bundles": hip_b, "sm_architectures": sms, "amdgpu_targets": gfx, "ptx_targets": ptx_texts, "kernel_symbols": kernels, "runtime_apis": runtime });
    rep.coverage = Coverage::complete(1);
    Ok(rep)
}
