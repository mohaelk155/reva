//! Firma de código (`LC_CODE_SIGNATURE`): identificador, Team ID y entitlements.

use reva_macho::reader::Bytes;
use reva_macho::MachO;
use serde::Serialize;

const CSMAGIC_EMBEDDED_SIGNATURE: u32 = 0xfade_0cc0;
const CSMAGIC_CODEDIRECTORY: u32 = 0xfade_0c02;
const CSMAGIC_EMBEDDED_ENTITLEMENTS: u32 = 0xfade_7171;
const CSMAGIC_EMBEDDED_DER_ENTITLEMENTS: u32 = 0xfade_7172;
const CSMAGIC_BLOBWRAPPER: u32 = 0xfade_0b01;

#[derive(Debug, Clone, Serialize, Default)]
pub struct CodeSignature {
    pub present: bool,
    pub identifier: Option<String>,
    pub team_id: Option<String>,
    pub cd_version: Option<u32>,
    pub flags: Option<u32>,
    /// `true` si la firma es ad-hoc (sin certificado: flag 0x2).
    pub adhoc: bool,
    pub has_cms: bool,
    pub entitlements_xml: Option<String>,
    pub der_entitlements: bool,
}

/// Interpreta el SuperBlob de la firma. Nunca falla: si algo no cuadra,
/// devuelve lo que haya podido leer.
pub fn parse(img: &MachO) -> CodeSignature {
    let mut cs = CodeSignature::default();
    let Some(ld) = img.linkedit.get("code_signature") else {
        return cs;
    };
    let Ok(blob) = img.data.slice(
        u64::from(ld.dataoff),
        u64::from(ld.datasize),
        "code signature",
    ) else {
        return cs;
    };
    parse_superblob(blob, &mut cs);
    cs
}

pub fn parse_superblob(blob: &[u8], cs: &mut CodeSignature) {
    let b = Bytes::be(blob);
    if b.u32(0, "cs.magic").ok() != Some(CSMAGIC_EMBEDDED_SIGNATURE) {
        return;
    }
    cs.present = true;
    let count = b.u32(8, "cs.count").unwrap_or(0).min(64);
    for i in 0..u64::from(count) {
        let (Ok(_ty), Ok(off)) = (b.u32(12 + i * 8, "cs.type"), b.u32(16 + i * 8, "cs.offset"))
        else {
            break;
        };
        let off = u64::from(off);
        let Ok(magic) = b.u32(off, "blob.magic") else {
            continue;
        };
        let len = u64::from(b.u32(off + 4, "blob.len").unwrap_or(0));
        match magic {
            CSMAGIC_CODEDIRECTORY => {
                let version = b.u32(off + 8, "cd.version").unwrap_or(0);
                let flags = b.u32(off + 12, "cd.flags").unwrap_or(0);
                cs.cd_version = Some(version);
                cs.flags = Some(flags);
                cs.adhoc = flags & 0x2 != 0;
                if let Ok(ident) = b.u32(off + 20, "cd.identOffset") {
                    cs.identifier = b.cstring(off + u64::from(ident), 512);
                }
                if version >= 0x20200 {
                    if let Ok(team) = b.u32(off + 48, "cd.teamOffset") {
                        if team != 0 {
                            cs.team_id = b.cstring(off + u64::from(team), 64);
                        }
                    }
                }
            }
            CSMAGIC_EMBEDDED_ENTITLEMENTS => {
                if let Ok(x) = b.slice(off + 8, len.saturating_sub(8), "entitlements") {
                    cs.entitlements_xml = Some(String::from_utf8_lossy(x).into_owned());
                }
            }
            CSMAGIC_EMBEDDED_DER_ENTITLEMENTS => cs.der_entitlements = true,
            CSMAGIC_BLOBWRAPPER => cs.has_cms = len > 8,
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn be(v: u32) -> [u8; 4] {
        v.to_be_bytes()
    }

    #[test]
    fn synthetic_superblob() {
        // SuperBlob con CodeDirectory (v0x20400, adhoc, id "com.demo", team "TEAM123") + entitlements.
        let ents = b"<plist><dict><key>get-task-allow</key><true/></dict></plist>";
        let mut cd = Vec::new();
        cd.extend(be(CSMAGIC_CODEDIRECTORY));
        cd.extend(be(0)); // len (se ignora)
        cd.extend(be(0x20400));
        cd.extend(be(0x2)); // adhoc
        cd.extend(be(0)); // hashOffset
        cd.extend(be(88)); // identOffset
        cd.extend([0u8; 24]); // nSpecial..spare2 hasta +48
        cd.extend(be(97)); // teamOffset @48
        cd.resize(88, 0);
        cd.extend(b"com.demo\0TEAM123\0");
        let mut ent = Vec::new();
        ent.extend(be(CSMAGIC_EMBEDDED_ENTITLEMENTS));
        ent.extend(be(8 + ents.len() as u32));
        ent.extend(ents);
        let header = 12 + 2 * 8;
        let mut sb = Vec::new();
        sb.extend(be(CSMAGIC_EMBEDDED_SIGNATURE));
        sb.extend(be(0));
        sb.extend(be(2));
        sb.extend(be(0));
        sb.extend(be(header));
        sb.extend(be(5));
        sb.extend(be(header + cd.len() as u32));
        sb.extend(&cd);
        sb.extend(&ent);
        let mut cs = CodeSignature::default();
        parse_superblob(&sb, &mut cs);
        assert!(cs.present && cs.adhoc);
        assert_eq!(cs.identifier.as_deref(), Some("com.demo"));
        assert_eq!(cs.team_id.as_deref(), Some("TEAM123"));
        assert!(cs.entitlements_xml.unwrap().contains("get-task-allow"));
    }

    #[test]
    fn garbage_is_ignored() {
        let mut cs = CodeSignature::default();
        parse_superblob(
            &[
                0xfa, 0xde, 0x0c, 0xc0, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
            ],
            &mut cs,
        );
        assert!(cs.present);
        assert!(cs.identifier.is_none());
    }
}
