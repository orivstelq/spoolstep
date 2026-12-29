use spoolstep::{Machine, Step, compile};
use std::hint::black_box;
use std::time::{Duration, Instant};

const LOOP: &str = "fn main(){let i=read(); while i {i=i+1;} return i;}";
const HEAP: &str = "fn main(){let a=alloc(4096); let i=read(); while i {let j=i%4096; store(a,j,load(a,j)+1); i=i+1;} return i;}";
const CALL: &str = "fn sum(n){if n {return n+sum(n-1);} return 0;} fn main(){let i=read(); while i {i=i+sum(40);} return i;}";
const REPS: u64 = 32;
const FORWARD: u64 = 65536;
const REVERSE: u64 = 4096;

fn rate(n: u64, elapsed: Duration) -> f64 {
    (n * REPS) as f64 / elapsed.as_secs_f64() / 1e6
}

fn main() {
    let name = std::env::args().nth(1).unwrap();
    let source = match name.as_str() {
        "loop" => LOOP,
        "heap" => HEAP,
        "call" => CALL,
        _ => panic!(),
    };
    let start = Instant::now();
    for _ in 0..4096 {
        black_box(compile(black_box(source)).unwrap());
    }
    let ns = start.elapsed().as_nanos() / 4096;
    let program = compile(source).unwrap();
    #[cfg(capture)]
    capture_cost(&program);
    let mut forward = Duration::ZERO;
    let mut reverse = Duration::ZERO;
    for _ in 0..REPS {
        let mut vm = Machine::new(&program, vec![1], REVERSE as usize).unwrap();
        let start = Instant::now();
        #[cfg(checkpoints)]
        vm.enable_checkpoints().unwrap();
        for _ in 0..FORWARD {
            assert_eq!(vm.step().unwrap(), Step::Advanced);
        }
        forward += start.elapsed();
        black_box(vm.state());
        let start = Instant::now();
        for _ in 0..REVERSE {
            assert!(vm.reverse());
        }
        reverse += start.elapsed();
        assert_eq!(vm.state().steps, FORWARD - REVERSE);
    }
    println!(
        "{name} compile_ns={ns} forward_Mips={:.3} reverse_Mips={:.3}",
        rate(FORWARD, forward),
        rate(REVERSE, reverse)
    );
    #[cfg(checkpoints)]
    {
        let mut vm = Machine::new(&program, vec![1], REVERSE as usize).unwrap();
        vm.enable_checkpoints().unwrap();
        for _ in 0..FORWARD {
            vm.step().unwrap();
        }
        let info = vm.history_info();
        println!(
            "checkpoint_bytes={} undo_bytes={} count={}",
            info.checkpoint_bytes, info.undo_bytes, info.checkpoints
        );
        let mut seek = Duration::ZERO;
        let mut restore = Duration::ZERO;
        const N: u64 = 512;
        for _ in 0..N {
            let start = Instant::now();
            let replayed = vm.seek(35839).unwrap();
            seek += start.elapsed();
            assert_eq!(replayed, 1023);
            let start = Instant::now();
            let replayed = vm.seek(FORWARD).unwrap();
            restore += start.elapsed();
            assert_eq!(replayed, 0);
        }
        println!(
            "seek_ns={} replay_Mips={:.3} exact_restore_ns={}",
            seek.as_nanos() / N as u128,
            (1023 * N) as f64 / seek.as_secs_f64() / 1e6,
            restore.as_nanos() / N as u128
        );
    }
}

#[cfg(capture)]
fn capture_cost(program: &spoolstep::Program) {
    for enabled in [false, true] {
        let mut vm = Machine::new(program, vec![1], REVERSE as usize).unwrap();
        if enabled {
            vm.enable_checkpoints().unwrap();
        }
        let mut elapsed = Duration::ZERO;
        for i in 0..544 {
            for _ in 0..1023 {
                vm.step().unwrap();
            }
            let start = Instant::now();
            vm.step().unwrap();
            let duration = start.elapsed();
            if i >= 32 {
                elapsed += duration;
            }
        }
        println!(
            "checkpoints={enabled} boundary_ns={}",
            elapsed.as_nanos() / 512
        );
    }
}
