// Where Astac's capabilities keep things. On a computer: the real folder the program was given.
// In LobstackOS's browser preview (wasm): an in-memory folder that LobstackOS fills before a run.
use std::io;
use std::path::{Path, PathBuf};

#[cfg(not(target_arch = "wasm32"))]
mod imp {
    use super::*;
    use std::io::Write;
    pub fn names(dir: &Path) -> io::Result<Vec<String>> {
        Ok(std::fs::read_dir(dir)?.filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().to_string()).collect())
    }
    pub fn read(p: &Path) -> io::Result<String> { std::fs::read_to_string(p) }
    pub fn exists(p: &Path) -> bool { p.exists() }
    pub fn mkdirs(d: &Path) -> io::Result<()> { std::fs::create_dir_all(d) }
    pub fn write(p: &Path, s: &str) -> io::Result<()> { std::fs::write(p, s) }
    pub fn remove(p: &Path) -> io::Result<()> { std::fs::remove_file(p) }
    pub fn append(p: &Path, s: &str) -> io::Result<()> { std::fs::OpenOptions::new().create(true).append(true).open(p)?.write_all(s.as_bytes()) }
    #[allow(dead_code)]
    pub fn reset() {}
    #[allow(dead_code)]
    pub fn dump() -> Vec<(PathBuf, String)> { vec![] }
}

#[cfg(target_arch = "wasm32")]
mod imp {
    use super::*;
    use std::cell::RefCell;
    use std::collections::BTreeMap;
    thread_local! { pub static FS: RefCell<BTreeMap<PathBuf, String>> = RefCell::new(BTreeMap::new()); }
    fn nf() -> io::Error { io::Error::new(io::ErrorKind::NotFound, "No such file or directory") }
    pub fn names(dir: &Path) -> io::Result<Vec<String>> {
        FS.with(|f| {
            let f = f.borrow();
            let mut out: Vec<String> = f.keys().filter_map(|k| k.strip_prefix(dir).ok()).filter_map(|r| r.components().next()).map(|c| c.as_os_str().to_string_lossy().to_string()).collect();
            out.dedup();
            if out.is_empty() && !f.keys().any(|k| k.starts_with(dir)) { Err(nf()) } else { Ok(out) }
        })
    }
    pub fn read(p: &Path) -> io::Result<String> { FS.with(|f| f.borrow().get(p).cloned().ok_or_else(nf)) }
    pub fn exists(p: &Path) -> bool { FS.with(|f| { let f = f.borrow(); f.contains_key(p) || f.keys().any(|k| k.starts_with(p)) }) }
    pub fn mkdirs(_: &Path) -> io::Result<()> { Ok(()) }
    pub fn write(p: &Path, s: &str) -> io::Result<()> { FS.with(|f| { f.borrow_mut().insert(p.to_path_buf(), s.to_string()); }); Ok(()) }
    pub fn remove(p: &Path) -> io::Result<()> { FS.with(|f| f.borrow_mut().remove(p).map(|_| ()).ok_or_else(nf)) }
    pub fn append(p: &Path, s: &str) -> io::Result<()> { FS.with(|f| { f.borrow_mut().entry(p.to_path_buf()).or_default().push_str(s); }); Ok(()) }
    pub fn reset() { FS.with(|f| f.borrow_mut().clear()); }
    pub fn dump() -> Vec<(PathBuf, String)> { FS.with(|f| f.borrow().iter().map(|(k, v)| (k.clone(), v.clone())).collect()) }
}

pub use imp::*;
#[allow(dead_code)]
pub fn paths(dir: &Path) -> Vec<PathBuf> { names(dir).unwrap_or_default().into_iter().map(|n| dir.join(n)).collect() }
