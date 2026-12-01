GRAVITY = -30.0           # units/s^2
JUMP_VELOCITY = 12.0      # units/s
JUMP_CUT_VELOCITY = 6.0   # units/s, max upward speed once the button is released
COYOTE_TIME = 0.1         # s after leaving ground where a jump still works
JUMP_BUFFER = 0.1         # s a press is remembered before landing


class Player:
    def __init__(self):
        self.y = 0.0
        self.vy = 0.0
        self.grounded = True
        self.coyote = COYOTE_TIME
        self.buffer = 0.0

    def update(self, dt, jump_pressed, jump_held, ground_y):
        if jump_pressed:
            self.buffer = JUMP_BUFFER
        can_jump = self.grounded or self.coyote > 0
        if self.buffer > 0 and can_jump:
            self.vy = JUMP_VELOCITY
            self.grounded = False
            self.coyote = 0.0
            self.buffer = 0.0
        if not jump_held and self.vy > JUMP_CUT_VELOCITY:
            self.vy = JUMP_CUT_VELOCITY
        self.vy += GRAVITY * dt
        self.y += self.vy * dt
        if ground_y is not None and self.y <= ground_y:
            self.y = ground_y
            self.vy = 0.0
            self.grounded = True
            self.coyote = COYOTE_TIME
        else:
            self.grounded = False
        self.buffer = max(0.0, self.buffer - dt)
        if not self.grounded:
            self.coyote = max(0.0, self.coyote - dt)
