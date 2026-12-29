use spoolstep::{
    Change, Location, MAX_ARRAY, MAX_OBJECTS, MAX_SOURCE, Machine, Program, Step, Value, compile,
};
use std::collections::BTreeSet;
use std::env;
use std::fs::File;
use std::io::{self, BufRead, IsTerminal, Read, Write};
use std::path::Path;
use std::process::ExitCode;

const DEFAULT_STEPS: usize = 100_000;
const DEFAULT_HISTORY: usize = 4096;
const MAX_REPLAY: u64 = 32_768;
const MAX_WATCHES: usize = 32;
const MAX_COMMAND: usize = 1024;

const USAGE: &str = "spoolstep <run|debug|compile> SOURCE [--input N,N,...] [--steps N] [--checkpoints]\n\
Use --checkpoints with debug for bounded historical replay.\n\
Use --help for debugger help and --version for the package version.";
const HELP: &str = "\
step [N]              Execute N instructions, default 1
back [N]              Restore N previous states, default 1
continue [N]          Resume until a breakpoint, watch, halt, or instruction limit
reverse-continue [N]  Rewind to a previous breakpoint visit or watched change
seek STEP             Move to an accessible absolute instruction position
history               Show seek range and logical history bytes
checkpoints           List retained checkpoint steps and sizes
watch TARGET          Watch FUNCTION:SLOT or @OBJECT:OFFSET for changes
unwatch TARGET        Remove a watch
watches               Show watched locations
break LINE            Pause before executing a source line
delete LINE           Remove a breakpoint
breaks                Show the active breakpoints
state                 Inspect frames and local slots
stack                 Inspect operands, oldest first
heap [ID]             List objects or inspect one object
io                    Show the input cursor, transcript, and result
source [LINE]         Show one source line
list                  Disassemble the compiled program
help                  Show debugger commands
quit                  Leave the debugger";

fn main() -> ExitCode {
    match entry() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("spoolstep: {error}");
            ExitCode::FAILURE
        }
    }
}

fn entry() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    let Some(command) = args.first().and_then(|arg| arg.to_str()) else {
        return Err(USAGE.into());
    };
    if command == "--help" {
        println!("{USAGE}\n\n{HELP}");
        return Ok(());
    }
    if command == "--version" {
        println!("spoolstep {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    if !matches!(command, "run" | "debug" | "compile") || args.len() < 2 {
        return Err(USAGE.into());
    }
    let path = Path::new(&args[1]);
    if !path.metadata()?.is_file() {
        return Err("source must be a regular file".into());
    }
    let mut input = None;
    let mut steps = None;
    let mut checkpoints = false;
    let mut options = args[2..].iter();
    while let Some(option) = options.next() {
        let key = option.to_str().ok_or("option name must be UTF-8")?;
        if command == "debug" && key == "--checkpoints" {
            if checkpoints {
                return Err("repeated option '--checkpoints'".into());
            }
            checkpoints = true;
            continue;
        }
        let value = options
            .next()
            .and_then(|arg| arg.to_str())
            .ok_or("option requires a value")?;
        match (command, key) {
            ("run" | "debug", "--input") if input.is_none() => input = Some(input_tape(value)?),
            ("run" | "debug", "--steps") if steps.is_none() => {
                steps = Some(positive(value, 1_000_000)?)
            }
            _ => return Err(format!("unknown or repeated option '{key}'").into()),
        }
    }
    let mut source = String::new();
    File::open(path)?
        .take((MAX_SOURCE + 1) as u64)
        .read_to_string(&mut source)?;
    let program = compile(&source)?;
    let stdout = io::stdout();
    let mut out = stdout.lock();
    if command == "compile" {
        disassemble(&program, &mut out)?;
        return Ok(());
    }

    let mut vm = Machine::new(
        &program,
        input.unwrap_or_default(),
        if command == "debug" {
            DEFAULT_HISTORY
        } else {
            0
        },
    )?;
    let budget = steps.unwrap_or(DEFAULT_STEPS);
    if command == "run" {
        for _ in 0..budget {
            if let Step::Finished(value) = vm.step()? {
                for value in &vm.state().transcript {
                    writeln!(out, "{value}")?;
                }
                writeln!(out, "Result {value}")?;
                return Ok(());
            }
        }
        return Err(format!("program still running after {budget} instructions").into());
    }

    if checkpoints {
        vm.enable_checkpoints()?;
    }
    let stdin = io::stdin();
    Debugger {
        machine: vm,
        program: &program,
        source: &source,
        breakpoints: BTreeSet::new(),
        watches: BTreeSet::new(),
        resume_visit: false,
        budget,
    }
    .session(stdin.lock(), &mut out, stdin.is_terminal())?;
    Ok(())
}

