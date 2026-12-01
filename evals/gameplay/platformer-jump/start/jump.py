GRAVITY = -30.0           # units/s^2
JUMP_VELOCITY = 12.0      # units/s
JUMP_CUT_VELOCITY = 6.0   # units/s, max upward speed once the button is released
COYOTE_TIME = 0.1         # s after leaving ground where a jump still works
JUMP_BUFFER = 0.1         # s a press is remembered before landing


class Player:
    def __init__(self):
        raise NotImplementedError

    def update(self, dt, jump_pressed, jump_held, ground_y):
        raise NotImplementedError
