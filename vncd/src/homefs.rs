//! Files in the desktop user's home for the MCP `read_file` and
//! `write_file` tools.
//!
//! Paths must stay inside the home, also after following symlinks. The
//! file system calls run with the desktop user's file system uid and gid
//! (`setfsuid`, which is per thread), so files are created as that user and
//! nothing the user cannot reach is read or written even if a path changes
//! between the check and the access.

use std::io::{Read as _, Write as _};
use std::path::{Component, Path, PathBuf};

use anyhow::{Context, Result, bail};
use nix::unistd::{Gid, Uid};

use crate::config::Config;
use crate::procs::Identity;

/// Larger files are refused for reading and writing.
pub const MAX_FILE_BYTES: usize = 8 << 20;

pub struct Home {
    root: PathBuf,
    /// `None` when the desktop user is root.
    user: Option<Identity>,
}

impl Home {
    pub fn for_desktop(cfg: &Config) -> Result<Self> {
        let user = if cfg.is_root() {
            None
        } else {
            Some(Identity::lookup(&cfg.user)?)
        };
        Ok(Self::new(cfg.home.clone(), user))
    }

    pub fn new(root: PathBuf, user: Option<Identity>) -> Self {
        Self { root, user }
    }

    /// `path` made absolute against the home, without `.` and `..`, if it
    /// lies inside the home.
    fn lexical(&self, path: &str) -> Result<PathBuf> {
        if path.is_empty() {
            bail!("empty path");
        }
        let joined = self.root.join(path);
        let mut out = PathBuf::new();
        for c in joined.components() {
            match c {
                Component::CurDir => {}
                Component::ParentDir => {
                    if !out.pop() {
                        bail!("{path:?} is outside the home {}", self.root.display());
                    }
                }
                c => out.push(c),
            }
        }
        if !out.starts_with(&self.root) || out == self.root {
            bail!("{path:?} is not a file in the home {}", self.root.display());
        }
        Ok(out)
    }

    /// Fail unless `real`, a resolved path, is inside the resolved home.
    fn check_inside(&self, path: &str, real: &Path) -> Result<()> {
        let home = self
            .root
            .canonicalize()
            .context("cannot resolve the home")?;
        if !real.starts_with(&home) {
            bail!("{path:?} leads outside the home {}", self.root.display());
        }
        Ok(())
    }

    pub fn read(&self, path: &str) -> Result<Vec<u8>> {
        let p = self.lexical(path)?;
        let _id = FsIdentity::switch(self.user.as_ref());
        let real = p
            .canonicalize()
            .with_context(|| format!("cannot open {}", p.display()))?;
        self.check_inside(path, &real)?;
        let f =
            std::fs::File::open(&real).with_context(|| format!("cannot open {}", p.display()))?;
        let meta = f.metadata()?;
        if !meta.is_file() {
            bail!("{} is not a regular file", p.display());
        }
        if meta.len() > MAX_FILE_BYTES as u64 {
            bail!(
                "{} has {} bytes, more than the limit of {MAX_FILE_BYTES}",
                p.display(),
                meta.len()
            );
        }
        let mut data = Vec::new();
        f.take(MAX_FILE_BYTES as u64 + 1).read_to_end(&mut data)?;
        if data.len() > MAX_FILE_BYTES {
            bail!(
                "{} is larger than the limit of {MAX_FILE_BYTES} bytes",
                p.display()
            );
        }
        Ok(data)
    }

    /// Write `data` to `path`, creating missing directories and replacing
    /// an existing file. Returns the absolute path.
    pub fn write(&self, path: &str, data: &[u8]) -> Result<PathBuf> {
        if data.len() > MAX_FILE_BYTES {
            bail!(
                "{} bytes is more than the limit of {MAX_FILE_BYTES}",
                data.len()
            );
        }
        let p = self.lexical(path)?;
        let _id = FsIdentity::switch(self.user.as_ref());
        // The deepest part of the path that exists must already be inside.
        let existing = p
            .ancestors()
            .find(|a| a.symlink_metadata().is_ok())
            .context("no part of the path exists")?;
        let real = existing
            .canonicalize()
            .with_context(|| format!("cannot resolve {}", existing.display()))?;
        self.check_inside(path, &real)?;
        let parent = p.parent().context("no parent directory")?;
        std::fs::create_dir_all(parent)
            .with_context(|| format!("cannot create {}", parent.display()))?;
        let real_parent = parent.canonicalize()?;
        self.check_inside(path, &real_parent)?;
        let target = match p.canonicalize() {
            Ok(real) => {
                self.check_inside(path, &real)?;
                real
            }
            Err(_) => real_parent.join(p.file_name().context("no file name")?),
        };
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(&target)
            .with_context(|| format!("cannot write {}", p.display()))?;
        f.write_all(data)
            .with_context(|| format!("cannot write {}", p.display()))?;
        Ok(p)
    }
}

/// The calling thread's file system uid and gid set to a user until drop.
pub struct FsIdentity {
    prev: Option<(Uid, Gid)>,
}

