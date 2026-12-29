use std::io::Write;
use std::process::{Command, Stdio};

const BIN: &str = env!("CARGO_BIN_EXE_spoolstep");
const EXAMPLE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/examples/intervals.spool");
const ONE_LINE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/one-line.spool");

fn debug(args: &[&str], commands: &str) -> String {
    let mut child = Command::new(BIN)
        .arg("debug")
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    writeln!(child.stdin.take().unwrap(), "{commands}").unwrap();
    let result = child.wait_with_output().unwrap();
    assert!(result.status.success());
    String::from_utf8(result.stdout).unwrap()
}

#[test]
fn the_cli_runs_original_source_and_displays_the_compiled_program() {
    let run = Command::new(BIN)
        .args(["run", EXAMPLE, "--input", "3,0,5,1,7,0,4"])
        .output()
        .unwrap();
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    assert_eq!(
        String::from_utf8(run.stdout).unwrap(),
        "5\n7\n9\nResult 9\n"
    );

    let disassembly = Command::new(BIN)
        .args(["compile", EXAMPLE])
        .output()
        .unwrap();
    assert!(disassembly.status.success());
    let text = String::from_utf8(disassembly.stdout).unwrap();
    assert!(text.contains("post / 3 parameters"));
    assert!(text.contains("JumpIfZero"));
    assert!(text.contains("Call(0)"));
}

#[test]
fn terminal_debugger_breaks_inspects_and_replays_the_program() {
    let text = debug(
        &[EXAMPLE, "--input", "3,0,5,1,7,0,4"],
        "break 13\ncontinue\nstate\nsource\nheap @0\ndelete 13\ncontinue\nio\nheap @0\nstack\n\
         break 11\nreverse-continue\nio\nheap @0\ncontinue\nio\nheap @0\nstack\n\
         delete 11\nback 500\nio\ncontinue\nio\nheap @0\nstack\nquit",
    );
    assert!(text.contains("Breakpoint at line 13."));
    assert!(text.contains("buckets = @0"));
    assert!(text.contains("emit(post(buckets, bucket, change))"));
    assert!(text.contains("Cells [0, 0]"));
    assert!(text.contains("Transcript []"));
    assert!(text.contains("Breakpoint at line 11.\nStep 69 | main +9 | line 11"));
    assert!(text.contains("Consumed input: 5\nTranscript [5, 7]\nCells [5, 7]"));
    let halted = "Step 111 | halted | result 9 | undo 111\n\
                  Consumed input: 7\nTranscript [5, 7, 9]\nResult 9\nCells [9, 7]\nOperands []";
    assert_eq!(text.matches(halted).count(), 3);
}

#[test]
fn same_line_loop_stops_again_and_rewind_has_its_own_limit() {
    let text = debug(
        &[ONE_LINE, "--steps", "40"],
        "break 1\ncontinue\ncontinue\nstate\nback 100\nquit",
    );
    assert_eq!(text.matches("Breakpoint at line 1.").count(), 2);
    assert!(text.contains("n = 1"));
    assert!(text.contains("of 100 instructions."));
    assert!(text.contains("Step 0 | main +0"));
}

#[test]
fn reverse_continue_skips_the_current_visit_and_follows_taken_jumps() {
    let text = debug(
        &[ONE_LINE],
        "continue\nbreak 1\nreverse-continue\nreverse-continue\nstep 2\n\
         reverse-continue\nreverse-continue\nreverse-continue\ncontinue 1\ncontinue",
    );
    let stops: Vec<_> = text
        .split("Breakpoint at line 1.\n")
        .skip(1)
        .map(|stop| stop.split(" |").next().unwrap())
        .collect();
    // The loop exit jumps forward, and the back edge re-enters at main +2.
    assert_eq!(
        stops,
        [
            "Step 33", "Step 29", "Step 20", "Step 11", "Step 0", "Step 11"
        ]
    );
}

#[test]
fn reverse_continue_uses_the_nearest_currently_active_breakpoint() {
    let text = debug(
        &[EXAMPLE, "--input", "1,0,5"],
        "continue\nbreak 11\nbreak 13\nreverse-continue\nreverse-continue\n\
         continue\ndelete 13\nreverse-continue\nsource",
    );
    // The call and its return split line 13 into two distinct visits.
    assert_eq!(
        text.matches("Breakpoint at line 13.\nStep 28 | main +17")
            .count(),
        2
    );
    assert!(text.contains("Breakpoint at line 13.\nStep 13 | main +13"));
    assert!(text.contains("Breakpoint at line 11.\nStep 9 | main +9"));
    assert!(text.contains("let bucket = read();"));
}

