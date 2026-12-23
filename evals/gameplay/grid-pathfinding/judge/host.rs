//! Runs the answer for `proxy.rs`.
use crate::wire::{self, Locked};

pub fn run(locked: Locked) {
    wire::serve(locked, &[], |_, a| {
        let (grid, start, goal): (Vec<String>, _, _) = wire::args(a);
        let grid: Vec<&str> = grid.iter().map(|row| row.as_str()).collect();
        wire::pack::<Option<Vec<(usize, usize)>>>(pathfind::find_path(&grid, start, goal))
    });
}
