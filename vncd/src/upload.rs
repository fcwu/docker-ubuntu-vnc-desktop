//! Files dropped onto the web client, stored in the desktop user's home.
//!
//! The body streams into a hidden temporary file, which is then hard-linked
//! to the first free name. `link` fails when the target exists, so an
//! existing file is never overwritten, not even by a concurrent upload of
//! the same name, and a partial file never shows under its real name.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use futures_util::{Stream, StreamExt};
use tokio::io::AsyncWriteExt;

const MAX_NAME_BYTES: usize = 255;
const MAX_SUFFIX: u32 = 10_000;

/// Why a file name is refused.
pub fn check_name(name: &str) -> Result<(), &'static str> {
    if name.is_empty() {
        return Err("the file name is empty");
    }
    if name == "." || name == ".." {
        return Err("the file name is not a file");
    }
    if name.contains('/') || name.contains('\0') {
        return Err("the file name contains '/' or NUL");
    }
    if name.len() > MAX_NAME_BYTES {
        return Err("the file name is longer than 255 bytes");
    }
    Ok(())
}

/// The k-th name to try: `name`, then `stem (1).ext`, `stem (2).ext`, ...
/// A leading dot does not start an extension (`.bashrc (1)`).
pub fn candidate(name: &str, k: u32) -> String {
    if k == 0 {
        return name.to_string();
    }
    match name.rfind('.').filter(|&i| i > 0) {
        Some(i) => format!("{} ({k}){}", &name[..i], &name[i..]),
        None => format!("{name} ({k})"),
    }
}

fn temp_path(dir: &Path) -> PathBuf {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    dir.join(format!(".vncd-upload-{}-{n}", std::process::id()))
}

/// Store `body` in `dir` under `name` or the first free variant of it and
/// return the name used. `owner` is the uid and gid the file gets.
pub async fn save<S, B, E>(
    dir: &Path,
    name: &str,
    body: S,
    owner: Option<(u32, u32)>,
) -> io::Result<String>
where
    S: Stream<Item = Result<B, E>>,
    B: AsRef<[u8]>,
    E: std::fmt::Display,
{
    check_name(name).map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;
    let tmp = temp_path(dir);
    let result = write_and_link(dir, name, &tmp, body, owner).await;
    let _ = tokio::fs::remove_file(&tmp).await;
    result
}

async fn write_and_link<S, B, E>(
    dir: &Path,
    name: &str,
    tmp: &Path,
    body: S,
    owner: Option<(u32, u32)>,
) -> io::Result<String>
where
    S: Stream<Item = Result<B, E>>,
    B: AsRef<[u8]>,
    E: std::fmt::Display,
{
    let mut file = tokio::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o644)
        .open(tmp)
        .await?;
    let mut body = std::pin::pin!(body);
    while let Some(chunk) = body.next().await {
        let chunk =
            chunk.map_err(|e| io::Error::new(io::ErrorKind::ConnectionAborted, e.to_string()))?;
        file.write_all(chunk.as_ref()).await?;
    }
    file.flush().await?;
    drop(file);
    if let Some((uid, gid)) = owner {
        std::os::unix::fs::chown(tmp, Some(uid), Some(gid))?;
    }
    for k in 0..=MAX_SUFFIX {
        let candidate = candidate(name, k);
        if candidate.len() > MAX_NAME_BYTES {
            break;
        }
        match tokio::fs::hard_link(tmp, dir.join(&candidate)).await {
            Ok(()) => return Ok(candidate),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "no free file name left",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chunks(parts: &[&'static str]) -> impl Stream<Item = Result<&'static [u8], String>> {
        futures_util::stream::iter(parts.iter().map(|p| Ok(p.as_bytes())).collect::<Vec<_>>())
    }

    fn entries(dir: &Path) -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        v.sort();
        v
    }

    #[test]
    fn names() {
        assert!(check_name("report.pdf").is_ok());
        assert!(check_name(".bashrc").is_ok());
        assert!(check_name("中文 檔名.txt").is_ok());
        for bad in ["", ".", "..", "../etc/passwd", "a/b", "a\0b"] {
            assert!(check_name(bad).is_err(), "{bad:?}");
        }
        assert!(check_name(&"a".repeat(255)).is_ok());
        assert!(check_name(&"a".repeat(256)).is_err());
    }

    #[test]
    fn candidates() {
        assert_eq!(candidate("notes.txt", 0), "notes.txt");
        assert_eq!(candidate("notes.txt", 1), "notes (1).txt");
        assert_eq!(candidate("archive.tar.gz", 2), "archive.tar (2).gz");
        assert_eq!(candidate("Makefile", 1), "Makefile (1)");
        assert_eq!(candidate(".bashrc", 1), ".bashrc (1)");
    }

    #[tokio::test]
    async fn stores_and_never_overwrites() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path();
        let name = save(p, "notes.txt", chunks(&["hel", "lo"]), None)
            .await
            .unwrap();
        assert_eq!(name, "notes.txt");
        assert_eq!(
            std::fs::read_to_string(p.join("notes.txt")).unwrap(),
            "hello"
        );

        let name = save(p, "notes.txt", chunks(&["second"]), None)
            .await
            .unwrap();
        assert_eq!(name, "notes (1).txt");
        let name = save(p, "notes.txt", chunks(&["third"]), None)
            .await
            .unwrap();
        assert_eq!(name, "notes (2).txt");
        assert_eq!(
            std::fs::read_to_string(p.join("notes.txt")).unwrap(),
            "hello"
        );
        assert_eq!(
            std::fs::read_to_string(p.join("notes (1).txt")).unwrap(),
            "second"
        );
        assert_eq!(entries(p), ["notes (1).txt", "notes (2).txt", "notes.txt"]);

        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(p.join("notes.txt"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777 & !0o644, 0, "no bits beyond 0644: {mode:o}");
    }

    #[tokio::test]
    async fn aborted_upload_leaves_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let body = futures_util::stream::iter(vec![
            Ok(b"part".as_slice()),
            Err("client went away".to_string()),
        ]);
        let err = save(dir.path(), "big.iso", body, None).await.unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::ConnectionAborted);
        assert!(entries(dir.path()).is_empty());
    }

    #[tokio::test]
    async fn refuses_bad_names() {
        let dir = tempfile::tempdir().unwrap();
        let err = save(dir.path(), "../x", chunks(&["x"]), None)
            .await
            .unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
        assert!(entries(dir.path()).is_empty());
    }
}
