use super::*;

// Workspace health and templates -------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HealthIssue {
    pub severity: &'static str,
    pub message: String,
}

pub fn workspace_health(roots: &[PathBuf]) -> Vec<HealthIssue> {
    let mut issues = Vec::new();
    if roots.is_empty() {
        issues.push(HealthIssue {
            severity: "error",
            message: "No workspace folder is open".to_owned(),
        });
        return issues;
    }
    for root in roots {
        if !root.is_dir() {
            issues.push(HealthIssue {
                severity: "error",
                message: format!("Workspace folder is missing: {}", root.display()),
            });
            continue;
        }
        let has_marker = ["Cargo.toml", "package.json", "pyproject.toml", "go.mod", "README.md"]
            .iter()
            .any(|name| root.join(name).is_file());
        if !has_marker {
            issues.push(HealthIssue {
                severity: "info",
                message: format!("No project marker or README found in {}", root.display()),
            });
        }
        for ignored in [".git", "target", "node_modules", ".venv", ".nova"] {
            let path = root.join(ignored);
            if path.is_dir() {
                let name = ignored;
                issues.push(HealthIssue {
                    severity: "info",
                    message: format!("{name} is excluded from search in {}", root.display()),
                });
            }
        }
        if let Ok(entries) = fs::read_dir(root) {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                if name.ends_with('\u{fffd}') || name.contains('\u{fffd}') {
                    issues.push(HealthIssue {
                        severity: "warning",
                        message: format!("Non-UTF-8 path name in {}", root.display()),
                    });
                }
            }
        }
    }
    if issues.iter().all(|issue| issue.severity == "info") {
        issues.insert(0, HealthIssue {
            severity: "ok",
            message: format!("Workspace looks healthy ({} folder(s))", roots.len()),
        });
    }
    issues
}