fn input_tape(text: &str) -> Result<Vec<i64>, &'static str> {
    if text.len() > 90_112 {
        return Err("input tape is too large");
    }
    if text.is_empty() {
        return Ok(Vec::new());
    }
    text.split(',')
        .take(4097)
        .map(|item| {
            item.trim()
                .parse()
                .map_err(|_| "input requires comma-separated i64 integers")
        })
        .collect()
}

fn positive(text: &str, max: usize) -> Result<usize, &'static str> {
    text.parse()
        .ok()
        .filter(|value| (1..=max).contains(value))
        .ok_or("expected a positive integer within the limit")
}

fn disassemble(program: &Program, out: &mut impl Write) -> io::Result<()> {
    for function in program.functions() {
        writeln!(
            out,
            "{} / {} parameters / {} slots",
            function.name,
            function.arity,
            function.locals.len()
        )?;
        for (index, instruction) in function.code.iter().enumerate() {
            writeln!(
                out,
                "  {index:04}   line {:3}   {:?}",
                instruction.line, instruction.operation
            )?;
        }
    }
    Ok(())
}

struct Debugger<'a> {
    machine: Machine<'a>,
    program: &'a Program,
    source: &'a str,
    breakpoints: BTreeSet<usize>,
    watches: BTreeSet<Location>,
    resume_visit: bool,
    budget: usize,
}

