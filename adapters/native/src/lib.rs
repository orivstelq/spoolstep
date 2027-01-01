//! Native host adapters share immutable source/tape handling and the public engine.
use spoolstep::{MAX_SOURCE, Program, Value, compile, session::Session};
use std::fs::File;
use std::io::Read;
use std::path::Path;

pub const MAX_INPUT: usize = 4096;

pub fn decimal<T: std::str::FromStr + ToString>(text: &str) -> Result<T, String> {
    let value: T = text
        .parse()
        .map_err(|_| "invalid canonical decimal".to_owned())?;
    if value.to_string() != text {
        return Err("invalid canonical decimal".into());
    }
    Ok(value)
}

pub fn tape(values: &[String]) -> Result<Vec<i64>, String> {
    if values.len() > MAX_INPUT {
        return Err("input tape exceeds 4096 values".into());
    }
    values.iter().map(|value| decimal(value)).collect()
}

pub fn read_file(path: &Path, limit: usize) -> Result<Vec<u8>, String> {
    if !path.metadata().map_err(|_| "file unavailable")?.is_file() {
        return Err("expected a regular local file".into());
    }
    let mut bytes = Vec::new();
    File::open(path)
        .map_err(|_| "file unavailable")?
        .take((limit + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|_| "could not read file")?;
    if bytes.len() > limit {
        return Err("file exceeds size limit".into());
    }
    Ok(bytes)
}

pub fn source(path: &Path) -> Result<String, String> {
    String::from_utf8(read_file(path, MAX_SOURCE)?).map_err(|_| "source is not UTF-8".into())
}

pub fn value_text(value: Value) -> String {
    value.to_string()
}

self_cell::self_cell! {
    pub struct OwnedSession {
        owner: Program,
        #[covariant]
        dependent: Session,
    }
}

pub fn session(
    source: &str,
    input: Vec<i64>,
    history: usize,
    checkpoints: bool,
) -> Result<OwnedSession, String> {
    let program = compile(source).map_err(|e| e.to_string())?;
    OwnedSession::try_new(program, |p| {
        Session::new(p, input, history, checkpoints).map_err(|e| e.to_string())
    })
}
