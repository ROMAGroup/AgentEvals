//! A folder that takes long to make, kept in memory: made once, copied for
//! each test that starts from it.

use std::fs;
use std::path::{Path, PathBuf};

/// Paths in it, with what is in the files; folders have none, and come first.
pub struct Kept(Vec<(PathBuf, Option<File>)>);

type File = (Vec<u8>, fs::Permissions);

impl Kept {
    pub fn read(root: &Path) -> Kept {
        let mut kept = Kept(Vec::new());
        kept.add(root, Path::new(""));
        kept
    }

    fn add(&mut self, root: &Path, rel: &Path) {
        self.0.push((rel.into(), None));
        for e in fs::read_dir(root.join(rel)).unwrap() {
            let e = e.unwrap();
            let rel = rel.join(e.file_name());
            if e.file_type().unwrap().is_dir() {
                self.add(root, &rel);
            } else {
                let mode = e.metadata().unwrap().permissions();
                self.0
                    .push((rel, Some((fs::read(e.path()).unwrap(), mode))));
            }
        }
    }

    pub fn write(&self, root: &Path) {
        for (rel, file) in &self.0 {
            let to = root.join(rel);
            match file {
                None => fs::create_dir_all(to).unwrap(),
                Some((bytes, mode)) => {
                    fs::write(&to, bytes).unwrap();
                    fs::set_permissions(to, mode.clone()).unwrap();
                }
            }
        }
    }
}
