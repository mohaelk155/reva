//! Bytecode EVM: selectores del dispatcher, offsets de entrada, argumentos
//! (heurística por CALLDATALOAD), mutabilidad (CALLVALUE / SSTORE) y metadatos CBOR.

use crate::util::hex;
use crate::{Input, Report};
use reva_core::evidence::{Coverage, Location};
use serde_json::{json, Value};

pub fn sniff(i: &Input) -> bool {
    let t = std::str::from_utf8(i.bytes.get(..i.bytes.len().min(4096)).unwrap_or(&[]))
        .unwrap_or("")
        .trim();
    let t = t.strip_prefix("0x").unwrap_or(t);
    let looks_hex = t.len() > 20
        && t.bytes()
            .all(|c| c.is_ascii_hexdigit() || c.is_ascii_whitespace());
    (looks_hex && (t.starts_with("6080") || t.starts_with("6060")))
        || i.ext() == "evm"
        || (i.bytes.starts_with(&[0x60, 0x80, 0x60, 0x40]))
}

fn decode_input(b: &[u8]) -> Vec<u8> {
    let t = std::str::from_utf8(b).unwrap_or("");
    let t: String = t
        .trim()
        .trim_start_matches("0x")
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    if t.len() > 2 && t.bytes().all(|c| c.is_ascii_hexdigit()) {
        (0..t.len() / 2)
            .filter_map(|k| u8::from_str_radix(t.get(2 * k..2 * k + 2)?, 16).ok())
            .collect()
    } else {
        b.to_vec()
    }
}

fn opname(op: u8) -> String {
    let n = match op {
        0x00 => "STOP",
        0x01 => "ADD",
        0x02 => "MUL",
        0x03 => "SUB",
        0x04 => "DIV",
        0x05 => "SDIV",
        0x06 => "MOD",
        0x07 => "SMOD",
        0x08 => "ADDMOD",
        0x09 => "MULMOD",
        0x0a => "EXP",
        0x0b => "SIGNEXTEND",
        0x10 => "LT",
        0x11 => "GT",
        0x12 => "SLT",
        0x13 => "SGT",
        0x14 => "EQ",
        0x15 => "ISZERO",
        0x16 => "AND",
        0x17 => "OR",
        0x18 => "XOR",
        0x19 => "NOT",
        0x1a => "BYTE",
        0x1b => "SHL",
        0x1c => "SHR",
        0x1d => "SAR",
        0x20 => "KECCAK256",
        0x30 => "ADDRESS",
        0x31 => "BALANCE",
        0x32 => "ORIGIN",
        0x33 => "CALLER",
        0x34 => "CALLVALUE",
        0x35 => "CALLDATALOAD",
        0x36 => "CALLDATASIZE",
        0x37 => "CALLDATACOPY",
        0x38 => "CODESIZE",
        0x39 => "CODECOPY",
        0x3a => "GASPRICE",
        0x3b => "EXTCODESIZE",
        0x3c => "EXTCODECOPY",
        0x3d => "RETURNDATASIZE",
        0x3e => "RETURNDATACOPY",
        0x3f => "EXTCODEHASH",
        0x40 => "BLOCKHASH",
        0x41 => "COINBASE",
        0x42 => "TIMESTAMP",
        0x43 => "NUMBER",
        0x44 => "PREVRANDAO",
        0x45 => "GASLIMIT",
        0x46 => "CHAINID",
        0x47 => "SELFBALANCE",
        0x48 => "BASEFEE",
        0x49 => "BLOBHASH",
        0x4a => "BLOBBASEFEE",
        0x50 => "POP",
        0x51 => "MLOAD",
        0x52 => "MSTORE",
        0x53 => "MSTORE8",
        0x54 => "SLOAD",
        0x55 => "SSTORE",
        0x56 => "JUMP",
        0x57 => "JUMPI",
        0x58 => "PC",
        0x59 => "MSIZE",
        0x5a => "GAS",
        0x5b => "JUMPDEST",
        0x5c => "TLOAD",
        0x5d => "TSTORE",
        0x5e => "MCOPY",
        0x5f => "PUSH0",
        0xf0 => "CREATE",
        0xf1 => "CALL",
        0xf2 => "CALLCODE",
        0xf3 => "RETURN",
        0xf4 => "DELEGATECALL",
        0xf5 => "CREATE2",
        0xfa => "STATICCALL",
        0xfd => "REVERT",
        0xfe => "INVALID",
        0xff => "SELFDESTRUCT",
        0x60..=0x7f => return format!("PUSH{}", op - 0x5f),
        0x80..=0x8f => return format!("DUP{}", op - 0x7f),
        0x90..=0x9f => return format!("SWAP{}", op - 0x8f),
        0xa0..=0xa4 => return format!("LOG{}", op - 0xa0),
        _ => return format!("0x{op:02x}"),
    };
    n.into()
}

struct Ins {
    pc: usize,
    op: u8,
    imm: Vec<u8>,
}

