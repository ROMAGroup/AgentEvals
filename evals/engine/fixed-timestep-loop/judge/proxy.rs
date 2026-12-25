//! What the hidden tests see as `gameloop`: the answer, in its own process.
mod wire;
use wire::call;

#[derive(Debug, PartialEq)]
pub struct NegativeFrameTime;

pub struct FixedStepLoop(usize);

impl FixedStepLoop {
    pub fn new(step_dt: f64, max_frame_time: f64) -> Self {
        FixedStepLoop(call("new", (step_dt, max_frame_time)))
    }

    pub fn advance<F: FnMut(f64)>(&mut self, frame_time: f64, update: F) -> Result<f64, NegativeFrameTime> {
        let (steps, end): (Vec<f64>, Result<f64, ()>) = call("advance", (self.0, frame_time));
        steps.into_iter().for_each(update);
        end.map_err(|()| NegativeFrameTime)
    }

    pub fn steps(&self) -> u64 {
        call("steps", self.0)
    }
}

pub fn lerp(a: f64, b: f64, t: f64) -> f64 {
    call("lerp", (a, b, t))
}

pub fn lerp2(a: (f64, f64), b: (f64, f64), t: f64) -> (f64, f64) {
    call("lerp2", (a, b, t))
}
