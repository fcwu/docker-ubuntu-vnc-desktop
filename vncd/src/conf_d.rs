//! Extra programs from supervisord-style `[program:x]` sections.
//!
//! The previous image ran supervisord, and users added programs by dropping
//! `*.conf` files into `/etc/supervisor/conf.d/`. This module reads the
//! subset of that format that matters for a desktop container.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use tracing::warn;

use crate::config::DISPLAY;
use crate::programs::ProgramSpec;

pub fn load_dir(dir: &Path) -> Vec<ProgramSpec> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = entries
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|e| e == "conf"))
        .collect();
    files.sort();
    let mut out = Vec::new();
    for f in files {
        match std::fs::read_to_string(&f)
            .map_err(anyhow::Error::from)
            .and_then(|s| parse(&s))
        {
            Ok(mut v) => out.append(&mut v),
            Err(e) => warn!("ignoring {}: {e:#}", f.display()),
        }
    }
    out
}

pub fn parse(text: &str) -> Result<Vec<ProgramSpec>> {
    let mut out = Vec::new();
    let mut current: Option<(String, Vec<(String, String)>)> = None;
    for (n, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with(';') || line.starts_with('#') {
            continue;
        }
        if let Some(section) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            if let Some((name, kv)) = current.take() {
                out.push(build(&name, &kv)?);
            }
            current = section
                .trim()
                .strip_prefix("program:")
                .map(|name| (name.trim().to_string(), Vec::new()));
            if current.is_none() {
                warn!("ignoring section [{section}]: only [program:x] is supported");
            }
            continue;
        }
        let Some((_, kv)) = current.as_mut() else {
            continue;
        };
        let (k, v) = line
            .split_once('=')
            .with_context(|| format!("line {}: expected key=value", n + 1))?;
        // supervisord treats " ;" as an inline comment.
        let v = v.split(" ;").next().unwrap_or("").trim();
        kv.push((k.trim().to_string(), v.to_string()));
    }
    if let Some((name, kv)) = current {
        out.push(build(&name, &kv)?);
    }
    Ok(out)
}

fn build(name: &str, kv: &[(String, String)]) -> Result<ProgramSpec> {
    let mut spec = ProgramSpec {
        name: name.to_string(),
        argv: Vec::new(),
        user: None,
        env: vec![("DISPLAY".into(), DISPLAY.into())],
        directory: None,
        priority: 999,
        x_group: false,
        autostart: true,
        ready_path: None,
        cleanup: Vec::new(),
    };
    for (k, v) in kv {
        match k.as_str() {
            "command" => {
                spec.argv =
                    shell_words::split(v).with_context(|| format!("[program:{name}] command"))?
            }
            "user" => spec.user = Some(v.clone()).filter(|u| u != "root"),
            "directory" => spec.directory = Some(PathBuf::from(v)),
            "priority" => {
                spec.priority = v
                    .parse()
                    .with_context(|| format!("[program:{name}] priority"))?
            }
            "autostart" => spec.autostart = parse_bool(v)?,
            "environment" => spec.env.extend(parse_environment(v)?),
            other => warn!("[program:{name}] ignoring unsupported key {other:?}"),
        }
    }
    if spec.argv.is_empty() {
        bail!("[program:{name}] has no command");
    }
    if let Some(u) = &spec.user {
        if !spec.env.iter().any(|(k, _)| k == "HOME") {
            spec.env.push(("HOME".into(), format!("/home/{u}")));
        }
        spec.env.push(("USER".into(), u.clone()));
    }
    Ok(spec)
}

fn parse_bool(v: &str) -> Result<bool> {
    match v.to_ascii_lowercase().as_str() {
        "true" | "yes" | "on" | "1" => Ok(true),
        "false" | "no" | "off" | "0" => Ok(false),
        _ => bail!("expected a boolean, got {v:?}"),
    }
}

/// `KEY="value",KEY2=value2` with commas allowed inside quotes.
fn parse_environment(v: &str) -> Result<Vec<(String, String)>> {
    let mut out = Vec::new();
    let mut parts = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    for c in v.chars() {
        match (c, quote) {
            ('"' | '\'', None) => {
                quote = Some(c);
                cur.push(c);
            }
            (c, Some(q)) if c == q => {
                quote = None;
                cur.push(c);
            }
            (',', None) => parts.push(std::mem::take(&mut cur)),
            _ => cur.push(c),
        }
    }
    if quote.is_some() {
        bail!("unterminated quote in environment");
    }
    parts.push(cur);
    for p in parts.iter().map(|p| p.trim()).filter(|p| !p.is_empty()) {
        let (k, val) = p
            .split_once('=')
            .with_context(|| format!("bad environment entry {p:?}"))?;
        let val = val.trim();
        let val = val
            .strip_prefix('"')
            .and_then(|s| s.strip_suffix('"'))
            .or_else(|| val.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')))
            .unwrap_or(val);
        out.push((k.trim().to_string(), val.to_string()));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_program_sections() {
        let text = r#"
; comment
[supervisord]
nodaemon=true

[program:clock]
command=/usr/bin/xclock -update "1"   ; inline comment
user=doro
priority=30
environment=FOO="a,b",BAR=baz
stdout_logfile=/dev/fd/1

[program:off]
command=/bin/true
autostart=false
"#;
        let v = parse(text).unwrap();
        assert_eq!(v.len(), 2);
        let c = &v[0];
        assert_eq!(c.name, "clock");
        assert_eq!(c.argv, ["/usr/bin/xclock", "-update", "1"]);
        assert_eq!(c.user.as_deref(), Some("doro"));
        assert_eq!(c.priority, 30);
        assert!(!c.x_group);
        assert!(c.env.contains(&("FOO".into(), "a,b".into())));
        assert!(c.env.contains(&("BAR".into(), "baz".into())));
        assert!(c.env.contains(&("DISPLAY".into(), ":1".into())));
        assert!(c.env.contains(&("HOME".into(), "/home/doro".into())));
        assert!(!v[1].autostart);
        assert_eq!(v[1].priority, 999);
    }

    #[test]
    fn rejects_program_without_command() {
        assert!(parse("[program:x]\nuser=root\n").is_err());
        assert!(parse("[program:x]\ncommand=a\nautostart=maybe\n").is_err());
    }

    #[test]
    fn load_dir_skips_bad_files() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("a.conf"), "[program:a]\ncommand=/bin/a\n").unwrap();
        std::fs::write(d.path().join("b.conf"), "[program:b]\n").unwrap();
        std::fs::write(d.path().join("c.txt"), "[program:c]\ncommand=/bin/c\n").unwrap();
        let v = load_dir(d.path());
        assert_eq!(v.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["a"]);
        assert!(load_dir(Path::new("/nonexistent")).is_empty());
    }
}
