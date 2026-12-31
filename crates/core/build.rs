//! Names this build by a hash of the sources next to it. They decide which
//! records can be read, see `Store::read_again`.
use std::{
    fs,
    hash::{DefaultHasher, Hash, Hasher},
    path::{Path, PathBuf},
};

fn files(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.is_dir() { files(&p, out) } else { out.push(p) }
    }
}

fn main() {
    println!("cargo::rerun-if-changed=src");
    let mut all = vec![];
    files(Path::new("src"), &mut all);
    all.sort();
    let mut h = DefaultHasher::new();
    for p in all {
        fs::read(&p).unwrap().hash(&mut h);
        p.hash(&mut h);
    }
    println!("cargo::rustc-env=OPENNOTE_BUILD={:016x}", h.finish());
}
