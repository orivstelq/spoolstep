#![cfg(feature = "portable-replay")]
use serde_json::{Value, json};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

const BIN: &str = env!("CARGO_BIN_EXE_spoolstep");
const ROOT: &str = env!("CARGO_MANIFEST_DIR");
const FIXTURE: &str = include_str!("fixtures/recipes/replay-v1.json");
static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);

struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        loop {
            let path = std::env::temp_dir().join(format!(
                "spoolstep-portable-{}-{}",
                std::process::id(),
                NEXT_TEMP.fetch_add(1, Ordering::Relaxed)
            ));
            match fs::create_dir(&path) {
                Ok(()) => return Self(path),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => panic!("{error}"),
            }
        }
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}
fn cli(cwd: &Path, args: &[&str]) -> Output {
    Command::new(BIN)
        .current_dir(cwd)
        .args(args)
        .output()
        .unwrap()
}
fn report(output: Output, status: &str) -> Value {
    assert_eq!(
        output.status.success(),
        matches!(status, "verified_match" | "preview" | "recorded"),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let result: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(result["status"], status, "{result}");
    result
}

#[test]
fn recorded_recipe_reopens_in_fresh_process_from_unrelated_directory() {
    let original = Temp::new();
    let other = Temp::new();
    let source = original.0.join("source.spool");
    fs::write(&source, include_str!("../examples/replay.spool")).unwrap();
    report(
        cli(
            &original.0,
            &[
                "record",
                "source.spool",
                "--input",
                "500",
                "--checkpoints",
                "--sample",
                "3500",
                "--preview",
            ],
        ),
        "preview",
    );
    assert_eq!(fs::read_dir(&original.0).unwrap().count(), 1);
    report(
        cli(
            &original.0,
            &[
                "record",
                "source.spool",
                "--input",
                "500",
                "--checkpoints",
                "--sample",
                "3500",
                "--output",
                "recorded.json",
            ],
        ),
        "recorded",
    );
    fs::copy(
        original.0.join("recorded.json"),
        other.0.join("portable.json"),
    )
    .unwrap();
    drop(original);
    let result = report(
        cli(&other.0, &["validate", "portable.json"]),
        "verified_match",
    );
    assert_eq!(result["stop_step"], "14062");
    assert_eq!(result["result"], "125250");
    assert_eq!(result["samples"][1]["step"], "3500");
    let reopened = report(
        cli(&other.0, &["reopen", "portable.json"]),
        "verified_match",
    );
    assert_eq!(result, reopened);
    let mut child = Command::new(BIN)
        .current_dir(&other.0)
        .args(["reopen", "portable.json", "--debug"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"seek 3500\nstate\nheap @0\nio\nquit\n")
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(text.contains("Seek 3500 | replayed 428"));
    assert!(text.contains("n = 376"));
    assert!(text.contains("Cells [27218, 27156]"));
    assert!(text.contains("Transcript [45050]"));
    report(
        cli(&other.0, &["validate", "portable.json", "--input", "501"]),
        "divergence",
    );
    fs::write(other.0.join("changed.spool"), "fn main(){return 0;}").unwrap();
    report(
        cli(
            &other.0,
            &["validate", "portable.json", "--source", "changed.spool"],
        ),
        "divergence",
    );
}

#[test]
fn compatibility_fixtures_preserve_signed_values_and_trap_identity() {
    let root = Path::new(ROOT);
    let replay = report(
        cli(root, &["validate", "tests/fixtures/recipes/replay-v1.json"]),
        "verified_match",
    );
    assert_eq!(replay["samples"].as_array().unwrap().len(), 9);
    let trap = report(
        cli(root, &["validate", "tests/fixtures/recipes/trap-v1.json"]),
        "verified_match",
    );
    assert_eq!(trap["stop_step"], "9");
    assert_eq!(
        trap["terminal"],
        json!({"kind":"trap", "line":"1", "message":"integer overflow"})
    );
    assert_eq!(
        trap["transcript"],
        json!(["-9223372036854775808", "9223372036854775807"])
    );
    assert!(trap["result"].is_null());
}

#[test]
fn import_rejects_bad_versions_fields_budget_and_payloads() {
    let temp = Temp::new();
    let path = temp.0.join("recipe.json");
    let original: Value = serde_json::from_str(FIXTURE).unwrap();
    let validate = |recipe: &Value, status| {
        fs::write(&path, serde_json::to_vec(recipe).unwrap()).unwrap();
        report(cli(&temp.0, &["validate", "recipe.json"]), status)
    };
    let mut changed = original.clone();
    changed["source"] = Value::Null;
    validate(&changed, "absent_source");
    fs::write(
        temp.0.join("provided.spool"),
        changed["source"]
            .as_str()
            .unwrap_or(original["source"].as_str().unwrap()),
    )
    .unwrap();
    report(
        cli(
            &temp.0,
            &["validate", "recipe.json", "--source", "provided.spool"],
        ),
        "verified_match",
    );
    changed = original.clone();
    changed["input"] = Value::Null;
    validate(&changed, "absent_input");
    report(
        cli(&temp.0, &["validate", "recipe.json", "--input", "500"]),
        "verified_match",
    );
    changed = original.clone();
    changed["semantics"] = json!("future");
    validate(&changed, "incompatible_semantics");
    changed = original.clone();
    changed["view_only"] = json!(true);
    validate(&changed, "view_only");
    changed = original.clone();
    changed["samples"][1]["sha256"] = json!("0".repeat(64));
    validate(&changed, "divergence");
    changed = original.clone();
    changed["input"][0] = json!("0500");
    validate(&changed, "invalid_recipe");
    changed = original.clone();
    changed["stop_step"] = json!("18446744073709551615");
    validate(&changed, "invalid_recipe");
    changed = original.clone();
    changed["settings"]["steps"] = json!("1000001");
    validate(&changed, "invalid_recipe");
    changed = original.clone();
    changed["memory"] = json!([]);
    validate(&changed, "invalid_recipe");
    fs::write(&path, FIXTURE).unwrap();
    report(
        cli(&temp.0, &["validate", "recipe.json", "--max-steps", "1000"]),
        "budget_exhausted",
    );
    fs::write(&path, vec![b' '; 1024 * 1024 + 1]).unwrap();
    report(cli(&temp.0, &["validate", "recipe.json"]), "invalid_recipe");
    fs::write(&path, "{\"source\": ").unwrap();
    report(cli(&temp.0, &["validate", "recipe.json"]), "invalid_recipe");
}

#[test]
fn export_reference_redaction_breakpoints_and_budget() {
    let temp = Temp::new();
    fs::write(temp.0.join("source.spool"), "fn main(){while 1 {}}\n").unwrap();
    report(
        cli(
            &temp.0,
            &[
                "record",
                "source.spool",
                "--steps",
                "2",
                "--source-reference",
                "--output",
                "reference.json",
            ],
        ),
        "recorded",
    );
    report(
        cli(&temp.0, &["validate", "reference.json"]),
        "absent_source",
    );
    let budget = report(
        cli(
            &temp.0,
            &["validate", "reference.json", "--source", "source.spool"],
        ),
        "verified_match",
    );
    assert_eq!(budget["terminal"]["kind"], "instruction_budget");
    assert_eq!(budget["stop_step"], "2");
    let duplicate = cli(
        &temp.0,
        &[
            "record",
            "source.spool",
            "--steps",
            "3",
            "--output",
            "reference.json",
        ],
    );
    assert!(!duplicate.status.success());
    report(
        cli(
            &temp.0,
            &[
                "record",
                "source.spool",
                "--steps",
                "10",
                "--break",
                "1",
                "--output",
                "break.json",
            ],
        ),
        "recorded",
    );
    let at_break = report(cli(&temp.0, &["reopen", "break.json"]), "verified_match");
    assert_eq!(
        at_break["terminal"],
        json!({"kind":"breakpoint", "line":"1"})
    );
    assert_eq!(at_break["stop_step"], "0");
    report(
        cli(
            &temp.0,
            &[
                "record",
                "source.spool",
                "--steps",
                "1",
                "--redact",
                "--output",
                "redacted.json",
            ],
        ),
        "recorded",
    );
    let redacted: Value =
        serde_json::from_slice(&fs::read(temp.0.join("redacted.json")).unwrap()).unwrap();
    assert!(redacted["source"].is_null() && redacted["input"].is_null());
    report(cli(&temp.0, &["reopen", "redacted.json"]), "view_only");
}
