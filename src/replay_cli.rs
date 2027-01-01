use super::*;
use serde_json::json;
use spoolstep::portable::{self, MAX_BREAKPOINTS, MAX_SAMPLES, MAX_STEPS, Plan, Report, Status};
use std::ffi::OsString;

pub const HELP: &str = "\n\
spoolstep record SOURCE (--preview | --output RECIPE) [--input N,N,...] [--steps N]\n\
    [--checkpoints] [--break LINE] [--sample STEP] [--source-reference] [--redact]\n\
spoolstep validate RECIPE [--source SOURCE] [--input N,N,...] [--max-steps N]\n\
spoolstep reopen RECIPE [--source SOURCE] [--input N,N,...] [--max-steps N] [--debug]\n\
Record previews describe the export without creating a file. Existing recipes are not overwritten.\n\
Validate and reopen return one JSON report; reopen --debug also enters the debugger after verification.";

fn source(path: &Path) -> Result<String, Box<dyn std::error::Error>> {
    if !path.metadata()?.is_file() {
        return Err("source must be a regular file".into());
    }
    let mut text = String::new();
    File::open(path)?
        .take((MAX_SOURCE + 1) as u64)
        .read_to_string(&mut text)?;
    if text.len() > MAX_SOURCE {
        return Err("source exceeds 64 KiB".into());
    }
    Ok(text)
}

pub fn entry(command: &str, args: &[OsString]) -> Result<(), Box<dyn std::error::Error>> {
    let path = Path::new(args.first().ok_or("expected source or recipe path")?);
    if command == "record" {
        record(path, &args[1..])
    } else {
        replay(command, path, &args[1..])
    }
}

fn record(path: &Path, args: &[OsString]) -> Result<(), Box<dyn std::error::Error>> {
    let mut output = None;
    let mut preview = false;
    let mut omit_source = false;
    let mut redact = false;
    let mut input = None;
    let mut steps = None;
    let mut checkpoints = false;
    let mut breakpoints = Vec::new();
    let mut samples = Vec::new();
    let mut options = args.iter();
    while let Some(option) = options.next() {
        let key = option.to_str().ok_or("option name must be UTF-8")?;
        match key {
            "--preview" if !preview => preview = true,
            "--source-reference" if !omit_source => omit_source = true,
            "--redact" if !redact => redact = true,
            "--checkpoints" if !checkpoints => checkpoints = true,
            "--output" if output.is_none() => {
                output = Some(Path::new(options.next().ok_or("output requires a path")?))
            }
            "--input" if input.is_none() => input = Some(input_tape(argument(&mut options)?)?),
            "--steps" if steps.is_none() => {
                steps = Some(positive(argument(&mut options)?, MAX_STEPS as usize)? as u64)
            }
            "--break" if breakpoints.len() < MAX_BREAKPOINTS => {
                breakpoints.push(positive(argument(&mut options)?, MAX_SOURCE)?)
            }
            "--sample" if samples.len() < MAX_SAMPLES - 2 => {
                samples.push(argument(&mut options)?.parse::<u64>()?)
            }
            _ => return Err(format!("unknown, repeated or excessive option '{key}'").into()),
        }
    }
    if preview == output.is_some() {
        return Err("choose exactly one of --preview and --output".into());
    }
    let plan = Plan {
        source: source(path)?,
        input: input.unwrap_or_default(),
        steps: steps.unwrap_or(DEFAULT_STEPS as u64),
        history: DEFAULT_HISTORY,
        checkpoints,
        breakpoints,
        samples,
    };
    let recipe = portable::record(&plan, omit_source, redact)?;
    let mut bytes = Vec::new();
    portable::write_recipe(&recipe, &mut bytes)?;
    if let Some(output) = output {
        File::create_new(output)?.write_all(&bytes)?;
    }
    println!(
        "{}",
        json!({
            "status": if preview { "preview" } else { "recorded" },
            "source_included": recipe.source.is_some(), "input_included": recipe.input.is_some(),
            "view_only": recipe.view_only, "source_bytes": plan.source.len().to_string(),
            "input_count": plan.input.len().to_string(), "recipe_bytes": bytes.len().to_string(),
            "stop_step": recipe.stop_step, "terminal": recipe.terminal,
            "sample_count": recipe.samples.len().to_string(),
        })
    );
    Ok(())
}

fn argument<'a>(options: &mut impl Iterator<Item = &'a OsString>) -> Result<&'a str, &'static str> {
    options
        .next()
        .and_then(|n| n.to_str())
        .ok_or("option requires a UTF-8 value")
}

fn replay(command: &str, path: &Path, args: &[OsString]) -> Result<(), Box<dyn std::error::Error>> {
    let mut provided_source = None;
    let mut input = None;
    let mut steps = None;
    let mut debug = false;
    let mut options = args.iter();
    while let Some(option) = options.next() {
        let key = option.to_str().ok_or("option name must be UTF-8")?;
        match key {
            "--debug" if command == "reopen" && !debug => debug = true,
            "--source" if provided_source.is_none() => {
                provided_source = Some(source(Path::new(
                    options.next().ok_or("source requires a path")?,
                ))?)
            }
            "--input" if input.is_none() => input = Some(input_tape(argument(&mut options)?)?),
            "--max-steps" if steps.is_none() => {
                steps = Some(positive(argument(&mut options)?, MAX_STEPS as usize)? as u64)
            }
            _ => return Err(format!("unknown or repeated option '{key}'").into()),
        }
    }
    if !path.metadata()?.is_file() {
        return emit(Report::failure(
            Status::InvalidRecipe,
            "recipe must be a regular file",
        ));
    }
    let recipe = match portable::read_recipe(File::open(path)?) {
        Ok(recipe) => recipe,
        Err(error) => return emit(Report::failure(Status::InvalidRecipe, error)),
    };
    match portable::reopen(
        &recipe,
        provided_source,
        input,
        steps.unwrap_or(MAX_STEPS),
        |report, session, plan| {
            emit(report)?;
            if debug {
                let stdin = io::stdin();
                let program = session.program();
                Debugger {
                    machine: session,
                    program,
                    source: &plan.source,
                    budget: plan.steps as usize,
                }
                .session(
                    stdin.lock(),
                    &mut io::stdout().lock(),
                    stdin.is_terminal(),
                )?;
            }
            Ok(())
        },
    ) {
        Ok(result) => result,
        Err(report) => emit(*report),
    }
}

fn emit(report: Report) -> Result<(), Box<dyn std::error::Error>> {
    println!("{}", serde_json::to_string(&report)?);
    if report.status == Status::VerifiedMatch {
        Ok(())
    } else {
        Err(format!("recipe verification: {:?}", report.status).into())
    }
}
