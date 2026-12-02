pub const GRAVITY: f64 = -30.0; // units/s^2
pub const JUMP_VELOCITY: f64 = 12.0; // units/s
pub const JUMP_CUT_VELOCITY: f64 = 6.0; // max upward speed once the button is released
pub const COYOTE_TIME: f64 = 0.1; // s after leaving ground where a jump still works
pub const JUMP_BUFFER: f64 = 0.1; // s a press is remembered before landing

pub struct Player {
    pub y: f64,
    pub vy: f64,
    pub grounded: bool,
    coyote: f64,
    buffer: f64,
}

impl Default for Player {
    fn default() -> Self {
        Self::new()
    }
}

impl Player {
    pub fn new() -> Self {
        Player { y: 0.0, vy: 0.0, grounded: true, coyote: COYOTE_TIME, buffer: 0.0 }
    }

    pub fn airborne(y: f64) -> Self {
        Player { y, vy: 0.0, grounded: false, coyote: 0.0, buffer: 0.0 }
    }

    pub fn update(&mut self, dt: f64, jump_pressed: bool, jump_held: bool, ground_y: Option<f64>) {
        if jump_pressed {
            self.buffer = JUMP_BUFFER;
        }
        let can_jump = self.grounded || self.coyote > 0.0;
        if self.buffer > 0.0 && can_jump {
            self.vy = JUMP_VELOCITY;
            self.grounded = false;
            self.coyote = 0.0;
            self.buffer = 0.0;
        }
        if !jump_held && self.vy > JUMP_CUT_VELOCITY {
            self.vy = JUMP_CUT_VELOCITY;
        }
        self.vy += GRAVITY * dt;
        self.y += self.vy * dt;
        match ground_y {
            Some(g) if self.y <= g => {
                self.y = g;
                self.vy = 0.0;
                self.grounded = true;
                self.coyote = COYOTE_TIME;
            }
            _ => self.grounded = false,
        }
        self.buffer = (self.buffer - dt).max(0.0);
        if !self.grounded {
            self.coyote = (self.coyote - dt).max(0.0);
        }
    }
}
