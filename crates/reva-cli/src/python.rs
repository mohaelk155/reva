//! `reva script` y `reva python`: Python sobre el motor, sin GUI.

use crate::R;
use reva_engine::rpc;
use reva_engine::script::{ExecResult, Job, PyHost};
use reva_engine::Session;
use serde_json::{json, Value};
use std::io::{BufRead, Write};
use std::path::Path;

fn open(file: &Path, arch: Option<&str>) -> R<(Session, PyHost)> {
    let s = Session::open_persistent(file, arch, Session::default_db())?;
    let host = PyHost::start()?;
    Ok((s, host))
}

fn run_job(s: &mut Session, host: &mut PyHost, job: Job<'_>) -> R<ExecResult> {
    let entry = s.p().img.entry;
    let mut dispatch = |m: &str, p: &Value| -> R<Value> {
        match m {
            "jump" => Ok(Value::Null),
            "here" => Ok(json!(entry.or_else(|| s
                .p()
                .an
                .functions
                .first()
                .map(|f| f.start)))),
            _ => rpc::call_mut(s, m, p),
        }
    };
    let mut out = |t: &str, err: bool| {
        if err {
            eprint!("{t}");
        } else {
            print!("{t}");
            let _ = std::io::stdout().flush();
        }
    };
    host.exec(job, &mut dispatch, &mut out)
}

pub fn script(file: &Path, arch: Option<&str>, script: &Path, args: &[String]) -> R<()> {
    let (mut s, mut host) = open(file, arch)?;
    let r = run_job(&mut s, &mut host, Job::File { path: script, args })?;
    match r.error {
        Some(e) => Err(format!("el script falló:\n{e}")),
        None => Ok(()),
    }
}

pub fn repl(file: &Path, arch: Option<&str>, code: Option<&str>) -> R<()> {
    let (mut s, mut host) = open(file, arch)?;
    if let Some(c) = code {
        let r = run_job(&mut s, &mut host, Job::Repl { code: c })?;
        return match r.error {
            Some(e) => Err(e),
            None => Ok(()),
        };
    }
    errln!(
        "Reva · Python {} ({}) · {}",
        host.version,
        host.python,
        s.file_name
    );
    errln!("Módulos cargados: reva, idc, idautils, idaapi. Bloques: línea vacía para terminar. Ctrl+D para salir.");
    let stdin = std::io::stdin();
    let mut buf = String::new();
    loop {
        eprint!("{}", if buf.is_empty() { ">>> " } else { "... " });
        let mut line = String::new();
        if stdin
            .lock()
            .read_line(&mut line)
            .map_err(|e| e.to_string())?
            == 0
        {
            errln!();
            return Ok(());
        }
        let trimmed = line.trim_end();
        let opens_block = trimmed.ends_with(':');
        if buf.is_empty() && !opens_block {
            buf = line;
        } else if !buf.is_empty() && !trimmed.is_empty() {
            buf.push_str(&line);
            continue;
        } else if buf.is_empty() {
            buf = line;
            continue;
        }
        let code = std::mem::take(&mut buf);
        if code.trim().is_empty() {
            continue;
        }
        let r = run_job(&mut s, &mut host, Job::Repl { code: &code })?;
        if let Some(e) = r.error {
            eprint!("{e}");
        }
    }
}
