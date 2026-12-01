class FixedStepLoop:
    def __init__(self, step_dt, max_frame_time=0.25):
        raise NotImplementedError

    def advance(self, frame_time, update):
        raise NotImplementedError


def interpolate(prev, curr, alpha):
    raise NotImplementedError
