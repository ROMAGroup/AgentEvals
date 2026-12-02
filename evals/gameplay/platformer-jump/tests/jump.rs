use jump::*;

const DT: f64 = 1.0 / 60.0;

fn simulate(
    frames: usize,
    presses: &[usize],
    held: impl Fn(usize) -> bool,
    ground: impl Fn(usize) -> Option<f64>,
) -> (Player, Vec<f64>) {
    let mut p = Player::new();
    let mut ys = Vec::new();
    for f in 0..frames {
        p.update(DT, presses.contains(&f), held(f), ground(f));
        ys.push(p.y);
    }
    (p, ys)
}

fn max(v: &[f64]) -> f64 {
    v.iter().cloned().fold(f64::MIN, f64::max)
}

#[test]
fn constants_unchanged() {
    assert_eq!(
        (GRAVITY, JUMP_VELOCITY, JUMP_CUT_VELOCITY, COYOTE_TIME, JUMP_BUFFER),
        (-30.0, 12.0, 6.0, 0.1, 0.1)
    );
}

#[test]
fn initial_state() {
    let p = Player::new();
    assert_eq!((p.y, p.vy, p.grounded), (0.0, 0.0, true));
}

#[test]
fn standing_still_stays_on_ground() {
    let (p, ys) = simulate(120, &[], |_| false, |_| Some(0.0));
    assert!(p.grounded);
    assert!(ys.iter().all(|&y| y == 0.0));
}

#[test]
fn full_jump_apex() {
    let (_, ys) = simulate(120, &[0], |_| true, |_| Some(0.0));
    assert!((max(&ys) - 2.3).abs() < 0.1, "apex {}", max(&ys));
}

#[test]
fn full_jump_lands_on_time() {
    let (p, ys) = simulate(120, &[0], |_| true, |_| Some(0.0));
    let land = (1..ys.len()).find(|&i| ys[i] == 0.0).unwrap();
    assert!((45..=47).contains(&land), "landed on frame {land}");
    assert!(p.grounded);
}

#[test]
fn tap_jump_is_lower() {
    let (_, full) = simulate(120, &[0], |_| true, |_| Some(0.0));
    let (_, tap) = simulate(120, &[0], |f| f < 3, |_| Some(0.0));
    assert!(max(&tap) < max(&full) * 0.6);
    assert!(max(&tap) > 0.5);
}

#[test]
fn no_double_jump() {
    let (_, ys) = simulate(120, &[0, 20], |_| true, |_| Some(0.0));
    let (_, single) = simulate(120, &[0], |_| true, |_| Some(0.0));
    assert_eq!(ys, single);
}

#[test]
fn coyote_jump_allowed() {
    let (mut p, _) = simulate(5, &[], |_| false, |f| if f >= 1 { None } else { Some(0.0) });
    p.update(DT, true, true, None);
    assert!(p.vy > 10.0);
}

#[test]
fn coyote_expires() {
    let (mut p, _) = simulate(10, &[], |_| false, |f| if f >= 1 { None } else { Some(0.0) });
    p.update(DT, true, true, None);
    assert!(p.vy < 0.0);
}

#[test]
fn jump_buffer_on_landing() {
    let mut p = Player::airborne(1.0);
    let mut land_frame = 0;
    for f in 0..60 {
        p.update(DT, false, true, Some(0.0));
        if p.grounded {
            land_frame = f + 1;
            break;
        }
    }
    let mut p2 = Player::airborne(1.0);
    let mut jumped = false;
    for f in 0..land_frame + 3 {
        p2.update(DT, f + 4 == land_frame, true, Some(0.0));
        jumped |= p2.vy > 10.0;
    }
    assert!(jumped);
}

#[test]
fn buffer_expires() {
    let mut p = Player::airborne(3.0);
    let mut f = 0;
    loop {
        p.update(DT, f == 5, true, Some(0.0));
        f += 1;
        if p.grounded {
            break;
        }
    }
    for _ in 0..5 {
        p.update(DT, false, true, Some(0.0));
    }
    assert!(p.grounded);
    assert_eq!(p.y, 0.0);
}

#[test]
fn lands_on_raised_ground() {
    let (p, _) = simulate(120, &[0], |_| true, |f| Some(if f > 30 { 1.0 } else { 0.0 }));
    assert_eq!(p.y, 1.0);
    assert!(p.grounded);
}
