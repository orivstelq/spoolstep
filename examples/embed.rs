//! Drive Spoolstep without parsing terminal output.
use spoolstep::session::{
    Action, DEFAULT_HISTORY, DEFAULT_REPLAY_BUDGET, Limits, Session, StopKind,
};
use spoolstep::{Location, Value, compile};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let program = compile("fn main(){let n=read();n=n+1;return emit(n);}")?;
    let mut session = Session::new(&program, vec![6], DEFAULT_HISTORY, true)?;
    session
        .add_watch(Location::Local {
            function: 0,
            slot: 0,
        })
        .unwrap();
    let limits = Limits {
        instructions: 100,
        replay: DEFAULT_REPLAY_BUDGET,
    };
    let stopped = session.execute(Action::Continue, limits, || false);
    assert!(matches!(stopped.kind, StopKind::Watch { .. }));
    let handle = session.frame_handle(0).unwrap();
    assert_eq!(
        session.inspect_frame(handle).unwrap().locals[0],
        Some(Value::Integer(6))
    );

    // Passing a callback allows a host to interrupt an execution command.
    session.remove_watch(Location::Local {
        function: 0,
        slot: 0,
    });
    let finished = session.execute(Action::Continue, limits, || false);
    assert_eq!(finished.kind, StopKind::Halt(Value::Integer(7)));
    assert!(session.inspect_frame(handle).is_none());
    assert_eq!(session.state().transcript, [Value::Integer(7)]);

    let rewound = session.execute(Action::Seek(stopped.step), limits, || false);
    assert_eq!(rewound.kind, StopKind::Completed);
    assert_eq!(session.state().frames[0].locals[0], Some(Value::Integer(6)));
    println!(
        "Session {} restored step {}",
        rewound.id.session.get(),
        rewound.step
    );
    Ok(())
}
