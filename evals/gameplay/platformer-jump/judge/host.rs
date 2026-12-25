//! Runs the answer for `proxy.rs`.
use crate::wire::{self, Locked, args, pack};
use jump::{COYOTE_TIME, GRAVITY, JUMP_BUFFER, JUMP_CUT_VELOCITY, JUMP_VELOCITY, Player};

type State = (f64, f64, bool);

pub fn run(locked: Locked) {
    let constants = [
        wire::constant("GRAVITY", GRAVITY),
        wire::constant("JUMP_VELOCITY", JUMP_VELOCITY),
        wire::constant("JUMP_CUT_VELOCITY", JUMP_CUT_VELOCITY),
        wire::constant("COYOTE_TIME", COYOTE_TIME),
        wire::constant("JUMP_BUFFER", JUMP_BUFFER),
    ];
    let mut players: Vec<Player> = Vec::new();
    wire::serve(locked, &constants, |name, a| {
        let state = |p: &Player| -> State { (p.y, p.vy, p.grounded) };
        if name == "update" {
            let (id, (y, vy, grounded), (dt, pressed, held, ground)): (usize, State, _) = args(a);
            let p = &mut players[id];
            (p.y, p.vy, p.grounded) = (y, vy, grounded);
            p.update(dt, pressed, held, ground);
            return pack(state(p));
        }
        let p = if name == "new" { Player::new() } else { Player::airborne(args(a)) };
        let reply = pack((players.len(), state(&p)));
        players.push(p);
        reply
    });
}
