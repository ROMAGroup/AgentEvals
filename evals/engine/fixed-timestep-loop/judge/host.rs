//! Runs the answer for `proxy.rs`.
use gameloop::{FixedStepLoop, NegativeFrameTime, lerp, lerp2};
use crate::wire::{self, Locked, args, pack};

pub fn run(locked: Locked) {
    let mut loops: Vec<FixedStepLoop> = Vec::new();
    wire::serve(locked, &[], |name, a| match name {
        "new" => {
            let (step_dt, max_frame_time) = args(a);
            loops.push(FixedStepLoop::new(step_dt, max_frame_time));
            pack(loops.len() - 1)
        }
        "advance" => {
            let (i, frame_time): (usize, f64) = args(a);
            let mut steps: Vec<f64> = Vec::new();
            let end = loops[i].advance(frame_time, |dt| steps.push(dt));
            pack((steps, end.map_err(|NegativeFrameTime| ())))
        }
        "steps" => pack::<u64>(loops[args::<usize>(a)].steps()),
        "lerp" => {
            let (a, b, t) = args(a);
            pack::<f64>(lerp(a, b, t))
        }
        "lerp2" => {
            let (a, b, t) = args(a);
            pack::<(f64, f64)>(lerp2(a, b, t))
        }
        _ => unreachable!("{name}"),
    });
}
