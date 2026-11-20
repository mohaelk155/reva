//! Ningún parser debe entrar en pánico con entradas truncadas o corruptas.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use reva_artifacts::{kinds, Input};
use std::path::PathBuf;

fn fixtures() -> Vec<(String, Vec<u8>)> {
    let d = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/artifacts");
    let mut v: Vec<(String, Vec<u8>)> = std::fs::read_dir(&d)
        .unwrap()
        .filter_map(Result::ok)
        .filter(|e| e.path().is_file())
        .map(|e| {
            (
                e.file_name().to_string_lossy().into_owned(),
                std::fs::read(e.path()).unwrap(),
            )
        })
        .filter(|(_, b)| b.len() < 200_000)
        .collect();
    v.sort();
    v
}

/// xorshift determinista
fn rng(seed: &mut u64) -> u64 {
    *seed ^= *seed << 13;
    *seed ^= *seed >> 7;
    *seed ^= *seed << 17;
    *seed
}

#[test]
fn no_panics_on_truncated_or_corrupted_inputs() {
    let ks = kinds();
    let mut seed = 0x5eed_u64;
    let mut cases = 0usize;
    for (name, bytes) in fixtures() {
        let n = bytes.len();
        let mut variants: Vec<Vec<u8>> = Vec::new();
        for cut in [
            0,
            1,
            4,
            8,
            16,
            31,
            64,
            n / 3,
            n / 2,
            n.saturating_sub(13),
            n.saturating_sub(1),
        ] {
            variants.push(bytes[..cut.min(n)].to_vec());
        }
        for _ in 0..12 {
            let mut b = bytes.clone();
            for _ in 0..8 {
                if b.is_empty() {
                    break;
                }
                let k = (rng(&mut seed) as usize) % b.len();
                b[k] = rng(&mut seed) as u8;
            }
            variants.push(b);
        }
        // Campos de longitud/offset a valores extremos en la cabecera.
        for at in (0..n.min(256)).step_by(12) {
            let mut b = bytes.clone();
            b[at..(at + 4).min(n)].iter_mut().for_each(|x| *x = 0xff);
            variants.push(b);
        }
        for v in variants {
            for k in &ks {
                let inp = Input::from_bytes(&name, v.clone());
                let r = std::panic::catch_unwind(|| {
                    let _ = (k.sniff)(&inp);
                    let _ = (k.inspect)(&inp);
                });
                assert!(
                    r.is_ok(),
                    "pánico: formato {} con variante de {name} ({} bytes)",
                    k.id,
                    v.len()
                );
                cases += 1;
            }
        }
    }
    assert!(cases > 1000);
}
