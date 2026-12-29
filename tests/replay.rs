use spoolstep::{MAX_SOURCE, Machine, Step, Value, compile};

const LONG: &str = include_str!("../examples/replay.spool");

fn advance(vm: &mut Machine<'_>, steps: u64) {
    for _ in 0..steps {
        assert_eq!(vm.step().unwrap(), Step::Advanced);
    }
}

fn rejected(vm: &mut Machine<'_>, target: u64, reason: &str) {
    let state = vm.state().clone();
    let history = vm.history_info();
    let visit = vm.continues_source_line();
    let err = vm.seek(target).unwrap_err();
    assert!(err.message.contains(reason), "{err}");
    assert_eq!(vm.state(), &state);
    assert_eq!(vm.history_info(), history);
    assert_eq!(vm.continues_source_line(), visit);
}

// A forward-only trace with no recording is the oracle for all navigation.
fn compare_trace(source: &str, input: i64, seed: u64) {
    let program = compile(source).unwrap();
    let mut reference = Machine::new(&program, vec![input], 1).unwrap();
    let mut vm = Machine::new(&program, vec![input], 7).unwrap();
    vm.enable_checkpoints().unwrap();
    let mut states = Vec::new();
    loop {
        assert_eq!(vm.state(), reference.state());
        states.push((reference.state().clone(), reference.continues_source_line()));
        if reference.state().result.is_some() {
            break;
        }
        assert!(states.len() < 20000);
        assert_eq!(vm.step().unwrap(), reference.step().unwrap());
    }
    let last = vm.state().steps;
    let snapshots = vm.checkpoints().collect::<Vec<_>>();
    assert_eq!(vm.seek(last - 7), Ok(0));
    assert_eq!(vm.history_len(), 0);
    assert_eq!(vm.seek(last - 8), Ok((last - 8) % 1024));
    rejected(&mut vm, last + 1, "newest");
    let mut x = seed;
    let random = (0..128).map(|_| {
        x = x.wrapping_mul(6364136223846793005).wrapping_add(1);
        x % (last + 1)
    });
    for n in (0..=last).step_by(1024).chain(random).chain([0, last, 0]) {
        assert!(vm.seek(n).unwrap() < 1024);
        let (expected, visit) = &states[n as usize];
        assert_eq!(vm.state(), expected);
        assert_eq!(vm.continues_source_line(), *visit);
        if n > 0 {
            vm.refill_history(1024).unwrap();
            assert!(vm.reverse());
            assert_eq!(vm.state(), &states[n as usize - 1].0);
            vm.step().unwrap();
            assert_eq!(vm.state(), expected);
        }
    }
    for (state, visit) in states.iter().skip(1) {
        vm.step().unwrap();
        assert_eq!(vm.state(), state);
        assert_eq!(vm.continues_source_line(), *visit);
    }
    assert_eq!(vm.checkpoints().collect::<Vec<_>>(), snapshots);
    let halted = vm.history_info();
    assert!(matches!(vm.step().unwrap(), Step::Finished(_)));
    assert_eq!(vm.history_info(), halted);
    assert_eq!(vm.state(), &states.last().unwrap().0);
}