impl FsIdentity {
    pub fn switch(user: Option<&Identity>) -> Self {
        let prev = user.map(|u| {
            // The gid first: a non-root fsuid may no longer change it.
            let gid = nix::unistd::setfsgid(u.gid);
            let uid = nix::unistd::setfsuid(u.uid);
            (uid, gid)
        });
        Self { prev }
    }
}

impl Drop for FsIdentity {
    fn drop(&mut self) {
        if let Some((uid, gid)) = self.prev {
            nix::unistd::setfsuid(uid);
            nix::unistd::setfsgid(gid);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};

    fn home() -> (tempfile::TempDir, Home) {
        let dir = tempfile::tempdir().unwrap();
        let h = Home::new(dir.path().to_path_buf(), None);
        (dir, h)
    }

    #[test]
    fn round_trip_with_directories() {
        let (dir, h) = home();
        let p = h.write("a/b/c.bin", &[0, 1, 2, 255]).unwrap();
        assert_eq!(p, dir.path().join("a/b/c.bin"));
        assert_eq!(h.read("a/b/c.bin").unwrap(), vec![0, 1, 2, 255]);
        let abs = dir.path().join("a/b/c.bin");
        assert_eq!(h.read(abs.to_str().unwrap()).unwrap(), vec![0, 1, 2, 255]);
        h.write("a/b/c.bin", b"short").unwrap();
        assert_eq!(h.read("./a/x/../b/c.bin").unwrap(), b"short");
    }

    #[test]
    fn paths_outside_the_home_are_refused() {
        let (dir, h) = home();
        for p in ["/etc/passwd", "../x", "a/../../x", "", ".", "/"] {
            assert!(h.read(p).is_err(), "{p:?}");
            assert!(h.write(p, b"x").is_err(), "{p:?}");
        }
        assert!(!dir.path().parent().unwrap().join("x").exists());
    }

    #[test]
    fn symlinks_out_of_the_home_are_refused() {
        let (dir, h) = home();
        let outside = tempfile::tempdir().unwrap();
        std::fs::write(outside.path().join("secret"), b"s").unwrap();
        symlink(outside.path().join("secret"), dir.path().join("link")).unwrap();
        symlink(outside.path(), dir.path().join("dir")).unwrap();
        assert!(h.read("link").is_err());
        assert!(h.read("dir/secret").is_err());
        assert!(h.write("link", b"x").is_err());
        assert!(h.write("dir/new", b"x").is_err());
        assert!(h.write("dir/sub/new", b"x").is_err());
        assert_eq!(std::fs::read(outside.path().join("secret")).unwrap(), b"s");
        assert!(!outside.path().join("new").exists());
        assert!(!outside.path().join("sub").exists());
        // A link that stays inside is fine.
        std::fs::write(dir.path().join("real"), b"r").unwrap();
        symlink(dir.path().join("real"), dir.path().join("inner")).unwrap();
        assert_eq!(h.read("inner").unwrap(), b"r");
    }

    #[test]
    fn size_is_capped() {
        let (dir, h) = home();
        let big = vec![b'a'; MAX_FILE_BYTES + 1];
        assert!(h.write("big", &big).is_err());
        assert!(!dir.path().join("big").exists());
        std::fs::write(dir.path().join("big"), &big).unwrap();
        assert!(h.read("big").is_err());
        assert!(h.write("ok", &big[..MAX_FILE_BYTES]).is_ok());
        assert_eq!(h.read("ok").unwrap().len(), MAX_FILE_BYTES);
    }

    #[test]
    fn directories_are_not_files() {
        let (dir, h) = home();
        std::fs::create_dir(dir.path().join("d")).unwrap();
        assert!(h.read("d").is_err());
        assert!(h.read("missing").is_err());
    }

    /// Needs root, as `vncd` runs in the container.
    #[test]
    fn files_belong_to_the_desktop_user() {
        if !Uid::effective().is_root() {
            eprintln!("skipped: not root");
            return;
        }
        let nobody = Identity::lookup("nobody").unwrap();
        let (uid, gid) = (nobody.uid.as_raw(), nobody.gid.as_raw());
        let dir = tempfile::tempdir().unwrap();
        std::os::unix::fs::chown(dir.path(), Some(uid), Some(gid)).unwrap();
        let h = Home::new(dir.path().to_path_buf(), Some(nobody));
        h.write("sub/f", b"x").unwrap();
        for p in ["sub", "sub/f"] {
            let m = std::fs::metadata(dir.path().join(p)).unwrap();
            assert_eq!((m.uid(), m.gid()), (uid, gid), "{p}");
        }
        // A file the user cannot read or replace stays out of reach.
        let private = dir.path().join("private");
        std::fs::write(&private, b"root only").unwrap();
        std::fs::set_permissions(&private, std::fs::Permissions::from_mode(0o600)).unwrap();
        assert!(h.read("private").is_err());
        assert!(h.write("private", b"x").is_err());
        assert_eq!(std::fs::read(&private).unwrap(), b"root only");
        // The thread is root again afterwards.
        assert_eq!(nix::unistd::setfsuid(Uid::from_raw(0)), Uid::from_raw(0));
    }
}
