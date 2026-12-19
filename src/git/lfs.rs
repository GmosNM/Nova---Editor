use super::*;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct LfsStatus {
    pub installed: bool,
    pub version: String,
    pub uses_lfs: bool,
    pub files: Vec<String>,
    pub pointer_files: Vec<String>,
}

pub(crate) fn lfs_status(repo: &Path) -> LfsStatus {
    let version_output = Command::new("git")
        .creation_flags(0x0800_0000)
        .arg("lfs")
        .arg("version")
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .output();
    let (installed, version) = match version_output {
        Ok(output) if output.status.success() => (
            true,
            String::from_utf8_lossy(&output.stdout).trim().to_owned(),
        ),
        _ => (false, String::new()),
    };
    let mut status = LfsStatus {
        installed,
        version,
        ..LfsStatus::default()
    };
    if installed {
        if let Ok(output) = run_git(repo, &["lfs", "ls-files", "--name-only"]) {
            status.files = String::from_utf8_lossy(&output)
                .lines()
                .map(str::trim)
                .filter(|line| !line.is_empty())
                .map(str::to_owned)
                .collect();
            status.uses_lfs = !status.files.is_empty();
        }
    }
    if let Ok(attributes) = run_git(repo, &["ls-files", "-z", ":(glob)**/.gitattributes", ".gitattributes"]) {
        for path in attributes.split(|byte| *byte == 0).filter(|p| !p.is_empty()) {
            let path_text = String::from_utf8_lossy(path).into_owned();
            if validate_relative(&path_text).is_err() {
                continue;
            }
            let full = repo.join(&path_text);
            if let Ok(contents) = fs::read(&full) {
                let text = String::from_utf8_lossy(&contents);
                for line in text.lines() {
                    let line = line.split('#').next().unwrap_or("");
                    if line.contains("filter=lfs") {
                        status.uses_lfs = true;
                    }
                }
            }
        }
    }
    if let Ok(output) = run_git_raw(repo, &["grep", "-Il", "version https://git-lfs.github.com/spec/v1"]) {
        if output.status.success() {
            status.pointer_files = String::from_utf8_lossy(&output.stdout)
                .lines()
                .map(str::trim)
                .filter(|line| !line.is_empty())
                .map(str::to_owned)
                .collect();
            if !status.pointer_files.is_empty() {
                status.uses_lfs = true;
            }
        }
    }
    status
}

pub(crate) fn lfs_warning(status: &LfsStatus, operation: &str) -> Option<String> {
    if status.uses_lfs && !status.installed {
        Some(format!(
            "This repository uses Git LFS, but Git LFS is not installed. {operation} may leave pointer files unresolved. Install Git LFS or avoid LFS-dependent operations."
        ))
    } else if status.uses_lfs {
        Some(format!(
            "Repository uses Git LFS ({} file(s)). Nova shows pointer status only; {operation} does not download or lock LFS objects automatically.",
            status.files.len()
        ))
    } else {
        None
    }
}