#[test]
fn reverse_continue_checks_limits_and_active_breakpoints_before_moving() {
    let text = debug(
        &[ONE_LINE, "--steps", "2"],
        "step 2\nstep 2\nreverse-continue\nstate\nbreak 1\nreverse-continue 0\n\
         reverse-continue 1\nreverse-continue\nstate",
    );
    assert!(text.contains("No active breakpoints. Use 'break LINE' to add one.\nStep 4 | main +4"));
    assert!(text.contains("expected a positive integer within the limit."));
    assert!(text.contains("Reverse search limit reached.\nStep 3 | main +3"));
    assert!(text.contains("History exhausted.\nStep 0 | main +0"));
    assert!(!text.contains("Breakpoint at line 1."));
}

#[test]
fn reverse_continue_from_a_trap_replays_the_same_input_and_failure() {
    let text = debug(
        &[EXAMPLE, "--input", "2,0,5,1"],
        "continue\nio\nbreak 11\nreverse-continue 2\nio\ncontinue\nio",
    );
    let trap = "Trap at line 12: recorded input exhausted\n\
                Step 41 | main +11 | line 12 | Primitive(Read) | undo 41\n\
                Consumed input: 4\nTranscript [5]";
    assert_eq!(text.matches(trap).count(), 2);
    assert!(text.contains("Breakpoint at line 11.\nStep 39 | main +9"));
    assert!(text.contains("Consumed input: 3\nTranscript [5]"));
}

const REPLAY: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/examples/replay.spool");

#[test]
fn historical_navigation_is_silent_and_preserves_the_transcript() {
    let text = debug(
        &[REPLAY, "--checkpoints", "--input", "500"],
        "step 3500\nstate\nheap @0\nio\ncontinue\nhistory\ncheckpoints\nseek 3500\nstate\nheap @0\nio\nseek 0\nio\nseek 14062\nio\nseek 14063\nseek -1\nhistory",
    );
    let sample = "Frame 0 main +19\n  0 cells = @0\n  1 n = 376\n  2 slot = 0\nCells [27218, 27156]\nConsumed input: 1\nTranscript [45050]";
    assert_eq!(text.matches(sample).count(), 2);
    assert!(text.contains("Step 14062 | range 0..=14062 | undo 4096"));
    assert!(text.contains("Checkpoint 3072 |"));
    assert!(text.contains("Seek 3500 | replayed 428"));
    assert!(text.contains("Consumed input: 0\nTranscript []"));
    assert_eq!(text.matches("Transcript [").count(), 4);
    assert_eq!(text.matches("Result 125250").count(), 1);
    assert!(!text.lines().any(|s| s.parse::<i64>().is_ok()));
    assert!(text.contains("beyond newest accessible step 14062"));
    assert!(text.contains("Expected a nonnegative absolute step."));
    assert!(text.contains("Step 14062 | range 0..=14062 | undo 750"));
}

#[test]
fn reverse_search_refills_and_failed_seek_preserves_breakpoint_bypass() {
    let text = debug(
        &[REPLAY, "--input", "500", "--checkpoints"],
        "continue\nbreak 4\nreverse-continue\nseek 18446744073709551615\ncontinue 2\nhistory\nseek 1024\nback 1\nhistory",
    );
    assert!(text.contains("Replayed 1024 instructions to refill undo."));
    assert_eq!(text.matches("Breakpoint at line 4.").count(), 1);
    assert!(text.contains("Instruction limit reached.\nStep 5 |"));
    assert!(text.contains("Step 1023 | range 0..=14062"));
}

#[test]
fn command_budgets_and_disabled_recording_are_visible() {
    let text = debug(
        &[REPLAY, "--steps", "2", "--input", "500"],
        "continue\nhistory\ncheckpoints\nseek 0\nseek 2",
    );
    assert!(text.contains("Instruction limit reached.\nStep 2 |"));
    assert!(text.contains("range 0..=2 | undo 2"));
    assert!(text.contains("Checkpoints disabled"));
    assert!(text.contains("beyond newest accessible step 0"));
    let run = Command::new(BIN)
        .args(["run", REPLAY, "--steps", "2", "--input", "500"])
        .output()
        .unwrap();
    assert!(!run.status.success());
    assert!(
        String::from_utf8(run.stderr)
            .unwrap()
            .contains("still running after 2 instructions")
    );
}

