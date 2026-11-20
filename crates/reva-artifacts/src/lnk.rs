//! Accesos directos de Windows (.lnk, MS-SHLLINK): destino, argumentos,
//! directorio de trabajo, icono, LinkInfo, ExtraData y TrackerDataBlock.

use crate::util::{hex, Rd};
use crate::{Input, Report};
use reva_core::evidence::Location;
use serde_json::{json, Value};

const CLSID: [u8; 16] = [
    0x01, 0x14, 0x02, 0x00, 0, 0, 0, 0, 0xc0, 0, 0, 0, 0, 0, 0, 0x46,
];

pub fn sniff(i: &Input) -> bool {
    i.bytes.len() > 0x4c
        && i.bytes.get(..4) == Some(&[0x4c, 0, 0, 0])
        && i.bytes.get(4..20) == Some(&CLSID)
}

fn filetime(v: u64) -> Option<String> {
    if v == 0 {
        return None;
    }
    // 100 ns desde 1601-01-01 → segundos UNIX
    let secs = (v / 10_000_000) as i64 - 11_644_473_600;
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    // Algoritmo civil-from-days (Howard Hinnant).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    Some(format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    ))
}

fn guid(b: &[u8]) -> String {
    if b.len() < 16 {
        return String::new();
    }
    format!(
        "{:08x}-{:04x}-{:04x}-{}-{}",
        u32::from_le_bytes([b[0], b[1], b[2], b[3]]),
        u16::from_le_bytes([b[4], b[5]]),
        u16::from_le_bytes([b[6], b[7]]),
        hex(&b[8..10]),
        hex(&b[10..16])
    )
}

fn utf16z(b: &[u8]) -> String {
    let u: Vec<u16> = b
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .take_while(|&c| c != 0)
        .collect();
    String::from_utf16_lossy(&u)
}

