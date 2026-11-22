#![allow(clippy::indexing_slicing)]
//! cargo run -p reva-live --example live -- browse <url> [steps] | frida <programa> | (estado)
fn main() {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(String::as_str) {
        Some("browse") => {
            let mut s = reva_live::browser::BrowseSpec::new(&args[2]);
            if let Some(st) = args.get(3) { s.steps = serde_json::from_str(st).unwrap_or_default(); }
            s.screenshot = Some(std::env::temp_dir().join("reva-shot.png"));
            match reva_live::browser::browse(&s) { Ok(v) => println!("{}", serde_json::to_string_pretty(&v).unwrap_or_default()), Err(e) => println!("ERR {e}") }
        }
        Some("frida") => {
            let t = reva_live::frida::Target { spawn: vec![args[2].clone()], stdin: Some("kabra\n123\n".into()), ..Default::default() };
            let h = reva_live::frida::Hooks { native: vec!["puts".into(), "fopen".into(), "printf".into()], ..Default::default() };
            match reva_live::frida::trace(&t, &h, None, 3) { Ok(mut v) => { v["script"] = serde_json::Value::Null; println!("{}", serde_json::to_string_pretty(&v).unwrap_or_default()) }, Err(e) => println!("ERR {e}") }
        }
        _ => println!("{}", reva_live::status()),
    }
}
