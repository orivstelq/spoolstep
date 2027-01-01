use serde_json::{Value, json};
use std::{
    fs,
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicU64, Ordering},
};
const BIN: &str = env!("CARGO_BIN_EXE_spoolstep-suite");
struct Temp(PathBuf);
static NEXT: AtomicU64 = AtomicU64::new(0);
impl Temp {
    fn new() -> Self {
        loop {
            let p = std::env::temp_dir().join(format!(
                "spoolstep-suite-test-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            match fs::create_dir(&p) {
                Ok(()) => return Self(p),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => panic!("{e}"),
            }
        }
    }
    fn write(&self, name: &str, body: impl AsRef<[u8]>) {
        fs::write(self.0.join(name), body).unwrap();
    }
    fn run(&self, case: Value, options: &[&str]) -> (i32, Value) {
        self.write(
            "suite.json",
            serde_json::to_vec(&json!({"schema":"spoolstep-suite-1","cases":[case]})).unwrap(),
        );
        let output = Command::new(BIN)
            .current_dir(&self.0)
            .arg("suite.json")
            .args(options)
            .output()
            .unwrap();
        (
            output.status.code().unwrap(),
            serde_json::from_slice(&output.stdout).unwrap(),
        )
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}
fn case(source: &str, budget: &str, result: &str) -> Value {
    json!({"kind":"program","name":"case","source":source,"input":[],"budget":budget,"expected":{"result":result,"transcript":[]}})
}
#[test]
fn statuses_and_explicit_exports_are_distinct() {
    let t = Temp::new();
    t.write("pass.spool", "fn main(){return 3;}");
    t.write("trap.spool", "fn main(){return 1/0;}");
    t.write("loop.spool", "fn main(){while 1 {}}");
    let (status, r) = t.run(case("pass.spool", "100", "3"), &[]);
    assert_eq!(status, 0);
    assert_eq!(r["cases"][0]["status"], "passed");
    let (status, r) = t.run(case("pass.spool", "100", "4"), &[]);
    assert_eq!(status, 1);
    assert!(r["cases"][0].get("artifact").is_none());
    let (status, r) = t.run(
        case("pass.spool", "100", "4"),
        &["--export", "full", "--artifacts", "full"],
    );
    assert_eq!(status, 1);
    assert_eq!(r["cases"][0]["artifact"]["source_included"], true);
    let recipe: spoolstep::portable::Recipe =
        serde_json::from_slice(&fs::read(t.0.join("full/case-001.json")).unwrap()).unwrap();
    assert_eq!(
        spoolstep::portable::verify(&recipe, None, None, 1000).status,
        spoolstep::portable::Status::VerifiedMatch
    );
    let (status, r) = t.run(
        case("pass.spool", "100", "4"),
        &["--export", "redacted", "--artifacts", "redacted"],
    );
    assert_eq!(status, 1);
    assert_eq!(r["cases"][0]["artifact"]["view_only"], true);
    let redacted: Value =
        serde_json::from_slice(&fs::read(t.0.join("redacted/case-001.json")).unwrap()).unwrap();
    assert!(redacted["source"].is_null() && redacted["input"].is_null());
    assert_eq!(t.run(case("../other.spool", "100", "3"), &[]).0, 2);
    assert_eq!(t.run(case("trap.spool", "100", "3"), &[]).0, 3);
    assert_eq!(t.run(case("loop.spool", "5", "3"), &[]).0, 4);
    let mut incompatible = serde_json::to_value(recipe).unwrap();
    incompatible["semantics"] = json!("future");
    t.write(
        "incompatible.json",
        serde_json::to_vec(&incompatible).unwrap(),
    );
    assert_eq!(
        t.run(
            json!({"kind":"replay","name":"future","recipe":"incompatible.json"}),
            &[]
        )
        .0,
        5
    );
}
