#![allow(clippy::indexing_slicing)]
//! cargo run -p reva-dotnet --example dn -- <dll> [metodo]
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let Some(p) = a.get(1) else { return };
    let b = std::fs::read(p).unwrap_or_default();
    let t = std::time::Instant::now();
    let img = match reva_dotnet::open(&b) {
        Ok(i) => i,
        Err(e) => {
            println!("ERROR {e}");
            return;
        }
    };
    if let Some(q) = a.get(2) {
        for r in reva_dotnet::find_methods(&img, q) {
            match reva_dotnet::method_il(&img, r, 500) {
                Ok(v) => println!("{}\n{}", v["signature"], v["text"].as_str().unwrap_or("")),
                Err(e) => println!("ERR {e}"),
            }
        }
        return;
    }
    let (v, l) = reva_dotnet::describe(&img, 20000);
    println!("{:?} ms={}", l, t.elapsed().as_millis());
    for k in [
        "runtime_version",
        "flags",
        "assembly",
        "module",
        "attributes",
        "assembly_refs",
        "module_refs",
        "native_dependencies",
        "obfuscation",
        "resources",
        "table_rows",
    ] {
        println!("{k}: {}", v[k]);
    }
    println!(
        "pinvoke[0..3]: {}",
        serde_json::to_string(
            &v["pinvoke"]
                .as_array()
                .map(|x| x.iter().take(3).collect::<Vec<_>>())
        )
        .unwrap_or_default()
    );
    println!(
        "types[0..4]: {}",
        serde_json::to_string(
            &v["types"]
                .as_array()
                .map(|x| x.iter().take(4).collect::<Vec<_>>())
        )
        .unwrap_or_default()
    );
    println!(
        "methods[0..4]: {}",
        serde_json::to_string(
            &v["methods"]
                .as_array()
                .map(|x| x.iter().take(4).collect::<Vec<_>>())
        )
        .unwrap_or_default()
    );
    println!(
        "us[0..8]: {}",
        serde_json::to_string(
            &v["user_strings"]
                .as_array()
                .map(|x| x.iter().take(8).collect::<Vec<_>>())
        )
        .unwrap_or_default()
    );
    let e = reva_dotnet::call_edges(&img, 100000);
    println!("edges {} ms={}", e.len(), t.elapsed().as_millis());
}
