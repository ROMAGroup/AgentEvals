//! What the hidden tests see as `solution`: the same public names, each
//! passed on to the answer in its own process.
mod wire;

pub fn todo_name() {
    wire::call("todo_name", ())
}
