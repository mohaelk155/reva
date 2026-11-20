//! Bundles single-file de .NET (apphost + manifiesto + ficheros embebidos).

use reva_artifacts::util::{find, Rd};
use reva_artifacts::{Input, Report};
use reva_core::evidence::{Coverage, Location};
use serde_json::{json, Value};

pub const SIGNATURE: [u8; 32] = [
    0x8b, 0x12, 0x02, 0xb9, 0x6a, 0x61, 0x20, 0x38, 0x72, 0x7b, 0x93, 0x02, 0x14, 0xd7, 0xa0, 0x32,
    0x13, 0xf5, 0xb9, 0xe6, 0xef, 0xae, 0x33, 0x18, 0xee, 0x3b, 0x2d, 0xce, 0x24, 0xb3, 0x6a, 0xae,
];

fn header_offset(b: &[u8]) -> Option<usize> {
    let p = find(b, &SIGNATURE)?;
    let off = u64::from_le_bytes(b.get(p.checked_sub(8)?..p)?.try_into().ok()?) as usize;
    (off != 0 && off < b.len()).then_some(off)
}

pub fn sniff(i: &Input) -> bool {
    reva_artifacts::is_native(&i.bytes) && header_offset(&i.bytes).is_some()
}

fn str7(r: &mut Rd<'_>) -> Option<String> {
    let mut n = 0usize;
    let mut shift = 0;
    loop {
        let b = r.u8()?;
        n |= usize::from(b & 0x7f) << shift;
        if b & 0x80 == 0 {
            break;
        }
        shift += 7;
        if shift > 28 {
            return None;
        }
    }
    Some(String::from_utf8_lossy(r.bytes(n)?).into_owned())
}

pub fn inspect(i: &Input) -> Result<Report, String> {
    let b = &i.bytes;
    let off = header_offset(b)
        .ok_or("no es un bundle single-file de .NET (o es un apphost sin bundle)")?;
    let mut r = Rd::at(b, off);
    let major = r.u32le().ok_or("manifiesto truncado")?;
    let minor = r.u32le().ok_or("manifiesto truncado")?;
    let n = r.i32le().ok_or("manifiesto truncado")?;
    let id = str7(&mut r).ok_or("manifiesto truncado")?;
    let mut rep = Report::new("dotnet_bundle", "", Value::Null);
    let mut extra = Value::Null;
    if major >= 2 {
        let v: Vec<i64> = (0..4).filter_map(|_| r.u64le().map(|x| x as i64)).collect();
        let flags = r.u64le().unwrap_or(0);
        extra = json!({ "deps_json": { "offset": v.first(), "size": v.get(1) }, "runtimeconfig_json": { "offset": v.get(2), "size": v.get(3) }, "netcoreapp3_compat": flags & 1 != 0 });
    }
    let mut files = Vec::new();
    let mut main_dll = None;
    for _ in 0..n.clamp(0, 100_000) {
        let (Some(fo), Some(fs)) = (r.u64le(), r.u64le()) else {
            break;
        };
        let cs = if major >= 6 {
            r.u64le().unwrap_or(0)
        } else {
            0
        };
        let Some(ty) = r.u8() else { break };
        let Some(path) = str7(&mut r) else { break };
        let kind = match ty {
            1 => "assembly",
            2 => "native",
            3 => "deps_json",
            4 => "runtimeconfig_json",
            5 => "symbols",
            _ => "other",
        };
        if ty == 1
            && main_dll.is_none()
            && !path.starts_with("System.")
            && !path.starts_with("Microsoft.")
        {
            main_dll = Some(path.clone());
        }
        files.push(
            json!({ "path": path, "type": kind, "offset": fo, "size": fs, "compressed_size": cs }),
        );
    }
    if (files.len() as i64) < i64::from(n) {
        rep = rep.limit(
            "truncated",
            "el manifiesto declara más ficheros de los que se pudieron leer",
        );
    }
    let rc = extra["runtimeconfig_json"]["offset"]
        .as_i64()
        .zip(extra["runtimeconfig_json"]["size"].as_i64())
        .and_then(|(o, s)| b.get(o as usize..(o + s) as usize))
        .and_then(|x| serde_json::from_slice::<Value>(x).ok());
    let tfm = rc
        .as_ref()
        .and_then(|v| v["runtimeOptions"]["tfm"].as_str().map(str::to_string));
    rep = rep.loc(Location::at_offset(off as u64).fact("manifiesto del bundle"));
    rep.summary = format!(
        "bundle .NET single-file v{major}.{minor}: {} ficheros{}",
        files.len(),
        tfm.as_ref().map(|t| format!(", {t}")).unwrap_or_default()
    );
    rep.data = json!({ "manifest_offset": off, "version": format!("{major}.{minor}"), "bundle_id": id, "files": files, "main_assembly_guess": main_dll, "runtimeconfig": rc, "target_framework": tfm, "extra": extra });
    rep.coverage = Coverage::complete(rep.data["files"].as_array().map_or(0, Vec::len) as u64);
    Ok(rep)
}
