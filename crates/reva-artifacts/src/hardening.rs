//! Endurecimiento del binario: PIE/ASLR, NX/DEP, RELRO, CFG, canary, FORTIFY,
//! firma… para ELF, PE y Mach-O.

use crate::{Input, Report};
use goblin::Object;
use reva_core::evidence::Location;
use serde_json::{json, Value};

pub fn sniff(i: &Input) -> bool {
    crate::is_native(&i.bytes)
}

fn flag(name: &str, on: Option<bool>, detail: &str) -> Value {
    json!({ "name": name, "enabled": on, "detail": detail, "status": match on { Some(true) => "enabled", Some(false) => "disabled", None => "unknown" } })
}

pub fn inspect(i: &Input) -> Result<Report, String> {
    let b = &i.bytes;
    let obj = Object::parse(b).map_err(|e| format!("no es ELF/PE/Mach-O válido: {e}"))?;
    let mut flags: Vec<Value> = Vec::new();
    let format;
    let mut r = Report::new("binary_hardening", "", Value::Null);
    match obj {
        Object::Elf(e) => {
            format = "ELF";
            use goblin::elf::dynamic::*;
            use goblin::elf::program_header::*;
            let et = e.header.e_type;
            let has_interp = e.program_headers.iter().any(|p| p.p_type == PT_INTERP);
            let dynv: Vec<(u64, u64)> = e
                .dynamic
                .as_ref()
                .map(|d| d.dyns.iter().map(|x| (x.d_tag, x.d_val)).collect())
                .unwrap_or_default();
            let flags1 = dynv.iter().find(|x| x.0 == DT_FLAGS_1).map_or(0, |x| x.1);
            let dflags = dynv.iter().find(|x| x.0 == DT_FLAGS).map_or(0, |x| x.1);
            let pie = et == goblin::elf::header::ET_DYN && (has_interp || flags1 & DF_1_PIE != 0);
            flags.push(flag(
                "PIE",
                Some(pie),
                if et == goblin::elf::header::ET_DYN && !has_interp && flags1 & DF_1_PIE == 0 {
                    "ET_DYN sin PT_INTERP: librería compartida (siempre reubicable)"
                } else {
                    "ET_DYN + PT_INTERP / DF_1_PIE"
                },
            ));
            let stack = e.program_headers.iter().find(|p| p.p_type == PT_GNU_STACK);
            flags.push(flag(
                "NX",
                Some(stack.is_none_or(|p| p.p_flags & PF_X == 0)),
                "PT_GNU_STACK sin PF_X",
            ));
            let relro = e.program_headers.iter().any(|p| p.p_type == PT_GNU_RELRO);
            let now = dflags & DF_BIND_NOW != 0 || flags1 & DF_1_NOW != 0;
            flags.push(json!({ "name": "RELRO", "enabled": relro, "status": if relro && now { "full" } else if relro { "partial" } else { "disabled" }, "detail": "PT_GNU_RELRO (+ BIND_NOW = full)" }));
            let syms: Vec<String> = e
                .dynsyms
                .iter()
                .filter_map(|s| e.dynstrtab.get_at(s.st_name).map(str::to_string))
                .chain(
                    e.syms
                        .iter()
                        .filter_map(|s| e.strtab.get_at(s.st_name).map(str::to_string)),
                )
                .collect();
            let canary = syms
                .iter()
                .any(|s| s == "__stack_chk_fail" || s == "__stack_chk_guard");
            flags.push(flag(
                "stack_canary",
                Some(canary),
                "__stack_chk_fail / __stack_chk_guard",
            ));
            let fortified: Vec<&String> = syms
                .iter()
                .filter(|s| s.starts_with("__") && s.ends_with("_chk") && *s != "__stack_chk_fail")
                .collect();
            flags.push(json!({ "name": "FORTIFY_SOURCE", "enabled": !fortified.is_empty(), "status": if fortified.is_empty() { "disabled" } else { "enabled" }, "detail": format!("{} funciones *_chk", fortified.len()) }));
            let rpath = dynv.iter().any(|x| x.0 == DT_RPATH || x.0 == DT_RUNPATH);
            flags.push(flag("no_rpath", Some(!rpath), "sin DT_RPATH/DT_RUNPATH"));
            let cet = crate::elfnotes::gnu_properties(b);
            flags.push(flag(
                "IBT",
                cet.map(|c| c & 1 != 0),
                "GNU_PROPERTY_X86_FEATURE_1_IBT",
            ));
            flags.push(flag(
                "SHSTK",
                cet.map(|c| c & 2 != 0),
                "GNU_PROPERTY_X86_FEATURE_1_SHSTK",
            ));
            flags.push(flag("stripped", Some(e.syms.is_empty()), ".symtab ausente"));
            if cet.is_none() {
                r = r.limit("no_gnu_property", "sin nota .note.gnu.property: IBT/SHSTK no declarados (no se puede afirmar que estén desactivados)");
            }
        }
        Object::PE(p) => {
            format = "PE";
            let oh = p.header.optional_header.ok_or("PE sin optional header")?;
            let dc = oh.windows_fields.dll_characteristics;
            flags.push(flag(
                "ASLR (DYNAMIC_BASE)",
                Some(dc & 0x40 != 0),
                "IMAGE_DLLCHARACTERISTICS_DYNAMIC_BASE",
            ));
            flags.push(flag(
                "HIGH_ENTROPY_VA",
                Some(dc & 0x20 != 0),
                "ASLR de 64 bits",
            ));
            flags.push(flag(
                "DEP (NX_COMPAT)",
                Some(dc & 0x100 != 0),
                "IMAGE_DLLCHARACTERISTICS_NX_COMPAT",
            ));
            flags.push(flag(
                "CFG (GUARD_CF)",
                Some(dc & 0x4000 != 0),
                "Control Flow Guard",
            ));
            flags.push(flag(
                "FORCE_INTEGRITY",
                Some(dc & 0x80 != 0),
                "exige firma válida al cargar",
            ));
            flags.push(flag("NO_SEH", Some(dc & 0x400 != 0), "sin manejadores SEH"));
            flags.push(flag(
                "APPCONTAINER",
                Some(dc & 0x1000 != 0),
                "debe ejecutarse en AppContainer",
            ));
            flags.push(flag(
                "relocations",
                Some(p.header.coff_header.characteristics & 1 == 0),
                "sin IMAGE_FILE_RELOCS_STRIPPED",
            ));
            let gs = p.imports.iter().any(|x| {
                x.name.contains("__security_init_cookie")
                    || x.name.contains("__security_check_cookie")
            });
            let lc = oh.data_directories.get_load_config_table().is_some();
            flags.push(json!({ "name": "/GS (security cookie)", "enabled": if gs { Some(true) } else { None }, "status": if gs { "enabled" } else { "unknown" }, "detail": if lc { "Load Config presente" } else { "sin Load Config" } }));
            let signed = oh
                .data_directories
                .get_certificate_table()
                .is_some_and(|d| d.size > 0);
            flags.push(flag(
                "Authenticode",
                Some(signed),
                "tabla de certificados (IMAGE_DIRECTORY_ENTRY_SECURITY)",
            ));
            if !gs {
                r = r.limit("gs_unknown", "/GS se compila en el código: sin import de __security_check_cookie no se puede confirmar ni descartar");
            }
        }
        Object::Mach(mm) => {
            format = "Mach-O";
            let m = match mm {
                goblin::mach::Mach::Binary(m) => m,
                goblin::mach::Mach::Fat(f) => {
                    let mut found = None;
                    for a in f.iter_arches().flatten() {
                        if let Some(sl) = b.get(
                            a.offset as usize..(a.offset as usize).saturating_add(a.size as usize),
                        ) {
                            if let Ok(m) = goblin::mach::MachO::parse(sl, 0) {
                                found = Some(m);
                                break;
                            }
                        }
                    }
                    found.ok_or("fat sin slices válidos")?
                }
            };
            let fl = m.header.flags;
            flags.push(flag("PIE", Some(fl & 0x200000 != 0), "MH_PIE"));
            flags.push(flag(
                "NX heap",
                Some(fl & 0x1000000 != 0),
                "MH_NO_HEAP_EXECUTION",
            ));
            flags.push(flag(
                "NX stack",
                Some(fl & 0x20000 == 0),
                "sin MH_ALLOW_STACK_EXECUTION",
            ));
            let imports: Vec<String> = m
                .imports()
                .map(|v| v.into_iter().map(|x| x.name.to_string()).collect())
                .unwrap_or_default();
            flags.push(flag(
                "stack_canary",
                Some(imports.iter().any(|s| s.contains("stack_chk"))),
                "___stack_chk_guard / ___stack_chk_fail",
            ));
            flags.push(flag(
                "ARC",
                Some(imports.iter().any(|s| s.contains("objc_release"))),
                "objc_release (Objective-C ARC)",
            ));
            let codesig = m.load_commands.iter().any(|lc| {
                matches!(
                    lc.command,
                    goblin::mach::load_command::CommandVariant::CodeSignature(_)
                )
            });
            flags.push(flag("code_signature", Some(codesig), "LC_CODE_SIGNATURE"));
            let encrypted = m.load_commands.iter().any(|lc| match lc.command {
                goblin::mach::load_command::CommandVariant::EncryptionInfo32(e) => e.cryptid != 0,
                goblin::mach::load_command::CommandVariant::EncryptionInfo64(e) => e.cryptid != 0,
                _ => false,
            });
            flags.push(flag(
                "encrypted (FairPlay)",
                Some(encrypted),
                "LC_ENCRYPTION_INFO cryptid≠0",
            ));
            let restrict = m
                .segments
                .iter()
                .any(|s| s.name().is_ok_and(|n| n == "__RESTRICT"));
            flags.push(flag(
                "__RESTRICT",
                Some(restrict),
                "segmento __RESTRICT (bloquea DYLD_INSERT_LIBRARIES)",
            ));
            let pac = m.header.cputype == 0x0100000c && (m.header.cpusubtype & 0xff) == 2;
            flags.push(flag("PAC (arm64e)", Some(pac), "CPU_SUBTYPE_ARM64E"));
        }
        _ => return Err("formato no soportado para hardening (ELF, PE o Mach-O)".into()),
    }
    let enabled = flags.iter().filter(|f| f["enabled"] == json!(true)).count();
    r.kind = "binary_hardening".into();
    r.summary = format!("{format}: {enabled}/{} protecciones activas", flags.len());
    r.data = json!({ "format": format, "protections": flags });
    Ok(r.loc(Location::file(i.name.clone()).fact(format!("{format} header"))))
}
