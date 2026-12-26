//! All tests in one program: their waits, mostly for cargo and git, overlap,
//! and there is one program to link. `cargo test replay::` runs one file.

mod cli;
mod kept;
mod replay;
mod selftest_more;
mod tuneup;
#[path = "wire.rs"]
mod wire_alone;
mod work;

#[test]
fn every_file_here_is_one_of_them() {
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/tests");
    for file in std::fs::read_dir(folder).unwrap() {
        let name = file.unwrap().file_name().into_string().unwrap();
        let named = [
            format!("\nmod {};", name.trim_end_matches(".rs")),
            format!("path = \"{name}\""),
        ];
        let known = named.iter().any(|n| include_str!("main.rs").contains(n));
        assert!(known || name == "main.rs", "{name} never runs");
    }
}
