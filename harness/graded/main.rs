//! The answer's program. Nothing of the answer's is named here, so none of it
//! can run before the program is locked down.
mod host;
mod wire;

fn main() {
    let locked = wire::lock();
    host::run(locked);
}
