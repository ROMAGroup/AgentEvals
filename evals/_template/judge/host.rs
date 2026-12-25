//! Runs the answer for `proxy.rs`.
use crate::wire::{self, Locked};

pub fn run(locked: Locked) {
    wire::serve(locked, &[], |name, _args| match name {
        "todo_name" => wire::pack(solution::todo_name()),
        _ => unreachable!("{name}"),
    });
}
