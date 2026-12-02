#[derive(Debug, PartialEq)]
pub struct NegativeFrameTime;

pub struct FixedStepLoop {}

impl FixedStepLoop {
    pub fn new(step_dt: f64, max_frame_time: f64) -> Self {
        todo!()
    }

    pub fn advance<F: FnMut(f64)>(&mut self, frame_time: f64, update: F) -> Result<f64, NegativeFrameTime> {
        todo!()
    }

    pub fn steps(&self) -> u64 {
        todo!()
    }
}

pub fn lerp(a: f64, b: f64, t: f64) -> f64 {
    todo!()
}

pub fn lerp2(a: (f64, f64), b: (f64, f64), t: f64) -> (f64, f64) {
    todo!()
}
