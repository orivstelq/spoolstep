//! Bounded, provider-neutral deterministic test runner.
use serde::Deserialize;
use serde_json::{Value as Json, json};
use spoolstep::portable::{self, Plan, Status};
use spoolstep::session::{Action, DEFAULT_HISTORY, Limits, Progress, Session, StopKind};
use spoolstep::{Location, Value, compile};
use spoolstep_native_adapters::{decimal, read_file, source, tape};
use std::fs::{self, File};
use std::path::{Component, Path, PathBuf};
use std::process::ExitCode;

const MAX_CASES: usize = 64;
const MAX_SUITE: usize = 1024 * 1024;
const MAX_TOTAL_STEPS: u64 = 4_000_000;
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Suite {
    schema: String,
    cases: Vec<Case>,
}
#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Case {
    Program {
        name: String,
        source: String,
        input: Vec<String>,
        budget: String,
        expected: Expectation,
        #[serde(default)]
        decision: Option<Decision>,
    },
    Replay {
        name: String,
        recipe: String,
    },
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Expectation {
    result: String,
    transcript: Vec<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Decision {
    function: String,
    local: String,
    occurrence: u64,
    value: String,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Policy {
    None,
    Redacted,
    Full,
}
struct Options {
    suite: PathBuf,
    policy: Policy,
    artifacts: Option<PathBuf>,
}
fn options() -> Result<Options, String> {
    let mut args = std::env::args_os().skip(1);
    let suite = PathBuf::from(args.next().ok_or(
        "usage: spoolstep-suite SUITE [--export none|redacted|full --artifacts DIRECTORY]",
    )?);
    let mut policy = None;
    let mut artifacts = None;
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--export") if policy.is_none() => {
                policy = Some(
                    match args.next().and_then(|v| v.into_string().ok()).as_deref() {
                        Some("none") => Policy::None,
                        Some("redacted") => Policy::Redacted,
                        Some("full") => Policy::Full,
                        _ => return Err("invalid export policy".into()),
                    },
                );
            }
            Some("--artifacts") if artifacts.is_none() => {
                artifacts = Some(PathBuf::from(
                    args.next().ok_or("artifact directory required")?,
                ))
            }
            _ => return Err("unknown or repeated option".into()),
        }
    }
    let policy = policy.unwrap_or(Policy::None);
    if (policy == Policy::None) != artifacts.is_none() {
        return Err("explicit full/redacted export requires an artifact directory; none creates no artifacts".into());
    }
    Ok(Options {
        suite,
        policy,
        artifacts,
    })
}
fn local(root: &Path, name: &str) -> Result<PathBuf, String> {
    let path = Path::new(name);
    if path.as_os_str().is_empty()
        || path
            .components()
            .any(|c| !matches!(c, Component::Normal(_) | Component::CurDir))
    {
        return Err("suite file must be a relative local path".into());
    }
    let resolved = root
        .join(path)
        .canonicalize()
        .map_err(|_| "suite file unavailable")?;
    if !resolved.starts_with(root) {
        return Err("suite file escapes suite directory".into());
    }
    Ok(resolved)
}
fn valid_value(s: &str) -> bool {
    if let Some(id) = s.strip_prefix('@') {
        decimal::<usize>(id).is_ok_and(|n| n < spoolstep::MAX_OBJECTS)
    } else {
        decimal::<i64>(s).is_ok()
    }
}
fn invalid(name: &str, detail: impl Into<String>) -> Json {
    json!({"name":name,"status":"invalid_configuration","detail":detail.into()})
}
fn code(status: &str) -> u8 {
    match status {
        "passed" => 0,
        "failed" | "divergence" => 1,
        "invalid_configuration" => 2,
        "trap" => 3,
        "incomplete" => 4,
        "incompatible_replay" => 5,
        _ => 2,
    }
}
fn canonical(value: Value) -> String {
    value.to_string()
}
fn create_artifact(
    index: usize,
    options: &Options,
    plan: &Plan,
    report: &mut Json,
) -> Result<(), String> {
    if options.policy == Policy::None {
        return Ok(());
    }
    let root = options.artifacts.as_ref().expect("explicit policy");
    fs::create_dir_all(root).map_err(|_| "could not create artifact directory")?;
    let recipe = portable::record(plan, false, options.policy == Policy::Redacted)?;
    let name = format!("case-{:03}.json", index + 1);
    let mut bytes = Vec::new();
    portable::write_recipe(&recipe, &mut bytes)?;
    use std::io::Write;
    File::create_new(root.join(&name))
        .map_err(|_| "artifact exists or could not be created")?
        .write_all(&bytes)
        .map_err(|_| "could not write recipe")?;
    report["artifact"] = json!({"file":name,"view_only":recipe.view_only,"step":recipe.stop_step,"source_included":recipe.source.is_some(),"input_included":recipe.input.is_some()});
    Ok(())
}
fn execute_case(case: &Case, root: &Path, index: usize, options: &Options) -> Result<Json, String> {
    match case {
        Case::Replay { name, recipe } => {
            let bytes = read_file(&local(root, recipe)?, portable::MAX_RECIPE_BYTES)?;
            let recipe = portable::read_recipe(bytes.as_slice())?;
            let report = portable::verify(&recipe, None, None, portable::MAX_STEPS);
            let status = match report.status {
                Status::VerifiedMatch => "passed",
                Status::IncompatibleSemantics | Status::ViewOnly => "incompatible_replay",
                Status::AbsentSource | Status::AbsentInput | Status::BudgetExhausted => {
                    "incomplete"
                }
                Status::Divergence => "divergence",
                Status::InvalidRecipe => "invalid_configuration",
            };
            Ok(
                json!({"name":name,"status":status,"replay_status":report.status,"expected":{"step":recipe.stop_step,"terminal":recipe.terminal},"observed":{"step":report.stop_step,"terminal":report.terminal,"result":report.result,"transcript":report.transcript}}),
            )
        }
        Case::Program {
            name,
            source: filename,
            input,
            budget,
            expected,
            decision,
        } => {
            let steps: u64 = decimal(budget)?;
            let input = tape(input)?;
            if steps == 0 || steps > portable::MAX_STEPS {
                return Err("case instruction budget out of range".into());
            }
            if !valid_value(&expected.result)
                || expected.transcript.len() > 4096
                || expected.transcript.iter().any(|s| !valid_value(s))
            {
                return Err("invalid expected values".into());
            }
            let source = source(&local(root, filename)?)?;
            let program = match compile(&source) {
                Ok(p) => p,
                Err(e) => {
                    return Ok(
                        json!({"name":name,"status":"invalid_configuration","detail":e.message,"coordinate":{"line":e.line}}),
                    );
                }
            };
            let decision_location = if let Some(d) = decision {
                if d.occurrence == 0 || d.occurrence > steps || !valid_value(&d.value) {
                    return Err("invalid decision assertion".into());
                }
                let function = program
                    .functions()
                    .iter()
                    .position(|f| f.name == d.function)
                    .ok_or("unknown decision function")?;
                let mut slots = program.functions()[function]
                    .locals
                    .iter()
                    .enumerate()
                    .filter(|(_, n)| **n == d.local);
                let slot = slots
                    .next()
                    .map(|(i, _)| i)
                    .ok_or("unknown decision local")?;
                if slots.next().is_some() {
                    return Err("ambiguous decision local".into());
                }
                Some(Location::Local { function, slot })
            } else {
                None
            };
            let mut session = Session::new(&program, input.clone(), DEFAULT_HISTORY, true)
                .map_err(|e| e.to_string())?;
            let mut command = session.begin(
                Action::Continue,
                Limits {
                    instructions: steps,
                    replay: 0,
                },
            );
            let mut occurrence = 0;
            let mut observation = None;
            let mut observed_step = None;
            let mut last_coordinate = None;
            let stopped = loop {
                match session.poll(&mut command,256,||false,|event|{
                let function=&program.functions()[event.function].name;
                last_coordinate=Some(json!({"function":function,"line":event.instruction.line,"pc":event.pc,"step":event.step.to_string()}));
                if let (Some(assertion),Some(store))=(decision,event.store){if Some(store.location)==decision_location{occurrence+=1;if occurrence==assertion.occurrence{observed_step=Some(event.step);observation=Some(json!({"function":function,"local":assertion.local,"occurrence":occurrence.to_string(),"expected":assertion.value,"observed":canonical(store.after),"before":store.before.map(canonical),"line":event.instruction.line,"pc":event.pc,"step":event.step.to_string()}));}}}
            }){Progress::Pending(_)=>{},Progress::Stopped(stop)=>break stop}
            };
            let state = session.state();
            let result = state.result.map(canonical);
            let transcript: Vec<_> = state.transcript.iter().copied().map(canonical).collect();
            let decision_matches = decision.is_none()
                || observation
                    .as_ref()
                    .is_some_and(|v| v["expected"] == v["observed"]);
            let (status, detail, coordinate) = match &stopped.kind {
                StopKind::Halt(_) => {
                    let matches = decision_matches
                        && result.as_ref() == Some(&expected.result)
                        && transcript == expected.transcript;
                    (
                        if matches { "passed" } else { "failed" },
                        if matches {
                            "expected result and transcript"
                        } else {
                            "assertion mismatch"
                        }
                        .to_owned(),
                        if !decision_matches {
                            observation.clone().or(last_coordinate)
                        } else {
                            last_coordinate
                        },
                    )
                }
                StopKind::Trap(e) => (
                    "trap",
                    e.message.clone(),
                    Some(
                        json!({"line":e.line,"step":state.steps.to_string(),"function":state.frames.last().map(|f|program.functions()[f.function].name.as_str()),"pc":state.frames.last().map(|f|f.instruction)}),
                    ),
                ),
                StopKind::InstructionBudget => (
                    "incomplete",
                    "instruction budget exhausted".into(),
                    last_coordinate,
                ),
                _ => (
                    "incomplete",
                    "unexpected debugger stop".into(),
                    last_coordinate,
                ),
            };
            let mut report = json!({"name":name,"status":status,"detail":detail,"expected":{"result":expected.result,"transcript":expected.transcript},"observed":{"result":result,"transcript":transcript,"step":state.steps.to_string(),"consumed_input":state.consumed_input.to_string()},"decision":observation,"coordinate":coordinate});
            if status != "passed" && options.policy != Policy::None {
                let record_steps = if decision_matches {
                    steps
                } else {
                    observed_step.unwrap_or(steps)
                };
                let plan = Plan {
                    source,
                    input,
                    steps: record_steps,
                    history: DEFAULT_HISTORY,
                    checkpoints: true,
                    breakpoints: vec![],
                    samples: vec![],
                };
                if let Err(detail) = create_artifact(index, options, &plan, &mut report) {
                    report["artifact_error"] = json!(detail);
                    report["status"] = json!("invalid_configuration");
                }
            }
            Ok(report)
        }
    }
}
fn run(options: &Options) -> Result<(Json, u8), String> {
    let bytes = read_file(&options.suite, MAX_SUITE)?;
    let suite: Suite = serde_json::from_slice(&bytes).map_err(|_| "invalid suite JSON")?;
    if suite.schema != "spoolstep-suite-1"
        || suite.cases.is_empty()
        || suite.cases.len() > MAX_CASES
    {
        return Err("unsupported suite schema or case count".into());
    }
    let mut total = 0u64;
    let mut names = std::collections::BTreeSet::new();
    for case in &suite.cases {
        let (name, budget) = match case {
            Case::Program { name, budget, .. } => (name, decimal::<u64>(budget)?),
            Case::Replay { name, .. } => (name, portable::MAX_STEPS),
        };
        if name.is_empty() || name.len() > 128 || !names.insert(name) {
            return Err("case names must be unique and bounded".into());
        }
        total = total.checked_add(budget).ok_or("suite budget overflow")?;
        if budget == 0 || budget > portable::MAX_STEPS || total > MAX_TOTAL_STEPS {
            return Err("suite exceeds instruction budget limits".into());
        }
    }
    let directory = options
        .suite
        .canonicalize()
        .map_err(|_| "suite unavailable")?;
    let root = directory.parent().ok_or("suite directory unavailable")?;
    let cases: Vec<_> = suite
        .cases
        .iter()
        .enumerate()
        .map(|(index, case)| {
            let name = match case {
                Case::Program { name, .. } | Case::Replay { name, .. } => name,
            };
            execute_case(case, root, index, options).unwrap_or_else(|detail| invalid(name, detail))
        })
        .collect();
    let exit = cases
        .iter()
        .map(|r| code(r["status"].as_str().unwrap_or("invalid_configuration")))
        .max()
        .unwrap_or(2);
    Ok((
        json!({"schema":"spoolstep-suite-report-1","status":if exit==0{"passed"}else{"failed"},"exit_code":exit,"export_policy":match options.policy{Policy::None=>"none",Policy::Redacted=>"redacted",Policy::Full=>"full"},"cases":cases}),
        exit,
    ))
}
fn main() -> ExitCode {
    let result = options().and_then(|o| run(&o));
    let (report, code) = match result {
        Ok(v) => v,
        Err(detail) => (
            json!({"schema":"spoolstep-suite-report-1","status":"invalid_configuration","detail":detail,"exit_code":2,"cases":[]}),
            2,
        ),
    };
    println!(
        "{}",
        serde_json::to_string_pretty(&report).expect("JSON report")
    );
    ExitCode::from(code)
}
