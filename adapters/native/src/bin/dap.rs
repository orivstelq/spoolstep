//! Debug Adapter Protocol over bounded stdio frames. The VM never invokes a shell.
use serde::Deserialize;
use serde_json::{Value as Json, json};
use spoolstep::portable::{self, Terminal};
use spoolstep::session::{
    Action, Command, DEFAULT_HISTORY, DEFAULT_REPLAY_BUDGET, FrameHandle, Limits, Progress,
    Session, Stop, StopKind,
};
use spoolstep::{Location, Value};
use spoolstep_native_adapters::{OwnedSession, decimal, read_file, session, source, tape};
use std::collections::BTreeMap;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, TryRecvError};

const MAX_MESSAGE: usize = 1024 * 1024;
const MAX_HEADER: usize = 8192;
const MAX_HANDLES: usize = 8192;
const PAGE: usize = 128;
const SLICE: u64 = 256;
const THREAD: u64 = 1;

#[derive(Debug, Deserialize)]
struct Request {
    seq: u64,
    #[serde(rename = "type")]
    kind: String,
    command: String,
    #[serde(default)]
    arguments: Json,
}
fn read_request(reader: &mut impl BufRead) -> Result<Option<Request>, String> {
    let mut length = None;
    let mut used = 0;
    loop {
        let mut line = Vec::new();
        let count = reader
            .by_ref()
            .take((MAX_HEADER + 1 - used) as u64)
            .read_until(b'\n', &mut line)
            .map_err(|_| "DAP header read failed")?;
        if count == 0 && used == 0 {
            return Ok(None);
        }
        used += count;
        if count == 0 || used > MAX_HEADER || !line.ends_with(b"\r\n") {
            return Err("invalid or oversized DAP header".into());
        }
        if line == b"\r\n" {
            break;
        }
        let header = std::str::from_utf8(&line[..line.len() - 2])
            .map_err(|_| "invalid DAP header encoding")?;
        let (name, value) = header.split_once(':').ok_or("invalid DAP header")?;
        if name.eq_ignore_ascii_case("Content-Length") {
            if length.is_some() {
                return Err("duplicate Content-Length".into());
            }
            let n = value
                .trim()
                .parse::<usize>()
                .map_err(|_| "invalid Content-Length")?;
            if n == 0 || n > MAX_MESSAGE {
                return Err("invalid DAP message size".into());
            }
            length = Some(n);
        }
    }
    let mut body = vec![0; length.ok_or("missing Content-Length")?];
    reader
        .read_exact(&mut body)
        .map_err(|_| "truncated DAP message")?;
    let request: Request = serde_json::from_slice(&body).map_err(|_| "invalid DAP request JSON")?;
    if request.kind != "request"
        || request.seq == 0
        || request.seq > i32::MAX as u64
        || request.command.len() > 128
        || !(request.arguments.is_null() || request.arguments.is_object())
    {
        return Err("invalid DAP request envelope".into());
    }
    Ok(Some(request))
}
struct Output<W> {
    writer: W,
    seq: u32,
}
impl<W: Write> Output<W> {
    fn send(&mut self, mut value: Json) -> io::Result<()> {
        self.seq = self
            .seq
            .checked_add(1)
            .filter(|n| *n <= i32::MAX as u32)
            .ok_or_else(|| io::Error::other("DAP sequence exhausted"))?;
        value["seq"] = json!(self.seq);
        let body = serde_json::to_vec(&value).map_err(io::Error::other)?;
        if body.len() > MAX_MESSAGE {
            return Err(io::Error::other("DAP response exceeds bound"));
        }
        write!(self.writer, "Content-Length: {}\r\n\r\n", body.len())?;
        self.writer.write_all(&body)?;
        self.writer.flush()
    }
    fn response(&mut self, req: &Request, result: Result<Json, String>) -> io::Result<()> {
        match result {
            Ok(body)=>self.send(json!({"type":"response","request_seq":req.seq,"success":true,"command":req.command,"body":body})),
            Err(message)=>self.send(json!({"type":"response","request_seq":req.seq,"success":false,"command":req.command,"message":message})),
        }
    }
    fn event(&mut self, name: &str, body: Json) -> io::Result<()> {
        self.send(json!({"type":"event","event":name,"body":body}))
    }
}
fn required_string<'a>(args: &'a Json, key: &str) -> Result<&'a str, String> {
    args.get(key)
        .and_then(Json::as_str)
        .ok_or_else(|| format!("{key} is required"))
}
fn optional_usize(args: &Json, key: &str, default: usize) -> Result<usize, String> {
    match args.get(key) {
        None => Ok(default),
        Some(value) => value
            .as_u64()
            .and_then(|v| usize::try_from(v).ok())
            .ok_or_else(|| format!("invalid {key}")),
    }
}
fn numeric(args: &Json, key: &str, default: u64) -> Result<u64, String> {
    match args.get(key) {
        None => Ok(default),
        Some(v) => v
            .as_u64()
            .or_else(|| v.as_str().and_then(|s| decimal(s).ok()))
            .ok_or_else(|| format!("invalid {key}")),
    }
}
fn bool_arg(args: &Json, key: &str, default: bool) -> Result<bool, String> {
    match args.get(key) {
        None => Ok(default),
        Some(value) => value.as_bool().ok_or_else(|| format!("invalid {key}")),
    }
}
fn thread(args: &Json) -> Result<(), String> {
    if args.get("threadId").and_then(Json::as_u64) == Some(THREAD) {
        Ok(())
    } else {
        Err("unknown thread".into())
    }
}
fn canonical_path(path: &str) -> Result<PathBuf, String> {
    Path::new(path)
        .canonicalize()
        .map_err(|_| "local path unavailable".into())
}
fn input_arg(args: &Json) -> Result<Option<Vec<i64>>, String> {
    args.get("input")
        .map(|v| {
            let strings: Vec<String> = serde_json::from_value(v.clone())
                .map_err(|_| "input must be decimal string array")?;
            tape(&strings)
        })
        .transpose()
}

