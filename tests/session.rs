use spoolstep::session::{
    Action, DEFAULT_HISTORY, DEFAULT_REPLAY_BUDGET, Limits, Session, StopKind,
};
use spoolstep::{Location, Value, compile};

fn limits(instructions: u64) -> Limits {
    Limits {
        instructions,
        replay: DEFAULT_REPLAY_BUDGET,
    }
}

#[test]
fn activation_handles_are_scoped_to_session_and_committed_position() {
    let p = compile("fn f(n){if n {return f(n-1);} return 0;} fn main(){return f(2);}").unwrap();
    let mut s = Session::new(&p, vec![], DEFAULT_HISTORY, true).unwrap();
    let other = Session::new(&p, vec![], DEFAULT_HISTORY, true).unwrap();
    s.add_breakpoint(1);
    let first = s.execute(Action::Continue, limits(100), || false);
    assert_eq!(first.kind, StopKind::Breakpoint { line: 1 });
    let main = s.frame_handle(0).unwrap();
    assert!(s.inspect_frame(main).is_some());
    assert!(other.inspect_frame(main).is_none());
    for depth in [2, 3, 4, 4, 3, 2, 1] {
        let stop = s.execute(Action::Continue, limits(100), || false);
        assert!(matches!(stop.kind, StopKind::Breakpoint { line: 1 }));
        assert_eq!(s.state().frames.len(), depth);
        assert!(s.inspect_frame(main).is_none());
        for index in 0..depth {
            let handle = s.frame_handle(index).unwrap();
            assert_eq!(s.inspect_frame(handle), Some(&s.state().frames[index]));
        }
    }
    let stop = s.execute(Action::Continue, limits(100), || false);
    assert_eq!(stop.kind, StopKind::Halt(Value::Integer(0)));
    let rewind = s.execute(Action::Seek(0), limits(0), || false);
    assert_eq!(rewind.kind, StopKind::Completed);
    assert_ne!(rewind.id, first.id);
    assert!(s.inspect_frame(main).is_none());
}

#[test]
fn stores_and_changes_include_different_information_and_watch_only_changes() {
    let p = compile("fn main(){let x=3;x=x;let a=alloc(1);store(a,0,0);store(a,0,3);return x;}")
        .unwrap();
    let mut s = Session::new(&p, vec![], 10, false).unwrap();
    let local = Location::Local {
        function: 0,
        slot: 0,
    };
    let cell = Location::Cell {
        object: 0,
        offset: 0,
    };
    s.add_watch(local).unwrap();
    s.add_watch(cell).unwrap();
    let mut stores = Vec::new();
    loop {
        let stop = s.execute(Action::Step, limits(1), || false);
        if let Some(store) = s.last_store() {
            assert_eq!(s.last_change().is_some(), store.before != Some(store.after));
            stores.push(store);
        }
        if matches!(stop.kind, StopKind::Halt(_)) {
            break;
        }
    }
    assert_eq!(stores.len(), 5);
    assert_eq!(stores[1].location, local);
    assert_eq!(stores[1].before, Some(stores[1].after));
    assert_eq!(stores[3].location, cell);
    assert_eq!(stores[3].before, Some(stores[3].after));
    let mut s = Session::new(&p, vec![], DEFAULT_HISTORY, false).unwrap();
    s.add_watch(local).unwrap();
    s.add_watch(cell).unwrap();
    for location in [local, cell] {
        let stop = s.execute(Action::Continue, limits(100), || false);
        assert!(
            matches!(stop.kind, StopKind::Watch { change, reverse: false } if change.location == location)
        );
    }
    assert_eq!(
        s.execute(Action::Continue, limits(100), || false).kind,
        StopKind::Halt(Value::Integer(3))
    );
}

#[test]
fn full_state_at_boundaries_and_atomic_failed_seek() {
    let p = compile(include_str!("../examples/replay.spool")).unwrap();
    let mut s = Session::new(&p, vec![500], DEFAULT_HISTORY, true).unwrap();
    let mut samples = Vec::new();
    for step in [1023, 1024, 1025, 3500, 4095, 4096, 4097] {
        let delta = step - s.state().steps;
        assert_eq!(
            s.execute(Action::Step, limits(delta), || false).kind,
            StopKind::Completed
        );
        samples.push(s.state().clone());
    }
    assert_eq!(s.history_len(), 4096);
    assert_eq!(
        s.execute(Action::Continue, limits(100000), || false).kind,
        StopKind::Halt(Value::Integer(125250))
    );
    assert_eq!(s.state().steps, 14062);
    for state in &samples {
        let stop = s.execute(Action::Seek(state.steps), limits(0), || false);
        assert_eq!(stop.kind, StopKind::Completed);
        assert_eq!(s.state(), state);
        if state.steps == 3500 {
            assert_eq!(stop.replayed, 428);
        }
    }
    let before = s.state().clone();
    let history = s.history_info();
    let id = s.stop_id();
    let handle = s.frame_handle(0).unwrap();
    let failed = s.execute(
        Action::Seek(3500),
        Limits {
            instructions: 0,
            replay: 427,
        },
        || false,
    );
    assert!(matches!(failed.kind, StopKind::ReplayBudget(_)));
    assert_eq!(s.state(), &before);
    assert_eq!(s.history_info(), history);
    assert_eq!(s.stop_id(), id);
    assert!(s.inspect_frame(handle).is_some());
    assert!(matches!(
        s.execute(Action::Seek(14063), limits(0), || false).kind,
        StopKind::Unsupported(_)
    ));
    s.execute(Action::Seek(4096), limits(0), || false);
    // Force exact checkpoint restoration with an empty undo ring.
    s.execute(Action::Seek(14062), limits(0), || false);
    s.execute(Action::Seek(4096), limits(0), || false);
    let before = s.state().clone();
    let stop = s.execute(
        Action::Back,
        Limits {
            instructions: 1,
            replay: 1023,
        },
        || false,
    );
    assert!(matches!(stop.kind, StopKind::ReplayBudget(_)));
    assert_eq!(s.state(), &before);
    assert_eq!(s.execute(Action::Back, limits(1), || false).replayed, 1024);
    assert_eq!(s.state(), &samples[4]);
}

