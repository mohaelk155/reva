//! Consola Python y API RPC sobre los fixtures.
#![allow(
    clippy::unwrap_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::expect_used
)]

use reva_engine::rpc;
use reva_engine::script::{Job, PyHost};
use reva_engine::Session;
use serde_json::{json, Value};
use std::path::PathBuf;

fn fixture(n: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures")
        .join(n)
}

/// Ejecuta código en la consola y devuelve (salida, error).
fn py(host: &mut PyHost, s: &mut Session, code: &str) -> (String, Option<String>) {
    let mut out = String::new();
    let r = host
        .exec(
            Job::Repl { code },
            &mut |m, p| match m {
                "jump" => Ok(Value::Null),
                "here" => Ok(json!(0x1000_0460c_u64)),
                _ => rpc::call_mut(s, m, p),
            },
            &mut |t, _| out.push_str(t),
        )
        .unwrap();
    (out, r.error)
}

fn host() -> Option<PyHost> {
    match PyHost::start() {
        Ok(h) => Some(h),
        Err(e) => {
            eprintln!("Python no disponible, se omite: {e}");
            None
        }
    }
}

#[test]
fn rpc_answers_without_python() {
    let s = Session::open(&fixture("Audit_arm64"), None).unwrap();
    let main = rpc::call(&s, "resolve", &json!({"name": "_main"})).unwrap();
    assert_eq!(main, json!(0x1_0000_460c_u64));
    let f = rpc::call(&s, "func", &json!({"ea": "0x100004650"})).unwrap();
    assert_eq!(f["name"], "_main");
    let i = rpc::call(&s, "insn", &json!({"ea": 0x1_0000_4754_u64})).unwrap();
    assert_eq!(i["mnem"], "svc");
    assert_eq!(
        rpc::call(&s, "insn", &json!({"ea": 0x1_0000_48fc_u64})).unwrap(),
        Value::Null,
        "datos no son instrucciones"
    );
    assert!(
        rpc::call(&s, "set_name", &json!({"ea": 1, "name": "x"})).is_err(),
        "escritura sin &mut"
    );
    assert!(rpc::call(&s, "no_existe", &json!({})).is_err());
    let hits = rpc::call(&s, "find_bytes", &json!({"pattern": "01 10 00 d4"})).unwrap();
    assert_eq!(hits, json!([0x1_0000_4754_u64]));
}

#[test]
fn idapython_api_works_end_to_end() {
    let Some(mut h) = host() else { return };
    let mut s = Session::open(&fixture("Audit_arm64"), None).unwrap();
    let (out, err) = py(
        &mut h,
        &mut s,
        r#"
import idc, idautils, idaapi, ida_funcs, ida_bytes, ida_segment, ida_name
ea = idc.get_name_ea_simple("_main")
print(hex(ea), idc.get_func_name(ea + 8), hex(idc.get_func_attr(ea, idc.FUNCATTR_END)))
print(len(list(idautils.Functions())), ida_funcs.get_func_qty())
print(sorted(idc.get_func_name(x) for x in idautils.CodeRefsTo(idc.get_name_ea_simple("_xor_decrypt"), 0)))
print(idc.print_insn_mnem(0x100004754), idc.get_operand_value(0x100004648, 1))
print(ida_bytes.get_bytes(0x100004754, 4).hex(), hex(idc.get_wide_dword(0x100004754)))
print(ida_segment.get_segm_name(ida_segment.getseg(ea)), idc.get_segm_name(0x1000048fc))
print([str(s) for s in idautils.Strings() if "audit-demo.com/v2" in str(s)])
print(idc.find_binary(0, idc.SEARCH_DOWN, "01 10 00 D4") == 0x100004754)
print(idc.get_name_ea_simple("no_existe") == idc.BADADDR)
print(reva.emulate("_flattened", 42)["x0_dec"], [s for _, s in reva.emulate_call(0x10000464c)["strings"]])
"#,
    );
    assert!(err.is_none(), "{err:?}\n{out}");
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines[0], "0x10000460c _main 0x100004740");
    assert_eq!(lines[1], "22 22");
    assert_eq!(lines[2], "['_main']");
    assert_eq!(lines[3], "svc 90");
    assert_eq!(lines[4], "011000d4 0xd4001001");
    assert_eq!(lines[5], "__text __const");
    assert_eq!(lines[6], "['https://api.audit-demo.com/v2/auth/login']");
    assert_eq!(lines[7], "True");
    assert_eq!(lines[8], "True");
    assert_eq!(lines[9], "4293 ['https://secret.example.com']");
}