#[derive(Clone)]
struct SourceInfo {
    text: String,
    path: Option<PathBuf>,
    name: String,
}
impl SourceInfo {
    fn json(&self) -> Json {
        match &self.path {
            Some(path) => json!({"name":self.name,"path":path,"sourceReference":0}),
            None => {
                json!({"name":self.name,"sourceReference":1,"origin":"verified portable recipe"})
            }
        }
    }
    fn matches(&self, source: &Json) -> bool {
        if let Some(path) = &self.path {
            source
                .get("path")
                .and_then(Json::as_str)
                .and_then(|p| canonical_path(p).ok())
                .as_ref()
                == Some(path)
        } else {
            source.get("sourceReference").and_then(Json::as_u64) == Some(1)
        }
    }
}
#[derive(Clone, Copy, Debug)]
enum Handle {
    Frame(FrameHandle, usize),
    Locals(FrameHandle),
    Operands(FrameHandle, usize),
    Heap,
    Object(usize),
    Transcript,
    Input,
    Execution,
}
#[derive(Clone, Copy)]
enum SourceStep {
    In,
    Next,
    Out,
    Back,
}
struct SourceJob {
    mode: SourceStep,
    depth: usize,
    skip_current: bool,
    remaining: Limits,
}
enum Work {
    Shared(Command),
    Source(SourceJob),
}
struct Job {
    work: Work,
    cancel: bool,
    forward: bool,
    transcript_before: usize,
}
struct Adapter {
    initialized: bool,
    configured: bool,
    lines_one: bool,
    columns_one: bool,
    current: Option<OwnedSession>,
    source: Option<SourceInfo>,
    input: Vec<i64>,
    initial_stop: bool,
    verified_recipe: bool,
    last: StopKind,
    budget: u64,
    handles: BTreeMap<u32, Handle>,
    object_handles: BTreeMap<usize, u32>,
    next_handle: u32,
    running: Option<Job>,
}
impl Default for Adapter {
    fn default() -> Self {
        Self {
            initialized: false,
            configured: false,
            lines_one: true,
            columns_one: true,
            current: None,
            source: None,
            input: Vec::new(),
            initial_stop: true,
            verified_recipe: false,
            last: StopKind::Completed,
            budget: 100_000,
            handles: BTreeMap::new(),
            object_handles: BTreeMap::new(),
            next_handle: 0,
            running: None,
        }
    }
}
impl Adapter {
    fn current(&self) -> Result<&Session<'_>, String> {
        self.current
            .as_ref()
            .map(OwnedSession::borrow_dependent)
            .ok_or("no launched session".into())
    }
    fn source(&self) -> Result<&SourceInfo, String> {
        self.source.as_ref().ok_or("no launched source".into())
    }
    fn dap_line(&self, line: usize) -> usize {
        if self.lines_one {
            line.max(1)
        } else {
            line.saturating_sub(1)
        }
    }
    fn engine_line(&self, line: u64) -> Option<usize> {
        let line = if self.lines_one {
            line
        } else {
            line.checked_add(1)?
        };
        usize::try_from(line).ok().filter(|n| *n > 0)
    }
    fn column(&self) -> usize {
        usize::from(self.columns_one)
    }
    fn clear_handles(&mut self) {
        self.handles.clear();
        self.object_handles.clear();
    }
    fn insert(&mut self, handle: Handle) -> Result<u32, String> {
        if self.handles.len() >= MAX_HANDLES {
            return Err("inspection handle limit reached".into());
        }
        self.next_handle = self
            .next_handle
            .checked_add(1)
            .filter(|n| *n <= i32::MAX as u32)
            .ok_or("inspection handle identity exhausted")?;
        self.handles.insert(self.next_handle, handle);
        Ok(self.next_handle)
    }
    fn object_ref(&mut self, id: usize) -> Result<u32, String> {
        if let Some(&handle) = self.object_handles.get(&id) {
            return Ok(handle);
        }
        let handle = self.insert(Handle::Object(id))?;
        self.object_handles.insert(id, handle);
        Ok(handle)
    }
    fn lookup_handle(&self, args: &Json, key: &str) -> Result<Handle, String> {
        let id = args
            .get(key)
            .and_then(Json::as_u64)
            .and_then(|n| u32::try_from(n).ok())
            .ok_or("missing or invalid inspection handle")?;
        self.handles
            .get(&id)
            .copied()
            .ok_or_else(|| "stale or unknown inspection handle".into())
    }
    fn frame(&self, args: &Json, key: &str) -> Result<(FrameHandle, usize), String> {
        match self.lookup_handle(args, key)? {
            Handle::Frame(handle, depth) => {
                self.current()?.inspect_frame(handle).ok_or("stale frame")?;
                Ok((handle, depth))
            }
            _ => Err("expected a frame handle".into()),
        }
    }
    fn initialize(&mut self, args: &Json) -> Result<Json, String> {
        if self.initialized {
            return Err("already initialized".into());
        }
        if args
            .get("pathFormat")
            .and_then(Json::as_str)
            .is_some_and(|p| p != "path")
        {
            return Err("only local path format is supported".into());
        }
        self.lines_one = bool_arg(args, "linesStartAt1", true)?;
        self.columns_one = bool_arg(args, "columnsStartAt1", true)?;
        self.initialized = true;
        Ok(
            json!({"supportsConfigurationDoneRequest":true,"supportsStepBack":true,"supportsSteppingGranularity":true,"supportsDataBreakpoints":true,"supportsEvaluateForHovers":true,"supportsExceptionInfoRequest":true,"supportsSetVariable":false,"supportsConditionalBreakpoints":false,"supportsHitConditionalBreakpoints":false,"supportsLogPoints":false,"supportsRestartRequest":false,"supportsReadMemoryRequest":false,"exceptionBreakpointFilters":[]}),
        )
    }
    fn launch(&mut self, args: &Json) -> Result<Json, String> {
        if !self.initialized || self.current.is_some() {
            return Err("initialize before one launch".into());
        }
        if bool_arg(args, "noDebug", false)? {
            return Err("noDebug is unsupported".into());
        }
        let budget = numeric(args, "steps", 100_000)?;
        if budget == 0 || budget > portable::MAX_STEPS {
            return Err("instruction budget exceeds host limit".into());
        }
        let input = input_arg(args)?;
        let program = args.get("program").and_then(Json::as_str);
        let recipe = args.get("recipe").and_then(Json::as_str);
        let (owned, info, tape, verified, last) = match (program, recipe) {
            (Some(path), None) => {
                let path = canonical_path(path)?;
                let text = source(&path)?;
                let name = path
                    .file_name()
                    .and_then(|p| p.to_str())
                    .unwrap_or("program.spool")
                    .to_owned();
                let tape = input.unwrap_or_default();
                let history = optional_usize(args, "history", DEFAULT_HISTORY)?;
                let checkpoints = bool_arg(args, "checkpoints", true)?;
                let owned = session(&text, tape.clone(), history, checkpoints)?;
                (
                    owned,
                    SourceInfo {
                        text,
                        path: Some(path),
                        name,
                    },
                    tape,
                    false,
                    StopKind::Completed,
                )
            }
            (None, Some(path)) => {
                let bytes = read_file(Path::new(path), portable::MAX_RECIPE_BYTES)?;
                let recipe = portable::read_recipe(bytes.as_slice())?;
                let supplied = args
                    .get("sourceFile")
                    .and_then(Json::as_str)
                    .map(canonical_path)
                    .transpose()?;
                let text = supplied.as_deref().map(source).transpose()?;
                let plan =
                    portable::prepare(&recipe, text.clone(), input.clone(), portable::MAX_STEPS)
                        .map_err(|r| format!("recipe {:?}: {}", r.status, r.detail))?;
                let report = portable::verify(&recipe, text, input, portable::MAX_STEPS);
                if report.status != portable::Status::VerifiedMatch {
                    return Err(format!("recipe {:?}: {}", report.status, report.detail));
                }
                let mut owned = session(
                    &plan.source,
                    plan.input.clone(),
                    plan.history,
                    plan.checkpoints,
                )?;
                let stop = owned.with_dependent_mut(|_, s| {
                    for &line in &plan.breakpoints {
                        s.add_breakpoint(line);
                    }
                    s.execute(
                        Action::Continue,
                        Limits {
                            instructions: plan.steps,
                            replay: 0,
                        },
                        || false,
                    )
                });
                let actual = match &stop.kind {
                    StopKind::Halt(_) => Some(Terminal::Halt),
                    StopKind::Trap(e) => Some(Terminal::Trap {
                        line: e.line.to_string(),
                        message: e.message.clone(),
                    }),
                    StopKind::Breakpoint { line } => Some(Terminal::Breakpoint {
                        line: line.to_string(),
                    }),
                    StopKind::InstructionBudget => Some(Terminal::InstructionBudget),
                    _ => None,
                };
                let state = owned.borrow_dependent().state();
                if actual.as_ref() != Some(&recipe.terminal)
                    || state.steps.to_string() != recipe.stop_step
                    || recipe
                        .samples
                        .last()
                        .is_none_or(|s| s.sha256 != portable::fingerprint(state))
                {
                    return Err("recipe reconstruction diverged".into());
                }
                let name = supplied
                    .as_deref()
                    .and_then(Path::file_name)
                    .and_then(|p| p.to_str())
                    .unwrap_or("verified-replay.spool")
                    .to_owned();
                (
                    owned,
                    SourceInfo {
                        text: plan.source,
                        path: supplied,
                        name,
                    },
                    plan.input,
                    true,
                    stop.kind,
                )
            }
            _ => return Err("provide exactly one program or recipe path".into()),
        };
        self.initial_stop = bool_arg(args, "stopOnEntry", true)? || verified;
        self.verified_recipe = verified;
        self.current = Some(owned);
        self.source = Some(info);
        self.input = tape;
        self.last = last;
        self.budget = budget;
        Ok(json!({}))
    }
    fn breakpoints(&mut self, args: &Json) -> Result<Json, String> {
        let source = args.get("source").ok_or("source required")?;
        let legacy;
        let requests = if let Some(value) = args.get("breakpoints") {
            value.as_array().ok_or("invalid breakpoints array")?
        } else {
            legacy = args
                .get("lines")
                .and_then(Json::as_array)
                .map(|lines| {
                    lines
                        .iter()
                        .map(|line| json!({"line":line}))
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            &legacy
        };
        if requests.len() > 1024 {
            return Err("breakpoint limit exceeded".into());
        }
        let matched = self.source()?.matches(source);
        let source_json = self.source()?.json();
        let lines_one = self.lines_one;
        if !matched {
            return Ok(
                json!({"breakpoints":requests.iter().map(|b|json!({"verified":false,"line":b.get("line"),"message":"source does not belong to this session"})).collect::<Vec<_>>()}),
            );
        }
        let lines: Vec<_> = requests
            .iter()
            .map(|b| {
                b.get("line")
                    .and_then(Json::as_u64)
                    .and_then(|n| self.engine_line(n))
            })
            .collect();
        let current = self.current.as_mut().ok_or("no session")?;
        let verified=current.with_dependent_mut(|_,s|{for line in s.breakpoints().iter().copied().collect::<Vec<_>>(){s.remove_breakpoint(line);}lines.into_iter().zip(requests).map(|(line,b)|{
            let ordinary=b.get("condition").is_none()&&b.get("hitCondition").is_none()&&b.get("logMessage").is_none();
            if let Some(line)=line.filter(|_|ordinary){if s.add_breakpoint(line){return json!({"id":line,"verified":true,"source":source_json,"line":if lines_one{line}else{line-1}});}}
            json!({"verified":false,"source":source_json,"line":b.get("line"),"message":"no executable line or unsupported breakpoint option"})
        }).collect::<Vec<_>>()});
        Ok(json!({"breakpoints":verified}))
    }
    fn stack_trace(&mut self, args: &Json) -> Result<Json, String> {
        thread(args)?;
        let start = optional_usize(args, "startFrame", 0)?;
        let levels = optional_usize(args, "levels", 0)?;
        let levels = if levels == 0 { 64 } else { levels.min(64) };
        let s = self.current()?;
        let total = s.state().frames.len();
        let p = s.program();
        let mut rows = Vec::new();
        for depth in (0..total).rev().skip(start).take(levels) {
            let fr = &s.state().frames[depth];
            let function = &p.functions()[fr.function];
            let pc = if depth + 1 < total {
                fr.instruction.saturating_sub(1)
            } else {
                fr.instruction
            };
            let line = function.code.get(pc).map_or(1, |i| i.line);
            rows.push((
                s.frame_handle(depth).ok_or("frame disappeared")?,
                depth,
                format!("{} · pc {}", function.name, fr.instruction),
                fr.function,
                pc,
                line,
            ));
        }
        let source = self.source()?.json();
        let mut stack = Vec::new();
        for (frame, depth, name, function, pc, line) in rows {
            let id = self.insert(Handle::Frame(frame, depth))?;
            stack.push(json!({"id":id,"name":name,"source":source,"line":self.dap_line(line),"column":self.column(),"instructionPointerReference":format!("spoolstep:{function}:{pc}")}));
        }
        Ok(json!({"stackFrames":stack,"totalFrames":total}))
    }
    fn scopes(&mut self, args: &Json) -> Result<Json, String> {
        let (handle, depth) = self.frame(args, "frameId")?;
        let s = self.current()?;
        let frame = s.inspect_frame(handle).ok_or("stale frame")?;
        let state = s.state();
        let base = frame.base();
        let top = state
            .frames
            .get(depth + 1)
            .map_or(state.operands.len(), |f| f.base());
        let descriptors = [
            (
                "Locals",
                Handle::Locals(handle),
                frame.locals.len(),
                false,
                true,
            ),
            (
                "Operand stack",
                Handle::Operands(handle, depth),
                top.saturating_sub(base),
                true,
                false,
            ),
            ("Heap", Handle::Heap, state.heap.len(), true, false),
            (
                "Transcript",
                Handle::Transcript,
                state.transcript.len(),
                true,
                false,
            ),
            ("Input tape", Handle::Input, self.input.len(), true, false),
            ("Execution", Handle::Execution, 8, false, false),
        ];
        let mut scopes = Vec::new();
        for (name, handle, count, indexed, locals) in descriptors {
            let id = self.insert(handle)?;
            let mut scope = json!({"name":name,"variablesReference":id,"expensive":false});
            scope[if indexed {
                "indexedVariables"
            } else {
                "namedVariables"
            }] = json!(count);
            if locals {
                scope["presentationHint"] = json!("locals");
            }
            scopes.push(scope);
        }
        Ok(json!({"scopes":scopes}))
    }
    fn variable(
        &mut self,
        name: String,
        value: Option<Value>,
        evaluate: Option<String>,
    ) -> Result<Json, String> {
        let mut variable = match value {
            None => json!({"name":name,"value":"unset","variablesReference":0}),
            Some(Value::Integer(n)) => {
                json!({"name":name,"value":n.to_string(),"type":"i64","variablesReference":0})
            }
            Some(Value::Reference(id)) => {
                let len = self
                    .current()?
                    .state()
                    .heap
                    .get(id)
                    .ok_or("object unavailable")?
                    .len();
                let handle = self.object_ref(id)?;
                json!({"name":name,"value":format!("@{id} ({len} cells)"),"type":"reference","variablesReference":handle,"indexedVariables":len})
            }
        };
        if let Some(evaluate) = evaluate {
            variable["evaluateName"] = json!(evaluate);
        }
        Ok(variable)
    }
    fn variables(&mut self, args: &Json) -> Result<Json, String> {
        let handle = self.lookup_handle(args, "variablesReference")?;
        let start = optional_usize(args, "start", 0)?;
        let count = optional_usize(args, "count", 0)?;
        let count = if count == 0 { PAGE } else { count.min(PAGE) };
        let named = matches!(handle, Handle::Locals(_) | Handle::Execution);
        if let Some(filter) = args.get("filter").and_then(Json::as_str) {
            if (named && filter == "indexed") || (!named && filter == "named") {
                return Ok(json!({"variables":[]}));
            }
        }
        let s = self.current()?;
        let state = s.state();
        let mut rows: Vec<(String, Option<Value>, Option<String>)> = Vec::new();
        match handle {
            Handle::Locals(handle) => {
                let f = s.inspect_frame(handle).ok_or("stale frame")?;
                let names = &s.program().functions()[f.function].locals;
                for (slot, value) in f.locals.iter().enumerate().skip(start).take(count) {
                    rows.push((names[slot].clone(), *value, Some(names[slot].clone())));
                }
            }
            Handle::Operands(handle, depth) => {
                let f = s.inspect_frame(handle).ok_or("stale frame")?;
                let top = state
                    .frames
                    .get(depth + 1)
                    .map_or(state.operands.len(), |f| f.base());
                let base = f.base();
                for (i, v) in state.operands[base..top]
                    .iter()
                    .enumerate()
                    .skip(start)
                    .take(count)
                {
                    rows.push((format!("[{i}]"), Some(*v), None));
                }
            }
            Handle::Heap => {
                for id in (0..state.heap.len()).skip(start).take(count) {
                    rows.push((
                        format!("@{id}"),
                        Some(Value::Reference(id)),
                        Some(format!("@{id}")),
                    ));
                }
            }
            Handle::Object(id) => {
                let object = state.heap.get(id).ok_or("stale object")?;
                for (i, v) in object.iter().enumerate().skip(start).take(count) {
                    rows.push((format!("[{i}]"), Some(*v), Some(format!("@{id}[{i}]"))));
                }
            }
            Handle::Transcript => {
                for (i, v) in state.transcript.iter().enumerate().skip(start).take(count) {
                    rows.push((format!("[{i}]"), Some(*v), Some(format!("$output[{i}]"))));
                }
            }
            Handle::Input => {
                for (i, n) in self.input.iter().enumerate().skip(start).take(count) {
                    rows.push((format!("[{i}]"), Some(Value::Integer(*n)), None));
                }
            }
            Handle::Execution => {
                let (old, new) = s.history_range();
                let position = state
                    .frames
                    .last()
                    .map(|f| {
                        format!(
                            "{} +{}",
                            s.program().functions()[f.function].name,
                            f.instruction
                        )
                    })
                    .unwrap_or("halted".into());
                let values = [
                    ("step", state.steps.to_string()),
                    ("oldest", old.to_string()),
                    ("newest", new.to_string()),
                    ("input cursor", state.consumed_input.to_string()),
                    ("transcript count", state.transcript.len().to_string()),
                    ("checkpoints", s.checkpoints().count().to_string()),
                    ("position", position),
                    (
                        "result",
                        state
                            .result
                            .map_or_else(|| "unset".into(), |v| v.to_string()),
                    ),
                ];
                return Ok(
                    json!({"variables":values.into_iter().skip(start).take(count).map(|(name,value)|json!({"name":name,"value":value,"variablesReference":0})).collect::<Vec<_>>()}),
                );
            }
            Handle::Frame(..) => return Err("frame IDs are not variable references".into()),
        }
        let mut variables = Vec::new();
        for (name, value, evaluate) in rows {
            variables.push(self.variable(name, value, evaluate)?);
        }
        Ok(json!({"variables":variables}))
    }
    fn evaluate(&mut self, args: &Json) -> Result<Json, String> {
        let expression = required_string(args, "expression")?.trim();
        if expression.len() > 256 {
            return Err("expression exceeds limit".into());
        }
        let frame = if args.get("frameId").is_some() {
            Some(self.frame(args, "frameId")?.0)
        } else {
            self.current()?
                .state()
                .frames
                .len()
                .checked_sub(1)
                .and_then(|depth| self.current().ok()?.frame_handle(depth))
        };
        let s = self.current()?;
        let state = s.state();
        let mut local = None;
        if let Some(f) = frame.and_then(|h| s.inspect_frame(h)) {
            let mut slots = s.program().functions()[f.function]
                .locals
                .iter()
                .enumerate()
                .filter(|(_, n)| n.as_str() == expression);
            local = slots.next().map(|(slot, _)| f.locals[slot]);
            if slots.next().is_some() {
                return Err("ambiguous local name; inspect the numbered slots".into());
            }
        }
        let value = if let Some(v) = local {
            v
        } else if expression == "$result" {
            state.result
        } else if expression == "$step" || expression == "$inputCursor" {
            let value = if expression == "$step" {
                state.steps.to_string()
            } else {
                state.consumed_input.to_string()
            };
            return Ok(json!({"result":value,"type":"counter","variablesReference":0}));
        } else if let Some(text) = expression.strip_prefix('@') {
            if let Some((id, offset)) = text.split_once('[') {
                let id: usize = decimal(id)?;
                let offset: usize =
                    decimal(offset.strip_suffix(']').ok_or("invalid cell expression")?)?;
                Some(
                    *state
                        .heap
                        .get(id)
                        .and_then(|o| o.get(offset))
                        .ok_or("unknown object or cell")?,
                )
            } else {
                let id: usize = decimal(text)?;
                state.heap.get(id).ok_or("unknown object")?;
                Some(Value::Reference(id))
            }
        } else if let Some(index) = expression
            .strip_prefix("$output[")
            .and_then(|v| v.strip_suffix(']'))
        {
            let index: usize = decimal(index)?;
            Some(
                *state
                    .transcript
                    .get(index)
                    .ok_or("unknown transcript index")?,
            )
        } else {
            return Err("supported expressions are local names, @object, @object[index], $result, $step, $inputCursor and $output[index]".into());
        };
        let mut value = self.variable(expression.to_owned(), value, None)?;
        let result = value
            .as_object_mut()
            .and_then(|o| o.remove("value"))
            .unwrap_or(json!("unset"));
        value["result"] = result;
        value.as_object_mut().unwrap().remove("name");
        Ok(value)
    }
    fn data_info(&self, args: &Json) -> Result<Json, String> {
        let name = required_string(args, "name")?;
        if args.get("asAddress").and_then(Json::as_bool) == Some(true)
            || args.get("bytes").is_some()
        {
            return Ok(json!({"dataId":null,"description":"raw addresses are unsupported"}));
        }
        let handle = if args
            .get("variablesReference")
            .is_some_and(|v| v.as_u64() != Some(0))
        {
            Some(self.lookup_handle(args, "variablesReference")?)
        } else if args.get("frameId").is_some() {
            Some(Handle::Locals(self.frame(args, "frameId")?.0))
        } else {
            None
        };
        let s = self.current()?;
        let data = match handle {
            Some(Handle::Locals(h)) => {
                let f = s.inspect_frame(h).ok_or("stale frame")?;
                let mut slots = s.program().functions()[f.function]
                    .locals
                    .iter()
                    .enumerate()
                    .filter(|(_, n)| n.as_str() == name);
                let slot = slots.next().map(|(i, _)| i);
                if slots.next().is_some() {
                    None
                } else {
                    slot.map(|slot| format!("local:{}:{slot}", f.function))
                }
            }
            Some(Handle::Object(id)) => {
                let index = name
                    .strip_prefix('[')
                    .and_then(|v| v.strip_suffix(']'))
                    .unwrap_or(name);
                decimal::<usize>(index)
                    .ok()
                    .filter(|i| s.state().heap.get(id).is_some_and(|o| *i < o.len()))
                    .map(|i| format!("cell:{id}:{i}"))
            }
            _ => None,
        };
        Ok(
            json!({"dataId":data,"description":if data.is_some(){"Stop on a value-changing store"}else{"Select a local slot or heap cell"},"accessTypes":["write"],"canPersist":false}),
        )
    }
    fn data_breakpoints(&mut self, args: &Json) -> Result<Json, String> {
        let requests = args
            .get("breakpoints")
            .and_then(Json::as_array)
            .ok_or("data breakpoints array required")?;
        if requests.len() > 32 {
            return Err("data breakpoint limit exceeded".into());
        }
        let cell = self.current.as_mut().ok_or("no session")?;
        let results = cell.with_dependent_mut(|_, s| {
            for target in s.watches().iter().copied().collect::<Vec<_>>() {
                s.remove_watch(target);
            }
            requests
                .iter()
                .map(|arg| {
                    let parsed = arg.get("dataId").and_then(Json::as_str).and_then(|id| {
                        let mut fields = id.split(':');
                        let kind = fields.next()?;
                        let a = decimal::<usize>(fields.next()?).ok()?;
                        let b = decimal::<usize>(fields.next()?).ok()?;
                        if fields.next().is_some() {
                            return None;
                        }
                        match kind {
                            "local" => Some(Location::Local {
                                function: a,
                                slot: b,
                            }),
                            "cell" => Some(Location::Cell {
                                object: a,
                                offset: b,
                            }),
                            _ => None,
                        }
                    });
                    let ordinary = arg
                        .get("accessType")
                        .and_then(Json::as_str)
                        .is_none_or(|x| x == "write")
                        && arg.get("condition").is_none()
                        && arg.get("hitCondition").is_none();
                    if let Some(target) = parsed.filter(|_| ordinary) {
                        if s.add_watch(target).is_ok() {
                            return json!({"verified":true,"message":"value-changing stores"});
                        }
                    }
                    json!({"verified":false,"message":"unsupported or invalid data breakpoint"})
                })
                .collect::<Vec<_>>()
        });
        Ok(json!({"breakpoints":results}))
    }
    fn state(&self) -> Result<Json, String> {
        let s = self.current()?;
        let state = s.state();
        let (old, new) = s.history_range();
        let position=state.frames.last().zip(s.next_instruction()).map(|(f,i)|json!({"function":s.program().functions()[f.function].name,"pc":f.instruction,"line":i.line,"operation":format!("{:?}",i.operation)}));
        let last_store = s.last_store_position().map(|event| {
            json!({
                "location": format!("{:?}", event.change.location),
                "before": event.change.before.map(|v|v.to_string()),
                "after": event.change.after.to_string(),
                "function": s.program().functions()[event.function].name,
                "pc": event.pc,
                "line": event.instruction.line,
                "step": event.step.to_string()
            })
        });
        Ok(
            json!({"step":state.steps.to_string(),"session":s.stop_id().session.get().to_string(),"revision":s.stop_id().revision.to_string(),"oldest":old.to_string(),"newest":new.to_string(),"checkpoints":s.checkpoints().map(|(step,bytes)|json!({"step":step.to_string(),"bytes":bytes})).collect::<Vec<_>>(),"position":position,"result":state.result.map(|v|v.to_string()),"transcript_count":state.transcript.len(),"consumed_input":state.consumed_input,"fingerprint":portable::fingerprint(state),"stop":kind_name(&self.last),"last_store":last_store}),
        )
    }
    fn begin(&mut self, name: &str, args: &Json) -> Result<Json, String> {
        if !self.configured {
            return Err("configurationDone required".into());
        }
        if name != "spoolstep/seek" {
            thread(args)?;
        }
        if args.get("targetId").is_some() {
            return Err("step targets unsupported".into());
        }
        let granularity = args
            .get("granularity")
            .and_then(Json::as_str)
            .unwrap_or("line");
        if !matches!(granularity, "line" | "statement" | "instruction") {
            return Err("unsupported stepping granularity".into());
        }
        let s = self.current()?;
        let depth = s.state().frames.len();
        let transcript_before = s.state().transcript.len();
        let limits = Limits {
            instructions: self.budget,
            replay: DEFAULT_REPLAY_BUDGET,
        };
        let (work, forward) = match name {
            "continue" => (Work::Shared(s.begin(Action::Continue, limits)), true),
            "reverseContinue" => (
                Work::Shared(s.begin(Action::ReverseContinue, limits)),
                false,
            ),
            "spoolstep/seek" => (
                Work::Shared(s.begin(
                    Action::Seek(decimal(required_string(args, "step")?)?),
                    limits,
                )),
                false,
            ),
            "next" | "stepIn" | "stepBack" if granularity == "instruction" => {
                let action = if name == "stepBack" {
                    Action::Back
                } else {
                    Action::Step
                };
                (
                    Work::Shared(s.begin(
                        action,
                        Limits {
                            instructions: 1,
                            replay: DEFAULT_REPLAY_BUDGET,
                        },
                    )),
                    name != "stepBack",
                )
            }
            "next" | "stepIn" | "stepOut" | "stepBack" => {
                let mode = match name {
                    "next" => SourceStep::Next,
                    "stepIn" => SourceStep::In,
                    "stepOut" => SourceStep::Out,
                    _ => SourceStep::Back,
                };
                (
                    Work::Source(SourceJob {
                        mode,
                        depth,
                        skip_current: s.continues_source_line(),
                        remaining: limits,
                    }),
                    name != "stepBack",
                )
            }
            _ => return Err("unknown execution request".into()),
        };
        self.clear_handles();
        self.running = Some(Job {
            work,
            cancel: false,
            forward,
            transcript_before,
        });
        Ok(if name == "continue" {
            json!({"allThreadsContinued":true})
        } else {
            json!({})
        })
    }
    fn poll(&mut self, out: &mut Output<impl Write>) -> io::Result<()> {
        let mut job = self.running.take().expect("running command");
        let Some(cell) = &mut self.current else {
            return Err(io::Error::other("session disappeared"));
        };
        let result = cell.with_dependent_mut(|_, s| match &mut job.work {
            Work::Shared(command) => match s.poll(command, SLICE, || job.cancel, |_| {}) {
                Progress::Pending(_) => None,
                Progress::Stopped(stop) => Some(stop),
            },
            Work::Source(source) => poll_source(s, source, job.cancel),
        });
        if let Some(stop) = result {
            self.last = stop.kind;
            let s = self.current().map_err(io::Error::other)?;
            if job.forward && s.state().transcript.len() > job.transcript_before {
                use std::fmt::Write as _;
                let mut output = String::new();
                for value in &s.state().transcript[job.transcript_before..] {
                    writeln!(output, "{value}").map_err(io::Error::other)?;
                }
                out.event("output", json!({"category":"stdout","output":output}))?;
            }
            self.stopped(out, false)?;
        } else {
            self.running = Some(job);
        }
        Ok(())
    }
    fn stopped(&self, out: &mut Output<impl Write>, entry: bool) -> io::Result<()> {
        let s = self.current().map_err(io::Error::other)?;
        let (reason, message) = if entry {
            (
                "entry",
                if self.verified_recipe {
                    "Verified replay position".into()
                } else {
                    "Entry".into()
                },
            )
        } else {
            match &self.last {
                StopKind::Halt(value) => ("pause", format!("Halted, result {value} (reversible)")),
                StopKind::Trap(error) => ("exception", format!("Trap {error}")),
                StopKind::Breakpoint { line } => {
                    ("breakpoint", format!("Breakpoint at line {line}"))
                }
                StopKind::Watch { change, reverse } => (
                    "data breakpoint",
                    format!(
                        "{} value-changing store {:?}",
                        if *reverse { "Reverse" } else { "Forward" },
                        change.location
                    ),
                ),
                StopKind::Completed => ("step", "Step completed".into()),
                StopKind::Cancelled => ("pause", "Paused, committed prefix retained".into()),
                other => ("pause", kind_name(other).replace('_', " ")),
            }
        };
        let mut body = json!({"reason":reason,"description":format!("{message} · step {}",s.state().steps),"threadId":THREAD,"allThreadsStopped":true});
        if let StopKind::Breakpoint { line } = &self.last {
            body["hitBreakpointIds"] = json!([line]);
        }
        out.event("stopped", body)
    }
    fn query(&mut self, command: &str, args: &Json) -> Result<Json, String> {
        match command {
            "initialize" => self.initialize(args),
            "launch" => self.launch(args),
            "setBreakpoints" => self.breakpoints(args),
            "setExceptionBreakpoints" => Ok(json!({"breakpoints":[]})),
            "threads" => {
                self.current()?;
                Ok(json!({"threads":[{"id":THREAD,"name":"Spoolstep VM"}]}))
            }
            "stackTrace" => self.stack_trace(args),
            "scopes" => self.scopes(args),
            "variables" => self.variables(args),
            "evaluate" => self.evaluate(args),
            "dataBreakpointInfo" => self.data_info(args),
            "setDataBreakpoints" => self.data_breakpoints(args),
            "source" => {
                let source = self.source()?;
                let reference = args
                    .get("sourceReference")
                    .and_then(Json::as_u64)
                    .unwrap_or(0);
                if (reference == 1 && source.path.is_none())
                    || args.get("source").is_some_and(|s| source.matches(s))
                {
                    Ok(json!({"content":source.text,"mimeType":"text/x-spoolstep"}))
                } else {
                    Err("unknown source reference".into())
                }
            }
            "exceptionInfo" => {
                thread(args)?;
                if let StopKind::Trap(e) = &self.last {
                    Ok(
                        json!({"exceptionId":"spoolstep-trap","description":e.to_string(),"breakMode":"always"}),
                    )
                } else {
                    Err("session is not stopped at a trap".into())
                }
            }
            "spoolstep/state" => self.state(),
            _ => Err("unsupported request".into()),
        }
    }
    fn handle(&mut self, req: Request, out: &mut Output<impl Write>) -> io::Result<bool> {
        let command = req.command.as_str();
        let args = &req.arguments;
        if command == "disconnect" {
            out.response(&req, Ok(json!({})))?;
            out.event("terminated", json!({}))?;
            return Ok(false);
        }
        if command == "pause" {
            let result = thread(args).and_then(|_| {
                let job = self.running.as_mut().ok_or("session is already stopped")?;
                job.cancel = true;
                Ok(json!({}))
            });
            out.response(&req, result)?;
            return Ok(true);
        }
        if self.running.is_some() && command != "threads" {
            out.response(
                &req,
                Err("execution is running; pause before inspection or configuration".into()),
            )?;
            return Ok(true);
        }
        match command {
            "configurationDone" => {
                if self.configured || self.current.is_none() {
                    out.response(&req, Err("configurationDone requires a launch".into()))?;
                } else {
                    self.configured = true;
                    out.response(&req, Ok(json!({})))?;
                    if self.initial_stop {
                        self.stopped(out, !self.verified_recipe)?;
                    } else {
                        self.begin("continue", &json!({"threadId":THREAD}))
                            .map_err(io::Error::other)?;
                        out.event(
                            "continued",
                            json!({"threadId":THREAD,"allThreadsContinued":true}),
                        )?;
                    }
                }
            }
            "next" | "stepIn" | "stepOut" | "stepBack" | "continue" | "reverseContinue"
            | "spoolstep/seek" => {
                let result = self.begin(command, args);
                let started = result.is_ok();
                out.response(&req, result)?;
                if started {
                    out.event(
                        "continued",
                        json!({"threadId":THREAD,"allThreadsContinued":true}),
                    )?;
                }
            }
            _ => {
                let result = self.query(command, args);
                let launched = command == "launch" && result.is_ok();
                out.response(&req, result)?;
                if launched {
                    out.event("initialized", json!({}))?;
                }
            }
        }
        Ok(true)
    }
}
fn kind_name(kind: &StopKind) -> &'static str {
    match kind {
        StopKind::Completed => "completed",
        StopKind::Halt(_) => "halt",
        StopKind::Trap(_) => "trap",
        StopKind::Breakpoint { .. } => "breakpoint",
        StopKind::Watch { .. } => "watch",
        StopKind::InstructionBudget => "instruction_budget",
        StopKind::ReplayBudget(_) => "replay_budget",
        StopKind::Cancelled => "cancelled",
        StopKind::HistoryExhausted => "history_exhausted",
        StopKind::Evicted(_) => "evicted",
        StopKind::Unsupported(_) => "unsupported",
        StopKind::ReplayFailed(_) => "replay_failed",
        StopKind::NoStops => "no_stops",
    }
}
fn poll_source(s: &mut Session<'_>, job: &mut SourceJob, cancel: bool) -> Option<Stop> {
    let action = if matches!(job.mode, SourceStep::Back) {
        Action::Back
    } else {
        Action::Step
    };
    if cancel {
        return Some(s.execute(
            action,
            Limits {
                instructions: 0,
                replay: job.remaining.replay,
            },
            || true,
        ));
    }
    for _ in 0..SLICE {
        let mut stop = s.execute(
            action,
            Limits {
                instructions: 1,
                replay: job.remaining.replay,
            },
            || false,
        );
        job.remaining.instructions = job.remaining.instructions.saturating_sub(stop.moved);
        job.remaining.replay = job.remaining.replay.saturating_sub(stop.replayed);
        if stop.kind != StopKind::Completed {
            return Some(stop);
        }
        let depth = s.state().frames.len();
        let visit = !s.continues_source_line();
        let done = match job.mode {
            SourceStep::In => visit || depth != job.depth,
            SourceStep::Next => visit && depth <= job.depth,
            SourceStep::Out => depth < job.depth,
            SourceStep::Back => {
                if visit {
                    if job.skip_current {
                        job.skip_current = false;
                        false
                    } else {
                        true
                    }
                } else {
                    false
                }
            }
        };
        if done {
            return Some(stop);
        }
        if job.remaining.instructions == 0 {
            stop.kind = StopKind::InstructionBudget;
            return Some(stop);
        }
    }
    None
}
enum Input {
    Request(Request),
    End,
    Error(String),
}
fn reader(sender: mpsc::SyncSender<Input>) {
    let stdin = io::stdin();
    let mut reader = BufReader::new(stdin.lock());
    loop {
        let message = match read_request(&mut reader) {
            Ok(Some(request)) => Input::Request(request),
            Ok(None) => Input::End,
            Err(error) => Input::Error(error),
        };
        let end = !matches!(message, Input::Request(_));
        if sender.send(message).is_err() || end {
            return;
        }
    }
}
fn next_input(receiver: &Receiver<Input>, running: bool) -> Option<Input> {
    if running {
        match receiver.try_recv() {
            Ok(req) => Some(req),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Input::End),
        }
    } else {
        Some(receiver.recv().unwrap_or(Input::End))
    }
}
fn run() -> io::Result<()> {
    let (send, receive) = mpsc::sync_channel(32);
    std::thread::spawn(move || reader(send));
    let mut adapter = Adapter::default();
    let stdout = io::stdout();
    let mut out = Output {
        writer: stdout.lock(),
        seq: 0,
    };
    loop {
        if let Some(input) = next_input(&receive, adapter.running.is_some()) {
            match input {
                Input::Request(req) => {
                    if !adapter.handle(req, &mut out)? {
                        break;
                    }
                }
                Input::End => break,
                Input::Error(error) => return Err(io::Error::other(error)),
            }
        } else {
            adapter.poll(&mut out)?;
            std::thread::yield_now();
        }
    }
    Ok(())
}
fn main() -> std::process::ExitCode {
    match run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("spoolstep-dap: {e}");
            std::process::ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn frames_are_bounded() {
        let body = br#"{"seq":1,"type":"request","command":"initialize","arguments":{}}"#;
        let mut bytes = format!("Content-Length: {}\r\n\r\n", body.len()).into_bytes();
        bytes.extend(body);
        assert_eq!(
            read_request(&mut bytes.as_slice())
                .unwrap()
                .unwrap()
                .command,
            "initialize"
        );
        for input in [
            b"Content-Length: 99999999\r\n\r\n".as_slice(),
            b"Content-Length: 2\r\nContent-Length: 2\r\n\r\n{}",
            b"Content-Length: 3\r\n\r\n{}",
        ] {
            let mut input = input;
            assert!(read_request(&mut input).is_err());
        }
    }
}