impl Debugger<'_> {
    fn session(
        &mut self,
        mut input: impl BufRead,
        out: &mut impl Write,
        interactive: bool,
    ) -> io::Result<()> {
        if interactive {
            writeln!(out, "Spoolstep. Enter help for commands.")?;
        }
        self.location(out)?;
        loop {
            if interactive {
                write!(out, "spoolstep> ")?;
                out.flush()?;
            }
            let mut bytes = Vec::new();
            let count = (&mut input)
                .take(MAX_COMMAND as u64 + 1)
                .read_until(b'\n', &mut bytes)?;
            if count == 0 {
                return Ok(());
            }
            if count > MAX_COMMAND {
                writeln!(out, "Command exceeds {MAX_COMMAND} bytes.")?;
                return Ok(());
            }
            let Ok(command) = String::from_utf8(bytes) else {
                writeln!(out, "Command must be UTF-8.")?;
                continue;
            };
            if !self.command(&command, out)? {
                return Ok(());
            }
        }
    }

    fn command(&mut self, text: &str, out: &mut impl Write) -> io::Result<bool> {
        let mut fields = text.split_whitespace();
        let Some(command) = fields.next() else {
            return Ok(true);
        };
        let argument = fields.next();
        if fields.next().is_some() {
            writeln!(out, "Enter one argument at most.")?;
            return Ok(true);
        }
        match command {
            "quit" if argument.is_none() => return Ok(false),
            "help" if argument.is_none() => writeln!(out, "{HELP}")?,
            "step" | "back" | "continue" => {
                let fallback = if command == "continue" {
                    self.budget
                } else {
                    1
                };
                let limit = if command == "back" {
                    DEFAULT_HISTORY
                } else {
                    self.budget
                };
                let count = argument.map_or(Ok(fallback), |value| positive(value, limit));
                match count {
                    Ok(count) if command == "back" => {
                        self.rewind(count, false, out)?;
                    }
                    Ok(count) => self.advance(count, command == "continue", out)?,
                    Err(error) => writeln!(out, "{error}.")?,
                }
            }
            "reverse-continue" => {
                let history =
                    (self.machine.state().steps - self.machine.history_range().0) as usize;
                match argument.map_or(Ok(history), |value| positive(value, usize::MAX)) {
                    Ok(limit) => self.rewind(limit, true, out)?,
                    Err(error) => writeln!(out, "{error}.")?,
                }
            }
            "seek" => {
                let Some(target) = argument.and_then(|n| n.parse::<u64>().ok()) else {
                    writeln!(out, "Expected a nonnegative absolute step.")?;
                    return Ok(true);
                };
                let before = self.machine.state().steps;
                match self.machine.seek(target) {
                    Ok(replayed) => {
                        if target != before {
                            self.resume_visit = false;
                        }
                        writeln!(out, "Seek {target} | replayed {replayed}")?;
                        self.location(out)?;
                    }
                    Err(error) => writeln!(out, "Seek failed: {error}")?,
                }
            }
            "history" if argument.is_none() => {
                let h = self.machine.history_info();
                writeln!(
                    out,
                    "Step {} | range {}..={} | undo {} ({} bytes) | checkpoints {} ({} bytes)",
                    self.machine.state().steps,
                    h.oldest,
                    h.newest,
                    self.machine.history_len(),
                    h.undo_bytes,
                    h.checkpoints,
                    h.checkpoint_bytes
                )?;
            }
            "checkpoints" if argument.is_none() => {
                if self.machine.checkpoints().next().is_none() {
                    writeln!(out, "Checkpoints disabled. Start debug with --checkpoints.")?;
                }
                for (step, bytes) in self.machine.checkpoints() {
                    writeln!(out, "Checkpoint {step} | {bytes} bytes")?;
                }
            }
            "watch" | "unwatch" => self.set_watch(command, argument, out)?,
            "watches" if argument.is_none() => {
                writeln!(out, "Watches {} of {MAX_WATCHES}", self.watches.len())?;
                for &location in &self.watches {
                    writeln!(out, "  {}", self.watch_name(location))?;
                }
            }
            "break" | "delete" => self.set_breakpoint(command, argument, out)?,
            "breaks" if argument.is_none() => writeln!(out, "Breakpoints {:?}", self.breakpoints)?,
            "state" if argument.is_none() => self.frames(out)?,
            "stack" if argument.is_none() => {
                show_values("Operands", &self.machine.state().operands, out)?
            }
            "heap" => self.heap(argument, out)?,
            "io" if argument.is_none() => {
                let state = self.machine.state();
                writeln!(out, "Consumed input: {}", state.consumed_input)?;
                show_values("Transcript", &state.transcript, out)?;
                if let Some(value) = state.result {
                    writeln!(out, "Result {value}")?;
                }
            }
            "source" => self.source_line(argument, out)?,
            "list" if argument.is_none() => disassemble(self.program, out)?,
            _ => writeln!(out, "Unknown command or argument. Enter help for commands.")?,
        }
        Ok(true)
    }

    fn advance(
        &mut self,
        limit: usize,
        check_breakpoints: bool,
        out: &mut impl Write,
    ) -> io::Result<()> {
        let mut bypass = std::mem::take(&mut self.resume_visit) && check_breakpoints;
        for _ in 0..limit {
            if check_breakpoints && !bypass && self.stop_at_breakpoint(out)? {
                return Ok(());
            }
            match self.machine.step() {
                Ok(Step::Advanced) => {
                    bypass = bypass && self.machine.continues_source_line();
                    if check_breakpoints {
                        if let Some(change) = self.watched_change() {
                            self.resume_visit = bypass;
                            return self.report_watch(change, false, out);
                        }
                    }
                }
                Ok(Step::Finished(_)) => return self.location(out),
                Err(error) => {
                    // A trap leaves us in the same visit, even on a retry.
                    self.resume_visit = bypass;
                    writeln!(out, "Trap at {error}")?;
                    return self.location(out);
                }
            }
        }
        if check_breakpoints {
            self.resume_visit = bypass;
            writeln!(out, "Instruction limit reached.")?;
        }
        self.location(out)
    }

    fn rewind(&mut self, limit: usize, search: bool, out: &mut impl Write) -> io::Result<()> {
        if search && self.breakpoints.is_empty() && self.watches.is_empty() {
            return writeln!(out, "No active breakpoints. Use 'break LINE' to add one.");
        }
        let mut skip_current = self.machine.continues_source_line();
        let mut actual = 0;
        let mut allowance = MAX_REPLAY;
        while actual < limit {
            if self.machine.history_len() == 0 {
                match self.machine.refill_history(allowance) {
                    Ok(0) => break,
                    Ok(n) => {
                        allowance -= n;
                        writeln!(out, "Replayed {n} instructions to refill undo.")?;
                    }
                    Err(error) => return writeln!(out, "Reverse stopped: {error}"),
                }
            }
            let change = if search { self.watched_change() } else { None };
            self.machine.reverse();
            actual += 1;
            self.resume_visit = false;
            if let Some(change) = change {
                return self.report_watch(change, true, out);
            }
            if !search || self.machine.continues_source_line() {
                continue;
            }
            if !skip_current && self.stop_at_breakpoint(out)? {
                return Ok(());
            }
            skip_current = false;
        }
        if !search {
            writeln!(out, "Reversed {actual} of {limit} instructions.")?;
        } else if self.machine.state().steps == self.machine.history_range().0 {
            writeln!(out, "History exhausted.")?;
        } else {
            writeln!(out, "Reverse search limit reached.")?;
        }
        self.location(out)
    }

    fn watch_location(&self, target: &str) -> Option<Location> {
        let (name, index) = target.split_once(':')?;
        let index = index.parse::<usize>().ok()?;
        if let Some(id) = name.strip_prefix('@') {
            let object = id.parse::<usize>().ok()?;
            return (object < MAX_OBJECTS && index < MAX_ARRAY).then_some(Location::Cell {
                object,
                offset: index,
            });
        }
        let function = self
            .program
            .functions()
            .iter()
            .position(|f| f.name == name)?;
        self.program.functions()[function].locals.get(index)?;
        Some(Location::Local {
            function,
            slot: index,
        })
    }

    fn watch_name(&self, location: Location) -> String {
        match location {
            Location::Local { function, slot } => {
                let f = &self.program.functions()[function];
                format!("{}:{slot} ({})", f.name, f.locals[slot])
            }
            Location::Cell { object, offset } => format!("@{object}:{offset}"),
        }
    }

    fn set_watch(
        &mut self,
        command: &str,
        target: Option<&str>,
        out: &mut impl Write,
    ) -> io::Result<()> {
        let Some(location) = target.and_then(|name| self.watch_location(name)) else {
            return writeln!(
                out,
                "Expected FUNCTION:SLOT or @OBJECT:OFFSET within limits."
            );
        };
        let name = self.watch_name(location);
        if command == "unwatch" {
            return if self.watches.remove(&location) {
                writeln!(out, "Removed watch {name}.")
            } else {
                writeln!(out, "No watch for {name}.")
            };
        }
        if self.watches.contains(&location) {
            return writeln!(out, "Already watching {name}.");
        }
        if self.watches.len() >= MAX_WATCHES {
            return writeln!(out, "Watch limit reached ({MAX_WATCHES}).");
        }
        self.watches.insert(location);
        writeln!(out, "Watching {name}.")
    }

    fn watched_change(&self) -> Option<Change> {
        if self.watches.is_empty() {
            return None;
        }
        self.machine
            .last_change()
            .filter(|change| self.watches.contains(&change.location))
    }

    fn report_watch(&self, change: Change, reverse: bool, out: &mut impl Write) -> io::Result<()> {
        let name = self.watch_name(change.location);
        let before = change
            .before
            .map_or_else(|| "unset".into(), |v| v.to_string());
        if reverse {
            writeln!(out, "Reverse watch {name} | {} -> {before}", change.after)?;
        } else {
            writeln!(out, "Watch {name} | {before} -> {}", change.after)?;
        }
        self.location(out)
    }

    fn stop_at_breakpoint(&mut self, out: &mut impl Write) -> io::Result<bool> {
        let Some(instruction) = self.machine.next_instruction() else {
            return Ok(false);
        };
        if !self.breakpoints.contains(&instruction.line) {
            return Ok(false);
        }
        self.resume_visit = true;
        writeln!(out, "Breakpoint at line {}.", instruction.line)?;
        self.location(out)?;
        Ok(true)
    }

    fn location(&self, out: &mut impl Write) -> io::Result<()> {
        let state = self.machine.state();
        if let Some(result) = state.result {
            writeln!(
                out,
                "Step {} | halted | result {} | undo {}",
                state.steps,
                result,
                self.machine.history_len()
            )
        } else {
            let Some(frame) = state.frames.last() else {
                return Ok(());
            };
            let Some(instruction) = self.machine.next_instruction() else {
                return Ok(());
            };
            writeln!(
                out,
                "Step {} | {} +{} | line {} | {:?} | undo {}",
                state.steps,
                self.program.functions()[frame.function].name,
                frame.instruction,
                instruction.line,
                instruction.operation,
                self.machine.history_len()
            )
        }
    }

    fn frames(&self, out: &mut impl Write) -> io::Result<()> {
        self.location(out)?;
        for (depth, frame) in self.machine.state().frames.iter().enumerate().rev() {
            let function = &self.program.functions()[frame.function];
            writeln!(
                out,
                "Frame {depth} {} +{}",
                function.name, frame.instruction
            )?;
            for (slot, value) in frame.locals.iter().enumerate() {
                if let Some(value) = value {
                    writeln!(out, "  {slot} {} = {value}", function.locals[slot])?;
                }
            }
        }
        Ok(())
    }

    fn heap(&self, argument: Option<&str>, out: &mut impl Write) -> io::Result<()> {
        let heap = &self.machine.state().heap;
        if let Some(argument) = argument {
            match argument
                .trim_start_matches('@')
                .parse::<usize>()
                .ok()
                .and_then(|index| heap.get(index))
            {
                Some(values) => show_values("Cells", values, out),
                None => writeln!(out, "Unknown heap object."),
            }
        } else {
            writeln!(out, "{} heap objects", heap.len())?;
            for (index, object) in heap.iter().enumerate() {
                writeln!(out, "  @{index} ({} cells)", object.len())?;
            }
            Ok(())
        }
    }

    fn set_breakpoint(
        &mut self,
        command: &str,
        argument: Option<&str>,
        out: &mut impl Write,
    ) -> io::Result<()> {
        let line = argument.and_then(|value| value.parse::<usize>().ok());
        match line {
            Some(line) if command == "delete" && self.breakpoints.remove(&line) => {
                writeln!(out, "Removed breakpoint at line {line}.")
            }
            Some(line)
                if command == "break"
                    && self
                        .program
                        .functions()
                        .iter()
                        .any(|f| f.code.iter().any(|instruction| instruction.line == line)) =>
            {
                self.breakpoints.insert(line);
                writeln!(out, "Breakpoint set at line {line}.")
            }
            _ => writeln!(out, "No matching executable source line or breakpoint."),
        }
    }

    fn source_line(&self, argument: Option<&str>, out: &mut impl Write) -> io::Result<()> {
        let line = match argument {
            Some(value) => value.parse().ok(),
            None => self
                .machine
                .next_instruction()
                .map(|instruction| instruction.line),
        };
        if let Some((line, text)) = line.and_then(|n: usize| {
            n.checked_sub(1)
                .and_then(|i| self.source.lines().nth(i))
                .map(|text| (n, text))
        }) {
            let mut safe = String::new();
            for ch in text.chars() {
                if ch.is_control() {
                    safe.extend(ch.escape_default());
                } else {
                    safe.push(ch);
                }
            }
            writeln!(out, "{line:4}  {safe}")
        } else {
            writeln!(out, "No matching source line.")
        }
    }
}