#[test]
fn console_keeps_state_renames_and_reports_errors() {
    let Some(mut h) = host() else { return };
    let mut s = Session::open(&fixture("Audit_arm64"), None).unwrap();
    assert!(py(&mut h, &mut s, "x = 21").1.is_none());
    assert_eq!(py(&mut h, &mut s, "x * 2").0.trim(), "42");
    // Renombrar desde Python se refleja en la sesión (y en la búsqueda).
    let (_, err) = py(
        &mut h,
        &mut s,
        "reva.set_name('_opaque', 'mi_opaco'); idc.set_cmt(0x100004124, 'hola', 0)",
    );
    assert!(err.is_none());
    assert_eq!(s.p().an.function(0x1_0000_4124).unwrap().name, "mi_opaco");
    assert_eq!(
        s.comments.get(&0x1_0000_4124).map(String::as_str),
        Some("hola")
    );
    assert!(s.search.iter().any(|e| e.label == "mi_opaco"));
    // Errores con traceback, y la consola sigue viva después.
    let (_, err) = py(&mut h, &mut s, "def f():\n    return 1/0\nf()");
    let e = err.unwrap();
    assert!(
        e.contains("ZeroDivisionError") && e.contains("line 2"),
        "{e}"
    );
    assert!(!e.contains("reva_boot"), "{e}");
    let (_, err) = py(&mut h, &mut s, "reva.function('no_existe')");
    assert!(err.unwrap().contains("RevaError"));
    let (_, err) = py(&mut h, &mut s, "input()");
    assert!(err.unwrap().contains("input()"));
    assert_eq!(py(&mut h, &mut s, "x").0.trim(), "21");
}

#[test]
fn script_files_get_argv_and_fresh_namespace() {
    let Some(mut h) = host() else { return };
    let mut s = Session::open(&fixture("App_arm64"), None).unwrap();
    let dir = std::env::temp_dir().join(format!("reva-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("helper.py"), "VALUE = 7\n").unwrap();
    let path = dir.join("s.py");
    std::fs::write(&path, "import sys, helper\nprint(sys.argv[1:], helper.VALUE, 'x' in globals(), __file__.endswith('s.py'))\n").unwrap();
    let mut out = String::new();
    let args = vec!["--modo".to_string(), "rápido".to_string()];
    let r = h
        .exec(
            Job::File {
                path: &path,
                args: &args,
            },
            &mut |m, p| rpc::call_mut(&mut s, m, p),
            &mut |t, _| out.push_str(t),
        )
        .unwrap();
    assert!(r.ok, "{:?}", r.error);
    assert_eq!(out.trim(), "['--modo', 'rápido'] 7 False True");
}

#[test]
fn killing_the_process_stops_a_runaway_script() {
    let Some(mut h) = host() else { return };
    let mut s = Session::open(&fixture("App_arm64"), None).unwrap();
    let k = h.killer();
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(300));
        let _ = k.lock().unwrap().kill();
    });
    let r = h.exec(
        Job::Repl {
            code: "while True: pass",
        },
        &mut |m, p| rpc::call_mut(&mut s, m, p),
        &mut |_, _| {},
    );
    assert!(r.is_err());
    assert!(!h.is_alive());
}

#[test]
fn swift_elf_pe_through_rpc_and_python() {
    let s = Session::open(&fixture("SwiftDemo_arm64"), None).unwrap();
    let sw = rpc::call(&s, "swift", &json!({})).unwrap();
    assert_eq!(sw["types"][0]["full_name"], "Demo.Vault");
    assert_eq!(sw["types"][1]["fields"][3]["type"], "String?");
    let d = rpc::call(&s, "demangle", &json!({"name": "_$s4Demo5VaultC5resetyyF"})).unwrap();
    assert_eq!(d, json!("Demo.Vault.reset() -> ()"));
    // x86-64 (ELF): instrucciones de longitud variable por RPC.
    let x = Session::open(&fixture("Native_x86_64.so"), None).unwrap();
    let f = rpc::call(&x, "resolve", &json!({"name": "check_license"})).unwrap();
    let i = rpc::call(&x, "insn", &json!({"ea": f})).unwrap();
    assert_eq!(i["mnem"], "push");
    assert_eq!(i["size"], 2);
    let Some(mut h) = host() else { return };
    let mut s = s;
    let (out, err) = py(
        &mut h,
        &mut s,
        "import idc, reva, ida_hexrays\ncf = ida_hexrays.decompile(reva.resolve('_main'))\nprint(str(cf).splitlines()[1])\nprint(idc.demangle_name('_$s4Demo5VaultC6unlockySbSSF', 0))\nprint([t['kind'] for t in reva.swift()['types']])",
    );
    assert!(err.is_none(), "{err:?}");
    assert!(
        out.contains("Demo.Vault.unlock(Swift.String) -> Swift.Bool"),
        "{out}"
    );
    assert!(out.contains("['class', 'struct', 'enum']"), "{out}");
    assert!(out.contains("__fastcall main("), "{out}");
}