#[test]
fn seeks_restore_full_states_with_recursion_shadowing_and_aliases() {
    compare_trace(LONG, 500, 42);
    compare_trace("fn f(n,a){if n {let x=n; if n%2 {let x=n+1;store(a,0,x);} return x+f(n-1,a);} return load(a,0);}
        fn main(){let a=alloc(2);store(a,1,a);return emit(f(read(),load(a,1)));}", 54, 91);
}

#[test]
fn generated_loops_match_an_independent_sum_and_every_forward_state() {
    for seed in 1..=6 {
        let c = seed * 3;
        let source = format!(
            "fn main(){{let n=read();let s=0;while n {{if n%2 {{s=s+n*{c};}}else{{s=s-n;}}n=n-1;}}return emit(s);}}"
        );
        let n = 80 + seed as i64;
        compare_trace(&source, n, seed);
        let expected: i64 = (1..=n)
            .map(|i| if i % 2 == 1 { i * c as i64 } else { -i })
            .sum();
        let program = compile(&source).unwrap();
        let mut vm = Machine::new(&program, vec![n], 0).unwrap();
        vm.enable_checkpoints().unwrap();
        for _ in 0..3000 {
            if vm.step().unwrap() == Step::Finished(Value::Integer(expected)) {
                break;
            }
        }
        let last = vm.state().steps;
        vm.seek(0).unwrap();
        vm.seek(last).unwrap();
        assert_eq!(vm.state().result, Some(Value::Integer(expected)));
        assert_eq!(vm.state().transcript, [Value::Integer(expected)]);
    }
}

#[test]
fn count_and_byte_eviction_preserve_the_full_undo_window() {
    for large in [false, true] {
        let source = format!(
            "fn main(){{ {} while 1 {{}} }}",
            "alloc(4096);".repeat(if large { 8 } else { 0 })
        );
        let program = compile(&source).unwrap();
        let mut vm = Machine::new(&program, vec![], 16384).unwrap();
        vm.enable_checkpoints().unwrap();
        advance(&mut vm, 40960);
        let info = vm.history_info();
        assert_eq!(
            info.checkpoint_bytes,
            vm.checkpoints().map(|(_, b)| b).sum::<usize>()
        );
        assert!(info.checkpoint_bytes <= 16 * 1024 * 1024);
        assert_eq!(info.checkpoints, if large { 31 } else { 32 });
        assert_eq!(info.oldest, 40960 - 1024 * (info.checkpoints as u64 - 1));
        rejected(&mut vm, info.oldest - 1, "evicted");
        let end = vm.state().clone();
        assert_eq!(vm.seek(40960 - 16384), Ok(0));
        assert_eq!(vm.history_len(), 0);
        assert!(vm.refill_history(1023).is_err());
        assert_eq!(vm.state().steps, 40960 - 16384);
        assert_eq!(vm.refill_history(1024), Ok(1024));
        vm.seek(info.oldest).unwrap();
        assert_eq!(vm.refill_history(1024), Ok(0));
        assert!(!vm.reverse());
        vm.seek(info.newest).unwrap();
        assert_eq!(vm.state(), &end);
        advance(&mut vm, 1024);
        assert_eq!(vm.history_range(), (info.oldest + 1024, 41984));
    }
}

#[test]
fn disabled_mode_exposes_only_undo_and_rejects_late_activation() {
    let program = compile(LONG).unwrap();
    let mut vm = Machine::new(&program, vec![500], 3).unwrap();
    advance(&mut vm, 1200);
    assert!(vm.enable_checkpoints().is_err());
    assert_eq!(vm.history_range(), (1197, 1200));
    assert_eq!(vm.history_info().checkpoint_bytes, 0);
    rejected(&mut vm, 1196, "evicted");
    vm.seek(1197).unwrap();
    rejected(&mut vm, 1200, "newest");
    assert!(!vm.reverse());
}

fn trap(source: &str, message: &str) {
    let program = compile(source).unwrap();
    let mut vm = Machine::new(&program, vec![], 4).unwrap();
    vm.enable_checkpoints().unwrap();
    let failure = (0..50000).find_map(|_| vm.step().err()).unwrap();
    assert!(failure.message.contains(message), "{failure}");
    let state = vm.state().clone();
    let info = vm.history_info();
    assert_eq!(vm.step().unwrap_err(), failure);
    assert_eq!(vm.history_info(), info);
    assert_eq!(vm.state(), &state);
    rejected(&mut vm, state.steps + 1, "newest");
    vm.seek(info.oldest).unwrap();
    vm.seek(state.steps).unwrap();
    assert_eq!(vm.state(), &state);
    assert_eq!(vm.step().unwrap_err(), failure);
    assert_eq!(vm.state(), &state);
}

#[test]
fn traps_have_no_successor_even_after_replay() {
    for (body, message) in [
        ("return -9223372036854775808 / -1;", "integer overflow"),
        ("return -9223372036854775808 % -1;", "integer overflow"),
        ("return -(-9223372036854775808);", "integer overflow"),
        ("return 1/0;", "division by zero"),
        ("return read();", "input exhausted"),
        ("return main();", "call depth"),
        ("while 1 {alloc(4096);}", "heap limit"),
        ("while 1 {alloc(1);}", "heap limit"),
        ("while 1 {emit(0);}", "transcript limit"),
        ("store(alloc(1),-1,1);", "outside the object"),
    ] {
        trap(&format!("fn main(){{{body}}}"), message);
    }
    // Keep 75 arguments pending per frame, reaching 4096 before depth 64.
    let prefix = format!("f({}", "0,".repeat(15));
    trap(
        &format!(
            "fn f(a,b,c,d,e,f,g,h,i,j,k,l,m,n,o,p){{return a;}} fn main(){{return {}main(){};}}",
            prefix.repeat(5),
            ")".repeat(5)
        ),
        "operand stack limit",
    );
}

#[test]
fn parser_source_and_slot_bounds() {
    let mut text = "fn main(){}".to_owned();
    text.push_str(&" ".repeat(MAX_SOURCE - text.len()));
    assert!(compile(&text).is_ok());
    text.push(' ');
    assert!(compile(&text).unwrap_err().message.contains("64 KiB"));
    let deep = format!("fn main(){{{}{}}}", "if 1 {".repeat(48), "}".repeat(48));
    assert!(compile(&deep).unwrap_err().message.contains("block limit"));
    let mut locals = String::new();
    for i in 0..65 {
        use std::fmt::Write;
        write!(locals, "let x{i}=0;").unwrap();
    }
    assert!(
        compile(&format!("fn main(){{{locals}}}"))
            .unwrap_err()
            .message
            .contains("slot limit")
    );
}

#[test]
fn repeated_same_line_calls_and_jumps_survive_exact_restores_and_refills() {
    let p = compile("fn f(n){if n {return f(n-1);} return 0;} fn main(){while 1 {f(2);}}").unwrap();
    let mut vm = Machine::new(&p, vec![], 4096).unwrap();
    vm.enable_checkpoints().unwrap();
    let mut trace = vec![];
    for _ in 0..6150 {
        trace.push((vm.state().clone(), vm.continues_source_line()));
        vm.step().unwrap();
    }
    vm.seek(0).unwrap();
    vm.seek(6144).unwrap();
    for (state, visit) in trace[..6144].iter().rev() {
        if vm.history_len() == 0 {
            assert_eq!(vm.refill_history(1024), Ok(1024));
        }
        assert!(vm.reverse());
        assert_eq!(vm.state(), state);
        assert_eq!(vm.continues_source_line(), *visit);
    }
}