fn show_values(name: &str, values: &[Value], out: &mut impl Write) -> io::Result<()> {
    write!(out, "{name} [")?;
    for (index, value) in values.iter().enumerate() {
        if index != 0 {
            write!(out, ", ")?;
        }
        write!(out, "{value}")?;
    }
    writeln!(out, "]")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn debugger<'a>(program: &'a Program, source: &'a str, history: usize) -> Debugger<'a> {
        Debugger {
            machine: Machine::new(program, vec![], history).unwrap(),
            program,
            source,
            breakpoints: BTreeSet::from([1]),
            watches: BTreeSet::new(),
            resume_visit: false,
            budget: DEFAULT_STEPS,
        }
    }

    #[test]
    fn same_line_calls_and_returns_restore_each_recursive_frame() {
        let source = "fn f(n) { if n { return f(n - 1); } return 0; } fn main() { return f(2); }";
        let program = compile(source).unwrap();
        let mut debug = debugger(&program, source, 64);
        let mut visits = Vec::new();
        // main, f(2), f(1), f(0), taken branch, then three returns.
        for depth in [1, 2, 3, 4, 4, 3, 2, 1] {
            debug.command("continue", &mut io::sink()).unwrap();
            assert_eq!(debug.machine.state().frames.len(), depth);
            visits.push(debug.machine.state().clone());
        }
        debug.command("continue", &mut io::sink()).unwrap();
        assert_eq!(debug.machine.state().result, Some(Value::Integer(0)));
        for visit in visits.iter().rev() {
            debug.command("reverse-continue", &mut io::sink()).unwrap();
            assert_eq!(debug.machine.state(), visit);
        }
        debug.command("continue", &mut io::sink()).unwrap();
        assert_eq!(debug.machine.state(), &visits[1]);
    }

    #[test]
    fn oldest_retained_instruction_must_be_a_real_visit_entry() {
        let source = include_str!("../tests/fixtures/one-line.spool");
        let program = compile(source).unwrap();
        // The final jump lands three instructions before halt.
        for (history, expected) in [
            (2, "History exhausted.\nStep 34 | main +12"),
            (3, "Breakpoint at line 1.\nStep 33 | main +11"),
        ] {
            let mut debug = debugger(&program, source, history);
            debug.command("step 50", &mut io::sink()).unwrap();
            let halted = debug.machine.state().clone();
            let mut output = Vec::new();
            debug.command("reverse-continue", &mut output).unwrap();
            assert!(String::from_utf8(output).unwrap().starts_with(expected));
            assert_eq!(debug.machine.history_len(), 0);
            debug.command("step 50", &mut io::sink()).unwrap();
            assert_eq!(debug.machine.state(), &halted);
        }
    }
}
