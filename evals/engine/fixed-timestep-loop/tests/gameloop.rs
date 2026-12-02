use gameloop::*;

const STEP: f64 = 1.0 / 60.0;

struct Rng(u64);
impl Rng {
    fn uniform(&mut self, lo: f64, hi: f64) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        lo + (hi - lo) * ((self.0 % 1_000_000) as f64 / 1_000_000.0)
    }
}

#[test]
fn two_steps_at_30fps() {
    let mut l = FixedStepLoop::new(STEP, 0.25);
    let mut calls = vec![];
    l.advance(1.0 / 30.0 + 1e-9, |dt| calls.push(dt)).unwrap();
    assert_eq!(calls, vec![STEP, STEP]);
}

#[test]
fn accumulates_partial_frames() {
    let mut l = FixedStepLoop::new(STEP, 0.25);
    let mut n = 0;
    l.advance(STEP * 0.6, |_| n += 1).unwrap();
    assert_eq!(n, 0);
    l.advance(STEP * 0.6, |_| n += 1).unwrap();
    assert_eq!(n, 1);
}

#[test]
fn alpha() {
    let mut l = FixedStepLoop::new(STEP, 0.25);
    let a = l.advance(STEP * 2.25, |_| {}).unwrap();
    assert!((a - 0.25).abs() < 1e-6, "alpha {a}");
    assert_eq!(l.steps(), 2);
}

#[test]
fn alpha_range() {
    let mut rng = Rng(7);
    let mut l = FixedStepLoop::new(STEP, 0.25);
    for _ in 0..500 {
        let a = l.advance(rng.uniform(0.0, 0.05), |_| {}).unwrap();
        assert!((0.0..1.0).contains(&a), "alpha {a}");
    }
}

#[test]
fn clamps_long_frames() {
    let mut l = FixedStepLoop::new(STEP, 0.25);
    let mut n = 0;
    l.advance(5.0, |_| n += 1).unwrap();
    assert!(n == 14 || n == 15, "{n} updates");
}

#[test]
fn negative_frame_time() {
    let mut l = FixedStepLoop::new(STEP, 0.25);
    assert_eq!(l.advance(-0.01, |_| {}), Err(NegativeFrameTime));
    assert_eq!(l.steps(), 0);
}

#[test]
fn no_drift() {
    let mut rng = Rng(42);
    let mut l = FixedStepLoop::new(STEP, 0.25);
    let mut total = 0.0;
    for _ in 0..20000 {
        let ft = rng.uniform(0.001, 0.04);
        total += ft;
        l.advance(ft, |_| {}).unwrap();
    }
    assert!((l.steps() as f64 - total / STEP).abs() <= 1.0);
}

#[test]
fn steps_counter() {
    let mut l = FixedStepLoop::new(STEP, 0.25);
    let mut n = 0u64;
    for _ in 0..10 {
        l.advance(STEP * 1.5, |_| n += 1).unwrap();
    }
    assert_eq!(l.steps(), n);
}

#[test]
fn lerp_number() {
    assert!((lerp(10.0, 20.0, 0.25) - 12.5).abs() < 1e-12);
}

#[test]
fn lerp_pair() {
    assert_eq!(lerp2((0.0, 10.0), (10.0, 20.0), 0.5), (5.0, 15.0));
}
