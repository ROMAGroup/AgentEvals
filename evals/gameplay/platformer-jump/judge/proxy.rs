//! What the hidden tests see as `jump`: the answer, in its own process.
mod wire;
use wire::call;

include!("constants.rs"); // the answer's constants, written by the grader

pub struct Player {
    pub y: f64,
    pub vy: f64,
    pub grounded: bool,
    id: usize,
}

type State = (f64, f64, bool);

impl Player {
    fn from((id, (y, vy, grounded)): (usize, State)) -> Self {
        Player { y, vy, grounded, id }
    }

    pub fn new() -> Self {
        Self::from(call("new", ()))
    }

    pub fn airborne(y: f64) -> Self {
        Self::from(call("airborne", y))
    }

    pub fn update(&mut self, dt: f64, jump_pressed: bool, jump_held: bool, ground_y: Option<f64>) {
        let state = (self.y, self.vy, self.grounded);
        let input = (dt, jump_pressed, jump_held, ground_y);
        (self.y, self.vy, self.grounded) = call("update", (self.id, state, input));
    }
}
