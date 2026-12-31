//! Select the host's initial directory. The launcher and broker stay in the
//! original project. A shared object database alone does not imply membership.
use anyhow::{Context, ensure};
use std::{
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
    process::Command,
};

fn git(root: &Path, args: &[&str]) -> anyhow::Result<Vec<u8>> {
    let mut cmd = Command::new("git");
    for (key, _) in std::env::vars_os() {
        if key.as_bytes().starts_with(b"GIT_") {
            cmd.env_remove(key);
        }
    }
    let out = cmd
        .current_dir(root)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_ALLOW_PROTOCOL", "")
        .args([
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "core.fsmonitor=false",
        ])
        .args(args)
        .output()
        .context("Git is required for --worktree")?;
    ensure!(out.status.success(), "could not inspect Git worktree");
    Ok(out.stdout)
}

fn common(root: &Path) -> anyhow::Result<PathBuf> {
    let rev = |arg| -> anyhow::Result<PathBuf> {
        let bytes = git(root, &["rev-parse", "--path-format=absolute", arg])?;
        let path = bytes.strip_suffix(b"\n").context("missing Git path")?;
        Ok(Path::new(std::ffi::OsStr::from_bytes(path)).canonicalize()?)
    };
    ensure!(rev("--show-toplevel")? == root, "expected a checkout root");
    rev("--git-common-dir")
}

pub fn resolve(path: &Path) -> anyhow::Result<PathBuf> {
    let root = em_client::project_at(&std::env::current_dir()?)?;
    let dir = path.canonicalize()?;
    ensure!(
        root != dir && common(&root)? == common(&dir)?,
        "different repository or same directory"
    );
    let listing = git(&root, &["worktree", "list", "--porcelain", "-z"])?;
    ensure!(
        listing
            .split(|b| *b == 0)
            .any(|field| field.strip_prefix(b"worktree ") == Some(dir.as_os_str().as_bytes())),
        "unregistered checkout"
    );
    Ok(dir)
}
