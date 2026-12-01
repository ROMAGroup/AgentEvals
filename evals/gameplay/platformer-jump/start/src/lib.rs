pub const GRAVITY: f64 = -30.0; // units/s^2
pub const JUMP_VELOCITY: f64 = 12.0; // units/s
pub const JUMP_CUT_VELOCITY: f64 = 6.0; // max upward speed once the button is released
pub const COYOTE_TIME: f64 = 0.1; // s after leaving ground where a jump still works
pub const JUMP_BUFFER: f64 = 0.1; // s a press is remembered before landing

pub struct Player {
    pub y: f64,
    pub vy: f64,
    pub grounded: bool,
}

impl Player {
    pub fn new() -> Self {
        todo!()
    }

    pub fn airborne(y: f64) -> Self {
        todo!()
    }

    pub fn update(&mut self, dt: f64, jump_pressed: bool, jump_held: bool, ground_y: Option<f64>) {
        todo!()
    }
}
