#![allow(clippy::indexing_slicing)]
//! cargo run -p reva-artifacts --example dump -- <fichero> [formato]
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let Some(p) = a.get(1) else { return };
    let inp = match reva_artifacts::Input::from_path(std::path::Path::new(p)) {
        Ok(i) => i,
        Err(e) => {
            eprintln!("{e}");
            return;
        }
    };
    println!("detect: {:?}", reva_artifacts::detect(&inp));
    match reva_artifacts::inspect(&inp, a.get(2).map(String::as_str)) {
        Ok(r) => println!("{}", serde_json::to_string_pretty(&r).unwrap_or_default()),
        Err(e) => println!("ERROR: {e}"),
    }
}