#[test]
fn cancellation_budget_trap_and_history_are_distinct() {
    let p = compile("fn main(){let x=0;while x<20 {x=x+1;}return 1/0;}").unwrap();
    let mut s = Session::new(&p, vec![], 3, false).unwrap();
    let mut polls = 0;
    let cancelled = s.execute(Action::Continue, limits(100), || {
        polls += 1;
        polls > 6
    });
    assert_eq!(cancelled.kind, StopKind::Cancelled);
    assert_eq!(cancelled.moved, 5);
    assert_eq!(
        s.execute(Action::Continue, limits(1), || false).kind,
        StopKind::InstructionBudget
    );
    assert!(matches!(
        s.execute(Action::Seek(0), limits(0), || false).kind,
        StopKind::Evicted(_)
    ));
    let trapped = s.execute(Action::Continue, limits(1000), || false);
    assert!(matches!(trapped.kind, StopKind::Trap(_)));
    let before = s.state().clone();
    let again = s.execute(Action::Continue, limits(1000), || false);
    assert_eq!(again.kind, trapped.kind);
    assert_eq!(again.id, trapped.id);
    assert_eq!(again.moved, 0);
    assert_eq!(s.state(), &before);
    assert_eq!(
        s.execute(Action::Back, limits(100), || false).kind,
        StopKind::HistoryExhausted
    );
}

#[test]
fn sliced_reverse_search_preserves_the_original_visit_and_budget() {
    use spoolstep::session::Progress;
    let program=compile("fn f(n){if n{return f(n-1);}return 0;} fn main(){let i=0;while i<4 {f(2);i=i+1;}return i;}").unwrap();
    let mut direct = Session::new(&program, vec![], 4096, true).unwrap();
    let mut sliced = Session::new(&program, vec![], 4096, true).unwrap();
    for s in [&mut direct, &mut sliced] {
        s.execute(Action::Continue, limits(1000), || false);
        s.add_breakpoint(1);
    }
    for _ in 0..20 {
        let expected = direct.execute(Action::ReverseContinue, limits(1000), || false);
        let mut command = sliced.begin(Action::ReverseContinue, limits(1000));
        let mut moved = 0;
        let actual = loop {
            match sliced.poll(
                &mut command,
                1,
                || false,
                |_| panic!("reverse is not a forward event"),
            ) {
                Progress::Pending(stop) => moved += stop.moved,
                Progress::Stopped(stop) => {
                    moved += stop.moved;
                    break stop;
                }
            }
        };
        assert_eq!(expected.kind, actual.kind);
        assert_eq!(expected.moved, moved);
        assert_eq!(direct.state(), sliced.state());
        if expected.kind == StopKind::HistoryExhausted {
            break;
        }
    }
}

#[test]
fn sliced_observation_emits_committed_instruction_and_same_value_store() {
    use spoolstep::session::Progress;
    let program = compile("fn main(){let a=alloc(1);store(a,0,0);return 2/0;}").unwrap();
    let mut session = Session::new(&program, vec![], 4096, true).unwrap();
    let mut command = session.begin(Action::Continue, limits(1000));
    let mut events = Vec::new();
    let stop = loop {
        match session.poll(&mut command, 2, || false, |e| events.push(e)) {
            Progress::Pending(_) => {}
            Progress::Stopped(stop) => break stop,
        }
    };
    assert!(matches!(stop.kind, StopKind::Trap(_)));
    assert_eq!(events.len() as u64, stop.step);
    assert_eq!(events.last().unwrap().step, stop.step);
    assert!(events.iter().any(|e| {
        e.store.is_some_and(|c| {
            matches!(c.location, Location::Cell { .. }) && c.before == Some(c.after)
        })
    }));
    assert!(
        matches!(session.poll(&mut command,2,||false,|_|{}),Progress::Stopped(stop) if matches!(stop.kind,StopKind::Unsupported(_)))
    );
}

#[test]
fn retained_store_position_identifies_the_completed_instruction() {
    let program = compile("fn main(){let x=1; x=1; return x;}").unwrap();
    let mut session = Session::new(&program, vec![], 4096, true).unwrap();
    session.execute(Action::Step, limits(4), || false);
    let event = session.last_store_position().unwrap();
    assert_eq!(event.step, 4);
    assert_eq!(event.pc, 3);
    assert_eq!(event.instruction.line, 1);
    assert_eq!(event.change.before, Some(Value::Integer(1)));
    assert_eq!(event.change.after, Value::Integer(1));
    session.execute(Action::Back, limits(1), || false);
    assert!(session.last_store_position().is_none());
}
