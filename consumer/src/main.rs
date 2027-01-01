//! Independent example application. Host validation and arithmetic are separate
//! from the VM. The recorded tape is only the already validated rule input.
use spoolstep::portable::{self, Plan};
use spoolstep::session::{Action, DEFAULT_HISTORY, Limits, Progress, Session, StopKind};
use spoolstep::{Location, Value, compile};
use std::fs::File;
use std::path::Path;

const CORRECT: &str = include_str!("../rules/shipping.spool");
const FAULTY: &str = include_str!("../rules/shipping-faulty.spool");

#[derive(Clone, Copy, Debug)]
struct Order {
    subtotal_cents: i64,
    shipping_cents: i64,
    member_flag: i64,
}
#[derive(Debug, PartialEq, Eq)]
struct Expected {
    qualifies: i64,
    discount: i64,
    total: Option<i64>,
}

impl Order {
    fn validate(self) -> Result<Self, &'static str> {
        if self.subtotal_cents < 0 || self.shipping_cents < 0 || !matches!(self.member_flag, 0 | 1)
        {
            return Err("amounts must be nonnegative and member_flag must be 0 or 1");
        }
        Ok(self)
    }
    fn tape(self) -> Vec<i64> {
        vec![self.subtotal_cents, self.shipping_cents, self.member_flag]
    }
    /// Host oracle using independent arithmetic and tier selection. Division
    /// floors nonnegative cents; i128 detects out-of-range totals independently.
    fn oracle(self) -> Result<Expected, &'static str> {
        let order = self.validate()?;
        let tier = match (order.subtotal_cents, order.member_flag) {
            (10000.., _) => 2,
            (5000.., 1) => 4,
            _ => 0,
        };
        let discount = if tier == 0 {
            0
        } else {
            order.shipping_cents / tier
        };
        let total = i64::try_from(
            i128::from(order.subtotal_cents) + i128::from(order.shipping_cents)
                - i128::from(discount),
        )
        .ok();
        Ok(Expected {
            qualifies: i64::from(tier == 2),
            discount,
            total,
        })
    }
}

#[derive(Debug)]
struct Decision {
    step: u64,
    line: usize,
    pc: usize,
    actual: i64,
}
#[derive(Debug)]
struct Observed {
    decision: Decision,
    discount: i64,
    total: Option<i64>,
    trap: Option<String>,
}
fn evaluate(source: &str, order: Order) -> Result<Observed, Box<dyn std::error::Error>> {
    let order = order.validate()?;
    let program = compile(source)?;
    let function = program
        .functions()
        .iter()
        .position(|f| f.name == "main")
        .ok_or("missing main")?;
    let slot = program.functions()[function]
        .locals
        .iter()
        .position(|name| name == "qualifies")
        .ok_or("missing decision local")?;
    let mut session = Session::new(&program, order.tape(), DEFAULT_HISTORY, true)?;
    let mut cursor = session.begin(
        Action::Continue,
        Limits {
            instructions: 10_000,
            replay: 0,
        },
    );
    let mut decision = None;
    let stopped = loop {
        match session.poll(
            &mut cursor,
            128,
            || false,
            |event| {
                if let Some(store) = event.store {
                    if store.location == (Location::Local { function, slot }) && decision.is_none()
                    {
                        if let Value::Integer(actual) = store.after {
                            decision = Some(Decision {
                                step: event.step,
                                line: event.instruction.line,
                                pc: event.pc,
                                actual,
                            });
                        }
                    }
                }
            },
        ) {
            Progress::Pending(_) => {}
            Progress::Stopped(stop) => break stop,
        }
    };
    let (total, trap) = match stopped.kind {
        StopKind::Halt(Value::Integer(total)) => (Some(total), None),
        StopKind::Trap(error) => (None, Some(error.message)),
        other => return Err(format!("unexpected stop {other:?}").into()),
    };
    let [Value::Integer(discount)] = session.state().transcript.as_slice() else {
        return Err("expected one discount emission".into());
    };
    Ok(Observed {
        decision: decision.ok_or("missing first decision")?,
        discount: *discount,
        total,
        trap,
    })
}
fn order(subtotal_cents: i64, shipping_cents: i64, member_flag: i64) -> Order {
    Order {
        subtotal_cents,
        shipping_cents,
        member_flag,
    }
}
fn verify_cases() -> Result<(), Box<dyn std::error::Error>> {
    let cases = [
        order(0, 0, 0),
        order(0, 901, 1),
        order(4999, 901, 1),
        order(5000, 901, 1),
        order(9999, 901, 0),
        order(10_000, 901, 0),
        order(10_001, 901, 0),
        order(i64::MAX, 2, 1),
        order(i64::MAX, 0, 1),
    ];
    for (i, input) in cases.into_iter().enumerate() {
        let expected = input.oracle()?;
        let observed = evaluate(CORRECT, input)?;
        assert_eq!(expected.qualifies, observed.decision.actual, "case {i}");
        assert_eq!(expected.discount, observed.discount, "case {i}");
        assert_eq!(expected.total, observed.total, "case {i}");
        // A checked total overflow must be a VM trap, rather than a wrapped result.
        if expected.total.is_none() {
            assert_eq!(observed.trap.as_deref(), Some("integer overflow"));
        } else {
            assert!(observed.trap.is_none());
        }
        println!("corrected case {i}: {expected:?}");
    }
    for invalid in [order(-1, 0, 0), order(0, -1, 0), order(0, 0, 2)] {
        assert!(invalid.oracle().is_err());
        assert!(evaluate(CORRECT, invalid).is_err());
    }
    println!("3 invalid orders rejected by host validation");
    Ok(())
}
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args_os().skip(1);
    let recipe = match args.next() {
        None => None,
        Some(arg) if arg == "--export" => Some(args.next().ok_or("--export requires a new path")?),
        _ => return Err("usage: shipping-rule-consumer [--export RECIPE]".into()),
    };
    if args.next().is_some() {
        return Err("unexpected argument".into());
    }
    verify_cases()?;
    let input = order(10_000, 901, 0);
    let expected = input.oracle()?;
    let faulty = evaluate(FAULTY, input)?;
    assert_ne!(faulty.decision.actual, expected.qualifies);
    assert_ne!(faulty.total, expected.total);
    println!(
        "faulty threshold: line {}, pc {}, step {}, decision {} expected {}, total {:?} expected {:?}",
        faulty.decision.line,
        faulty.decision.pc,
        faulty.decision.step,
        faulty.decision.actual,
        expected.qualifies,
        faulty.total,
        expected.total
    );
    if let Some(path) = recipe {
        let plan = Plan {
            source: FAULTY.into(),
            input: input.tape(),
            steps: faulty.decision.step,
            history: DEFAULT_HISTORY,
            checkpoints: true,
            breakpoints: vec![],
            samples: vec![],
        };
        let recipe = portable::record(&plan, false, false)?;
        portable::write_recipe(&recipe, File::create_new(Path::new(&path))?)?;
        println!("recorded first wrong decision for verification");
    }
    Ok(())
}