pub fn inspect(i: &Input) -> Result<Report, String> {
    let b = &i.bytes;
    if !sniff(i) {
        return Err("no es un Shell Link (.lnk)".into());
    }
    let mut r = Rd::new(b);
    r.skip(20).ok_or("cabecera corta")?;
    let flags = r.u32le().ok_or("cabecera corta")?;
    let attrs = r.u32le().ok_or("cabecera corta")?;
    let (ct, at, wt) = (
        r.u64le().unwrap_or(0),
        r.u64le().unwrap_or(0),
        r.u64le().unwrap_or(0),
    );
    let file_size = r.u32le().unwrap_or(0);
    let icon_index = r.i32le().unwrap_or(0);
    let show = r.u32le().unwrap_or(0);
    let hotkey = r.u16le().unwrap_or(0);
    r.pos = 0x4c;
    let unicode = flags & 0x80 != 0;
    let mut out = json!({
        "flags": format!("{flags:#x}"),
        "file_attributes": format!("{attrs:#x}"),
        "created": filetime(ct), "accessed": filetime(at), "modified": filetime(wt),
        "target_size": file_size, "icon_index": icon_index,
        "show_command": match show { 1 => "normal", 3 => "maximized", 7 => "minimized", _ => "?" },
        "hotkey": format!("{hotkey:#x}"),
    });
    let mut rep = Report::new("lnk", "", Value::Null);
    if flags & 0x1 != 0 {
        // LinkTargetIDList
        let n = r.u16le().ok_or("IDList truncada")?;
        r.skip(usize::from(n)).ok_or("IDList truncada")?;
        out["has_target_idlist"] = json!(true);
    }
    if flags & 0x2 != 0 {
        let start = r.pos;
        let size = r.u32le().ok_or("LinkInfo truncado")? as usize;
        let li = b
            .get(start..start + size)
            .ok_or("LinkInfo fuera de rango")?;
        let mut l = Rd::new(li);
        l.skip(4);
        let hdr = l.u32le().unwrap_or(0);
        let li_flags = l.u32le().unwrap_or(0);
        let vol_off = l.u32le().unwrap_or(0) as usize;
        let base_off = l.u32le().unwrap_or(0) as usize;
        let _net_off = l.u32le().unwrap_or(0);
        let suffix_off = l.u32le().unwrap_or(0) as usize;
        let mut info = json!({ "flags": format!("{li_flags:#x}") });
        if li_flags & 1 != 0 && vol_off > 0 {
            let mut v = Rd::at(li, vol_off);
            let _vs = v.u32le();
            let dtype = v.u32le().unwrap_or(0);
            let serial = v.u32le().unwrap_or(0);
            let lab_off = v.u32le().unwrap_or(0) as usize;
            info["volume"] = json!({
                "drive_type": match dtype { 2 => "removable", 3 => "fixed", 4 => "remote", 5 => "cdrom", 6 => "ramdisk", _ => "unknown" },
                "serial": format!("{serial:08X}"),
                "label": crate::util::cstr_at(li, vol_off + lab_off, 260),
            });
            info["local_base_path"] = json!(crate::util::cstr_at(li, base_off, 1024));
        }
        if hdr >= 0x24 {
            let mut x = Rd::at(li, 0x1c);
            if let Some(o) = x.u32le() {
                info["local_base_path_unicode"] =
                    json!(utf16z(li.get(o as usize..).unwrap_or(&[])));
            }
        }
        info["common_path_suffix"] = json!(crate::util::cstr_at(li, suffix_off, 1024));
        out["link_info"] = info;
        r.pos = start + size;
    }
    let names = [
        (0x4, "name"),
        (0x8, "relative_path"),
        (0x10, "working_dir"),
        (0x20, "arguments"),
        (0x40, "icon_location"),
    ];
    for (bit, key) in names {
        if flags & bit != 0 {
            let n = usize::from(r.u16le().ok_or("StringData truncada")?);
            let s = if unicode {
                let raw = r.bytes(n * 2).ok_or("StringData truncada")?;
                let u: Vec<u16> = raw
                    .chunks_exact(2)
                    .map(|c| u16::from_le_bytes([c[0], c[1]]))
                    .collect();
                String::from_utf16_lossy(&u)
            } else {
                String::from_utf8_lossy(r.bytes(n).ok_or("StringData truncada")?).into_owned()
            };
            rep = rep.loc(Location::at_offset(r.pos as u64).fact(format!("{key}: {s}")));
            out[key] = json!(s);
        }
    }
    // ExtraData
    let mut extra = Vec::new();
    while r.left() >= 4 {
        let start = r.pos;
        let size = r.u32le().unwrap_or(0) as usize;
        if size < 8 {
            break;
        }
        let sig = r.u32le().unwrap_or(0);
        let body = b.get(start + 8..start + size).unwrap_or(&[]);
        let v = match sig {
            0xa000_0003 => {
                // TrackerDataBlock
                let machine = crate::util::cstr_at(body, 8, 16);
                let droid_vol = guid(body.get(24..40).unwrap_or(&[]));
                let droid_file = guid(body.get(40..56).unwrap_or(&[]));
                // El GUID de fichero es v1: los 6 últimos bytes son la MAC.
                let mac = body.get(50..56).map(|m| {
                    m.iter()
                        .map(|x| format!("{x:02x}"))
                        .collect::<Vec<_>>()
                        .join(":")
                });
                json!({ "block": "TrackerDataBlock", "machine_id": machine, "droid_volume": droid_vol, "droid_file": droid_file, "mac_address": mac })
            }
            0xa000_0001 => {
                json!({ "block": "EnvironmentVariableDataBlock", "target": crate::util::cstr_at(body, 0, 260), "target_unicode": utf16z(body.get(260..).unwrap_or(&[])) })
            }
            0xa000_000b => {
                json!({ "block": "KnownFolderDataBlock", "folder": guid(body.get(..16).unwrap_or(&[])) })
            }
            0xa000_0005 => json!({ "block": "SpecialFolderDataBlock" }),
            0xa000_0009 => json!({ "block": "PropertyStoreDataBlock", "bytes": body.len() }),
            0xa000_0002 => json!({ "block": "ConsoleDataBlock" }),
            0xa000_0006 => {
                json!({ "block": "DarwinDataBlock", "app": crate::util::cstr_at(body, 0, 260) })
            }
            0xa000_0007 => {
                json!({ "block": "IconEnvironmentDataBlock", "icon": crate::util::cstr_at(body, 0, 260) })
            }
            0xa000_0008 => json!({ "block": "ShimDataBlock", "layer": utf16z(body) }),
            0xa000_000c => json!({ "block": "VistaAndAboveIDListDataBlock" }),
            _ => json!({ "block": format!("{sig:#x}"), "bytes": body.len() }),
        };
        extra.push(v);
        r.pos = start + size;
        if extra.len() > 64 {
            break;
        }
    }
    out["extra_data"] = json!(extra);
    let target = out["link_info"]["local_base_path"]
        .as_str()
        .map(str::to_string)
        .or_else(|| out["relative_path"].as_str().map(str::to_string))
        .unwrap_or_else(|| "?".into());
    rep.summary = format!(
        "acceso directo → {target}{}",
        out["arguments"]
            .as_str()
            .map(|a| format!(" {a}"))
            .unwrap_or_default()
    );
    rep.data = out;
    Ok(rep)
}
