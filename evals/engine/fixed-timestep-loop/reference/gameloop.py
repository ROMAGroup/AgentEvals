class FixedStepLoop:
    def __init__(self, step_dt, max_frame_time=0.25):
        self.step_dt = step_dt
        self.max_frame_time = max_frame_time
        self.accumulator = 0.0
        self.steps = 0

    def advance(self, frame_time, update):
        if frame_time < 0:
            raise ValueError("frame_time must be >= 0")
        self.accumulator += min(frame_time, self.max_frame_time)
        while self.accumulator >= self.step_dt:
            update(self.step_dt)
            self.accumulator -= self.step_dt
            self.steps += 1
        return self.accumulator / self.step_dt


def interpolate(prev, curr, alpha):
    if isinstance(prev, tuple):
        return tuple(p + (c - p) * alpha for p, c in zip(prev, curr))
    return prev + (curr - prev) * alpha