fn disasm(code: &[u8]) -> Vec<Ins> {
    let mut v = Vec::new();
    let mut pc = 0;
    while pc < code.len() {
        let op = code[pc];
        let n = if (0x60..=0x7f).contains(&op) {
            usize::from(op - 0x5f)
        } else {
            0
        };
        let imm = code
            .get(pc + 1..(pc + 1 + n).min(code.len()))
            .unwrap_or(&[])
            .to_vec();
        v.push(Ins { pc, op, imm });
        pc += 1 + n;
    }
    v
}

fn imm_u(i: &Ins) -> u128 {
    i.imm
        .iter()
        .rev()
        .take(16)
        .rev()
        .fold(0u128, |a, b| (a << 8) | u128::from(*b))
}

/// Selectores conocidos (subconjunto de 4byte.directory: ERC-20/721/Ownable).
fn known(sel: u32) -> Option<&'static str> {
    Some(match sel {
        0x06108de3 => "name()",
        0x95d89b41 => "symbol()",
        0x313ce567 => "decimals()",
        0x18160ddd => "totalSupply()",
        0x70a08231 => "balanceOf(address)",
        0xa9059cbb => "transfer(address,uint256)",
        0x23b872dd => "transferFrom(address,address,uint256)",
        0x095ea7b3 => "approve(address,uint256)",
        0xdd62ed3e => "allowance(address,address)",
        0x8da5cb5b => "owner()",
        0xf2fde38b => "transferOwnership(address)",
        0x715018a6 => "renounceOwnership()",
        0x6352211e => "ownerOf(uint256)",
        0x42842e0e => "safeTransferFrom(address,address,uint256)",
        0xb88d4fde => "safeTransferFrom(address,address,uint256,bytes)",
        0xa22cb465 => "setApprovalForAll(address,bool)",
        0xe985e9c5 => "isApprovedForAll(address,address)",
        0x081812fc => "getApproved(uint256)",
        0xc87b56dd => "tokenURI(uint256)",
        0x01ffc9a7 => "supportsInterface(bytes4)",
        0x40c10f19 => "mint(address,uint256)",
        0x42966c68 => "burn(uint256)",
        0x3ccfd60b => "withdraw()",
        0xd0e30db0 => "deposit()",
        0x2e1a7d4d => "withdraw(uint256)",
        0x8456cb59 => "pause()",
        0x3f4ba83a => "unpause()",
        0x5c975abb => "paused()",
        _ => return None,
    })
}

