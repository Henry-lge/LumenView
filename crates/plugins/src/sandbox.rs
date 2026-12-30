//! A process that sees nothing of this computer but the installed programs.
//!
//! Python cannot be kept from anything by Python. Here the system does it:
//! bubblewrap starts it in namespaces of its own, without network, without
//! the user's files, without other processes and without a way to get rights.
//! Where that does not work nothing runs at all.

use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use serde::Serialize;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::process::Command;
use tokio::time::timeout;

const BWRAP: &str = "/usr/bin/bwrap";
const PYTHON: &str = "/usr/bin/python3";
const START: &str = include_str!("start.py");
const MAX_ANSWER: u64 = 8 << 20;
const MAX_NOTES: usize = 16 << 10;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "state")]
pub enum Sandbox {
    /// `python`: the version that was found.
    Ready {
        python: String,
    },
    /// Not this system, or bubblewrap is not installed.
    NoSandbox,
    NoPython,
    /// The system does not allow it, for example by a rule of AppArmor.
    Refused,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stopped {
    /// Something of the system.
    Start,
    TooSlow,
    /// It wrote too much, was killed or ended without an answer.
    Broken,
}

/// Finds out by trying.
pub async fn probe() -> Sandbox {
    if !cfg!(target_os = "linux") || !Path::new(BWRAP).exists() {
        return Sandbox::NoSandbox;
    }
    if !Path::new(PYTHON).exists() {
        return Sandbox::NoPython;
    }
    let version = "import platform; print(platform.python_version())";
    let out = timeout(Duration::from_secs(10), command(version).output()).await;
    match out {
        Ok(Ok(o)) if o.status.success() => {
            Sandbox::Ready { python: String::from_utf8_lossy(&o.stdout).trim().to_owned() }
        }
        _ => Sandbox::Refused,
    }
}

fn command(code: &str) -> Command {
    let mut c = Command::new(BWRAP);
    // Neither bubblewrap nor what it starts may know how to sign in.
    c.env_clear();
    c.args(["--unshare-all", "--unshare-user", "--disable-userns", "--die-with-parent", "--new-session", "--clearenv"]);
    c.args(["--cap-drop", "ALL", "--ro-bind", "/usr", "/usr"]);
    for name in ["bin", "lib", "lib64"] {
        let path = format!("/{name}");
        match std::fs::read_link(&path) {
            Ok(to) => c.arg("--symlink").arg(to).arg(&path),
            Err(_) => c.args(["--ro-bind-try", &path, &path]),
        };
    }
    // Where installed libraries lie, nothing of the user.
    for path in ["/etc/alternatives", "/etc/ld.so.cache"] {
        c.args(["--ro-bind-try", path, path]);
    }
    c.args(["--dir", "/dev", "--dev-bind", "/dev/null", "/dev/null", "--ro-bind", "/dev/urandom", "/dev/urandom"]);
    c.args(["--size", "16777216", "--tmpfs", "/tmp", "--chdir", "/tmp", "--remount-ro", "/"]);
    c.args(["--setenv", "OPENBLAS_NUM_THREADS", "1", "--setenv", "LANG", "C.UTF-8"]);
    c.args([PYTHON, "-I", "-c", code]);
    c.current_dir("/").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
    c
}

/// Returns the answer, and what the plugin printed.
pub async fn run(input: Vec<u8>, limit: Duration) -> Result<(Vec<u8>, String), Stopped> {
    let mut child = command(START).stdin(Stdio::piped()).spawn().map_err(|_| Stopped::Start)?;
    let (Some(mut stdin), Some(stdout), Some(stderr)) = (child.stdin.take(), child.stdout.take(), child.stderr.take())
    else {
        return Err(Stopped::Start);
    };
    let write = async move {
        // It may end without reading all of it.
        _ = stdin.write_all(&input).await;
        drop(stdin);
    };
    let read = async {
        let mut answer = Vec::new();
        stdout.take(MAX_ANSWER + 1).read_to_end(&mut answer).await.map_err(|_| Stopped::Broken)?;
        if answer.len() as u64 > MAX_ANSWER { Err(Stopped::Broken) } else { Ok(answer) }
    };
    let all = async {
        let (_, answer, notes) = tokio::join!(write, read, first(stderr));
        (answer, notes)
    };
    // Dropping the child kills bubblewrap, and with it everything inside.
    let (answer, notes) = timeout(limit, all).await.map_err(|_| Stopped::TooSlow)?;
    let answer = answer?;
    if answer.is_empty() { Err(Stopped::Broken) } else { Ok((answer, notes)) }
}

/// The begin of a text. The rest is read as well, so that nobody waits.
async fn first(mut from: impl AsyncRead + Unpin) -> String {
    let (mut kept, mut part) = (Vec::new(), [0; 4096]);
    while let Ok(n) = from.read(&mut part).await {
        if n == 0 {
            break;
        }
        kept.extend_from_slice(&part[..n.min(MAX_NOTES - kept.len())]);
    }
    String::from_utf8_lossy(&kept).into_owned()
}