#[test]
fn watches_distinguish_recursive_shadowed_slots_and_real_cell_changes() {
    let fixture = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/watch.spool");
    let text = debug(
        &[fixture],
        "watch f:2\nwatch f:3\nwatch @0:0\nwatch @0:1\nwatches\n\
        continue\ncontinue\ncontinue\ncontinue\ncontinue\ncontinue\ncontinue\n\
        reverse-continue\nreverse-continue\nreverse-continue\nunwatch f:3\nwatches",
    );
    let hits = text
        .lines()
        .filter(|s| s.starts_with("Watch ") || s.starts_with("Reverse watch "))
        .collect::<Vec<_>>();
    assert_eq!(
        hits,
        [
            "Watch f:2 (x) | unset -> 2",
            "Watch f:3 (x) | unset -> 12",
            "Watch f:2 (x) | unset -> 1",
            "Watch f:3 (x) | unset -> 11",
            "Watch f:2 (x) | unset -> 0",
            "Watch @0:0 | 0 -> 7",
            "Reverse watch @0:0 | 7 -> 0",
            "Reverse watch f:2 (x) | 0 -> unset",
            "Reverse watch f:3 (x) | 11 -> unset",
        ]
    );
    assert!(text.contains("Trap at line 16: array index is outside the object"));
    assert!(text.contains("Removed watch f:3 (x).\nWatches 3 of 32"));
}

#[test]
fn watches_follow_refills_but_do_not_fire_during_seek_or_after_eviction() {
    let text = debug(
        &[REPLAY, "--input", "500", "--checkpoints"],
        "continue\nwatch main:0\nreverse-continue\ncontinue\nwatch @0:0\nseek 1024\nreverse-continue\ncontinue",
    );
    assert!(text.contains("Reverse watch main:0 (cells) | @0 -> unset\nStep 2 |"));
    assert!(text.contains("Watch main:0 (cells) | unset -> @0\nStep 3 |"));
    assert_eq!(text.matches("Watch @0:0 |").count(), 1);
    assert!(text.contains("Reverse watch @0:0 | 8694 -> 8228\nStep 972 |"));
    assert!(text.contains("Watch @0:0 | 8228 -> 8694\nStep 973 |"));
    let evicted = debug(
        &[REPLAY, "--input", "1500", "--checkpoints"],
        "continue\nwatch main:0\nreverse-continue\nhistory",
    );
    assert!(evicted.contains("History exhausted."));
    assert!(!evicted.contains("Reverse watch"));
    assert!(!evicted.contains("range 0..="));
}

#[test]
fn watch_targets_are_bounded_and_visit_bypass_survives_watch_stops() {
    let mut commands = String::from(
        "watch missing:0\nwatch main:9\nwatch @1024:0\nwatch @1:4096\nwatch main:0\nwatch main:0\nbreak 1\ncontinue\ncontinue\ncontinue\ncontinue\n",
    );
    for i in 0..32 {
        commands.push_str(&format!("watch @0:{i}\n"));
    }
    commands.push_str("watches");
    let text = debug(&[ONE_LINE], &commands);
    assert_eq!(text.matches("Expected FUNCTION:SLOT").count(), 4);
    assert!(text.contains("Already watching main:0"));
    assert!(text.contains("Watch main:0 (n) | unset -> 0"));
    assert!(text.contains("Watch main:0 (n) | 0 -> 1"));
    assert!(text.contains("Breakpoint at line 1.\nStep 11 |"));
    assert_eq!(text.matches("Breakpoint at line 1.").count(), 2);
    assert!(text.contains("Watch limit reached (32).\nWatches 32 of 32"));
}

#[test]
fn retrying_a_trap_does_not_create_a_second_source_visit() {
    let text = debug(
        &[EXAMPLE, "--input", "1,0", "--checkpoints"],
        "break 12\ncontinue\ncontinue\nseek 12\ncontinue",
    );
    assert_eq!(text.matches("Breakpoint at line 12.").count(), 1);
    assert_eq!(
        text.matches("Trap at line 12: recorded input exhausted\nStep 11 |")
            .count(),
        2
    );
}