pub fn inspect(i: &Input) -> Result<Report, String> {
    let all = decode_input(&i.bytes);
    if all.is_empty() {
        return Err("bytecode vacío".into());
    }
    let mut rep = Report::new("evm", "", Value::Null);
    // Metadatos CBOR de solc: los 2 últimos bytes = longitud.
    let mut code: &[u8] = &all;
    let mut metadata = Value::Null;
    if all.len() > 2 {
        let l = usize::from(u16::from_be_bytes([all[all.len() - 2], all[all.len() - 1]]));
        if l > 0 && l + 2 < all.len() {
            let m = &all[all.len() - 2 - l..all.len() - 2];
            if m.first().is_some_and(|b| (0xa0..=0xbf).contains(b)) {
                let has = |k: &[u8]| crate::util::find(m, k).is_some();
                let solc = crate::util::find(m, b"dsolc")
                    .and_then(|p| m.get(p + 6..p + 9))
                    .map(|v| format!("{}.{}.{}", v[0], v[1], v[2]));
                metadata = json!({ "length": l, "ipfs": has(b"dipfs"), "bzzr0": has(b"ebzzr0"), "bzzr1": has(b"ebzzr1"), "solc_version": solc, "experimental": has(b"lexperimental") });
                code = &all[..all.len() - 2 - l];
            }
        }
    }
    let ins = disasm(code);
    // ¿Es initcode? CODECOPY + RETURN al principio con otro 6080 dentro.
    let is_init = ins.iter().take(40).any(|x| x.op == 0x39)
        && crate::util::find(&code[2.min(code.len())..], &[0x60, 0x80, 0x60, 0x40]).is_some();
    if is_init {
        rep = rep.limit("creation_code", "parece bytecode de creación (constructor + runtime); los selectores se buscan en todo el código");
    }
    let jumpdests: std::collections::HashSet<usize> =
        ins.iter().filter(|x| x.op == 0x5b).map(|x| x.pc).collect();
    // Dispatcher: PUSH4 sel; (DUP?) EQ; PUSH2 dest; JUMPI   o   PUSH4 sel; GT…
    let mut fns: Vec<Value> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for w in 0..ins.len() {
        let a = &ins[w];
        if a.op != 0x63 {
            continue;
        }
        let sel = imm_u(a) as u32;
        let tail: Vec<&Ins> = ins.iter().skip(w + 1).take(4).collect();
        let eq = tail.iter().position(|x| x.op == 0x14);
        let Some(e) = eq else { continue };
        let Some(push) = tail.get(e + 1).filter(|x| (0x60..=0x7f).contains(&x.op)) else {
            continue;
        };
        if tail.get(e + 2).map(|x| x.op) != Some(0x57) {
            continue;
        }
        let dest = imm_u(push) as usize;
        if !seen.insert(sel) {
            continue;
        }
        // Análisis del bloque destino hasta el primer JUMP/STOP/RETURN/REVERT.
        let start = ins.iter().position(|x| x.pc == dest);
        let mut payable = true;
        let mut writes = false;
        let mut reads = false;
        let mut calls = false;
        let mut args = std::collections::BTreeSet::new();
        if let Some(s) = start {
            let mut seen_pc = std::collections::HashSet::new();
            let mut queue = vec![s];
            let mut steps = 0;
            while let Some(mut k) = queue.pop() {
                while k < ins.len() && steps < 4000 {
                    steps += 1;
                    if !seen_pc.insert(k) {
                        break;
                    }
                    let x = &ins[k];
                    match x.op {
                        0x34 if k < s + 4 => {
                            // CALLVALUE DUP1 ISZERO PUSH JUMPI → no payable
                            if ins
                                .get(k + 1..k + 5)
                                .is_some_and(|t| t.iter().any(|y| y.op == 0x15))
                            {
                                payable = false;
                            }
                        }
                        0x55 => writes = true,
                        0x54 => reads = true,
                        0xf1 | 0xf2 | 0xf4 | 0xfa | 0xf0 | 0xf5 => calls = true,
                        0x35 => {
                            if let Some(p) = k
                                .checked_sub(1)
                                .and_then(|p| ins.get(p))
                                .filter(|y| (0x60..=0x7f).contains(&y.op))
                            {
                                let o = imm_u(p);
                                if o >= 4 && (o - 4).is_multiple_of(32) {
                                    args.insert(((o - 4) / 32) as u64);
                                }
                            }
                        }
                        _ => {}
                    }
                    if x.op == 0x56 || x.op == 0x57 {
                        if let Some(p) = k
                            .checked_sub(1)
                            .and_then(|p| ins.get(p))
                            .filter(|y| (0x60..=0x7f).contains(&y.op))
                        {
                            let d = imm_u(p) as usize;
                            if jumpdests.contains(&d) {
                                if let Some(t) = ins.iter().position(|y| y.pc == d) {
                                    queue.push(t);
                                }
                            }
                        }
                        if x.op == 0x56 {
                            break;
                        }
                    }
                    if matches!(x.op, 0x00 | 0xf3 | 0xfd | 0xfe | 0xff) {
                        break;
                    }
                    k += 1;
                }
            }
        }
        let mutability = if writes || calls {
            if payable {
                "payable"
            } else {
                "nonpayable"
            }
        } else if payable {
            "payable"
        } else if reads {
            "view"
        } else {
            "pure_or_view"
        };
        rep = rep.loc(
            Location::at_offset(a.pc as u64)
                .fact(format!("selector 0x{sel:08x} → {dest:#x}"))
                .inferred(),
        );
        fns.push(json!({
            "selector": format!("0x{sel:08x}"), "entry_offset": format!("{dest:#x}"), "valid_jumpdest": jumpdests.contains(&dest),
            "known_signature": known(sel),
            "args_min": args.iter().max().map(|m| m + 1).unwrap_or(0), "args_observed_slots": args.into_iter().collect::<Vec<_>>(),
            "mutability": { "value": mutability, "kind": "inferred", "basis": format!("payable={payable} sstore={writes} sload={reads} external_call={calls}") },
        }));
    }
    let push4 = ins.iter().filter(|x| x.op == 0x63).count();
    let has_fallback = ins.iter().take(30).any(|x| x.op == 0x36);
    let delegate = ins.iter().any(|x| x.op == 0xf4);
    let selfdestruct = ins.iter().any(|x| x.op == 0xff);
    let proxy_1167 = all.len() == 45 && all.starts_with(&[0x36, 0x3d, 0x3d, 0x37]);
    if fns.is_empty() {
        rep = rep.limit("no_dispatcher", "no se encontró un dispatcher de selectores (proxy, Vyper con otra forma, o código ofuscado)");
    }
    let preview: Vec<String> = ins
        .iter()
        .take(200)
        .map(|x| {
            if x.imm.is_empty() {
                format!("{:#06x} {}", x.pc, opname(x.op))
            } else {
                format!("{:#06x} {} 0x{}", x.pc, opname(x.op), hex(&x.imm))
            }
        })
        .collect();
    rep.summary = format!(
        "{} funciones públicas (selectores), {} bytes de código{}",
        fns.len(),
        code.len(),
        if delegate { ", usa DELEGATECALL" } else { "" }
    );
    rep.data = json!({
        "code_size": code.len(), "instructions": ins.len(), "jumpdests": jumpdests.len(), "creation_code": is_init,
        "functions": fns, "push4_count": push4, "has_fallback_check": has_fallback, "uses_delegatecall": delegate,
        "uses_selfdestruct": selfdestruct, "eip1167_minimal_proxy": proxy_1167, "metadata": metadata, "disassembly_preview": preview,
    });
    rep.coverage = Coverage::complete(ins.len() as u64);
    Ok(rep.limit("heuristic_args", "argumentos y mutabilidad son inferidos de patrones del compilador (solc); los tipos exactos no están en el bytecode"))
}
