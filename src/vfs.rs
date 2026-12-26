// The one folder a program can touch. On a computer it's a real folder. In
// LobstackOS's browser preview, and in every test, it's held in memory, so
// nothing real can change.
use std::collections::BTreeMap;
use std::io;
use std::path::PathBuf;

/// Paths are relative, use '/', and have already been checked by the runtime.
pub enum Fs {
    Disk(PathBuf),
    /// The files, and how many times one has changed.
    Mem(BTreeMap<String, String>, u64),
}

impl From<PathBuf> for Fs {
    fn from(p: PathBuf) -> Fs {
        Fs::Disk(p)
    }
}

fn missing() -> io::Error {
    io::Error::new(io::ErrorKind::NotFound, "No such file or directory")
}

impl Fs {
    pub fn mem() -> Fs {
        Fs::Mem(BTreeMap::new(), 0)
    }

    /// Where a path really leads once links are followed, relative to the
    /// folder. None means it leads outside.
    pub fn real(&self, p: &str) -> Option<String> {
        let Fs::Disk(root) = self else { return Some(p.to_string()) };
        let root = root.canonicalize().ok()?;
        let mut at = root.join(p);
        let mut rest: Vec<String> = Vec::new();
        loop {
            // symlink_metadata sees a link that points at nothing, which exists() doesn't.
            if at.symlink_metadata().is_ok() {
                let real = at.canonicalize().ok()?;
                let mut out: Vec<String> = real.strip_prefix(&root).ok()?.components().map(|c| c.as_os_str().to_string_lossy().to_string()).collect();
                out.extend(rest.into_iter().rev());
                return Some(out.join("/"));
            }
            rest.push(at.file_name()?.to_string_lossy().to_string());
            at = at.parent()?.to_path_buf();
        }
    }

    /// The place on disk, unless a link takes it out of the folder. Everything goes through here.
    fn at(&self, p: &str) -> io::Result<PathBuf> {
        match self {
            Fs::Disk(r) if self.real(p).is_some() => Ok(r.join(p)),
            _ => Err(io::Error::new(io::ErrorKind::PermissionDenied, "it leads outside this folder")),
        }
    }

    pub fn names(&self, dir: &str) -> io::Result<Vec<String>> {
        match self {
            Fs::Disk(_) => Ok(std::fs::read_dir(self.at(dir)?)?.filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().to_string()).collect()),
            Fs::Mem(m, _) => {
                let pre = if dir.is_empty() { String::new() } else { format!("{}/", dir) };
                let mut out: Vec<String> = m.keys().filter_map(|k| k.strip_prefix(&pre)).map(|r| r.split('/').next().unwrap_or("").to_string()).collect();
                out.dedup();
                if out.is_empty() && !dir.is_empty() { Err(missing()) } else { Ok(out) }
            }
        }
    }

    pub fn read(&self, p: &str) -> io::Result<String> {
        match self {
            Fs::Disk(_) => std::fs::read_to_string(self.at(p)?),
            Fs::Mem(m, _) => m.get(p).cloned().ok_or_else(missing),
        }
    }

    pub fn exists(&self, p: &str) -> bool {
        match self {
            Fs::Disk(_) => self.at(p).is_ok_and(|a| a.exists()),
            Fs::Mem(m, _) => m.contains_key(p) || m.keys().any(|k| k.starts_with(&format!("{}/", p))),
        }
    }

    /// Writes a file, making its folder if it needs one.
    pub fn write(&mut self, p: &str, s: &str) -> io::Result<()> {
        match self {
            Fs::Disk(_) => {
                let at = self.at(p)?;
                if let Some(d) = at.parent() {
                    std::fs::create_dir_all(d)?;
                }
                std::fs::write(at, s)
            }
            Fs::Mem(m, n) => {
                *n += 1;
                m.insert(p.to_string(), s.to_string());
                Ok(())
            }
        }
    }

    pub fn append(&mut self, p: &str, s: &str) -> io::Result<()> {
        match self {
            Fs::Disk(_) => {
                use std::io::Write;
                let at = self.at(p)?;
                if let Some(d) = at.parent() {
                    std::fs::create_dir_all(d)?;
                }
                std::fs::OpenOptions::new().create(true).append(true).open(at)?.write_all(s.as_bytes())
            }
            Fs::Mem(m, n) => {
                *n += 1;
                m.entry(p.to_string()).or_default().push_str(s);
                Ok(())
            }
        }
    }

    pub fn remove(&mut self, p: &str) -> io::Result<()> {
        match self {
            Fs::Disk(_) => std::fs::remove_file(self.at(p)?),
            Fs::Mem(m, n) => {
                *n += 1;
                m.remove(p).map(|_| ()).ok_or_else(missing)
            }
        }
    }

    /// Goes up whenever a file held in memory changes.
    #[allow(dead_code)]
    pub fn changes(&self) -> u64 {
        match self {
            Fs::Disk(_) => 0,
            Fs::Mem(_, n) => *n,
        }
    }

    /// Everything in memory, for the browser preview to show.
    #[allow(dead_code)]
    pub fn dump(&self) -> Vec<(String, String)> {
        match self {
            Fs::Disk(_) => vec![],
            Fs::Mem(m, _) => m.iter().map(|(k, v)| (k.clone(), v.clone())).collect(),
        }
    }
}
