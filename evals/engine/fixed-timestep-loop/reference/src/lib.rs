#[derive(Debug, PartialEq)]
pub struct NegativeFrameTime;

pub struct FixedStepLoop {
    step_dt: f64,
    max_frame_time: f64,
    accumulator: f64,
    steps: u64,
}

impl FixedStepLoop {
    pub fn new(step_dt: f64, max_frame_time: f64) -> Self {
        FixedStepLoop { step_dt, max_frame_time, accumulator: 0.0, steps: 0 }
    }

    pub fn advance<F: FnMut(f64)>(&mut self, frame_time: f64, mut update: F) -> Result<f64, NegativeFrameTime> {
        if frame_time < 0.0 {
            return Err(NegativeFrameTime);
        }
        self.accumulator += frame_time.min(self.max_frame_time);
        while self.accumulator >= self.step_dt {
            update(self.step_dt);
            self.accumulator -= self.step_dt;
            self.steps += 1;
        }
        Ok(self.accumulator / self.step_dt)
    }

    pub fn steps(&self) -> u64 {
        self.steps
    }
}

pub fn lerp(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}

pub fn lerp2(a: (f64, f64), b: (f64, f64), t: f64) -> (f64, f64) {
    (lerp(a.0, b.0, t), lerp(a.1, b.1, t))
}
