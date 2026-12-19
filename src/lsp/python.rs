use super::uri::normalize_windows_extended_path;
use std::{
    collections::HashSet,
    env, fs,
    path::{Path, PathBuf},
};

const LOCAL_ENV_NAMES: [&str; 6] = [".venv", "venv", "env", ".env", ".conda", "conda"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PythonEnvironment {
    pub label: String,
    pub interpreter: PathBuf,
    pub venv_path: Option<PathBuf>,
}

pub fn detect_python_environments(
    workspace_root: Option<&Path>,
    file: Option<&Path>,
) -> Vec<PythonEnvironment> {
    let mut environments = Vec::new();
    let mut seen = HashSet::new();

    for directory in search_directories(workspace_root, file) {
        if let Some(environment) = environment_from_dir(&directory, true) {
            push_unique(&mut environments, &mut seen, environment);
        }
        for name in LOCAL_ENV_NAMES {
            let candidate = directory.join(name);
            if candidate.is_dir()
                && let Some(environment) = environment_from_dir(&candidate, false)
            {
                push_unique(&mut environments, &mut seen, environment);
            }
        }
    }

    if let Some(prefix) = env::var_os("VIRTUAL_ENV").filter(|value| !value.is_empty())
        && let Some(mut environment) = environment_from_dir(Path::new(&prefix), false)
    {
        environment.label = format!("Active {}", environment.label);
        push_unique(&mut environments, &mut seen, environment);
    }
    if let Some(prefix) = env::var_os("CONDA_PREFIX").filter(|value| !value.is_empty())
        && let Some(mut environment) = environment_from_dir(Path::new(&prefix), false)
    {
        environment.label = format!("Active {}", environment.label);
        push_unique(&mut environments, &mut seen, environment);
    }

    for directory in global_conda_env_directories() {
        if let Some(environment) = environment_from_dir(&directory, false) {
            push_unique(&mut environments, &mut seen, environment);
        }
    }

    environments
}

pub fn resolve_python_environment(
    workspace_root: Option<&Path>,
    file: Option<&Path>,
    configured: &str,
) -> Option<PythonEnvironment> {
    let configured = configured.trim();
    if configured.is_empty() {
        return detect_python_environments(workspace_root, file)
            .into_iter()
            .next();
    }

    let raw = PathBuf::from(configured);
    let interpreter = if raw.is_absolute() {
        raw
    } else if let Some(root) = workspace_root {
        root.join(raw)
    } else {
        raw
    };
    let interpreter = clean_path(&interpreter);
    let venv_path = venv_path_for_interpreter(&interpreter);
    let label = interpreter
        .parent()
        .and_then(Path::file_name)
        .map(|name| format!("Selected: {}", name.to_string_lossy()))
        .unwrap_or_else(|| "Selected interpreter".to_owned());
    Some(PythonEnvironment {
        label,
        interpreter,
        venv_path,
    })
}

fn search_directories(workspace_root: Option<&Path>, file: Option<&Path>) -> Vec<PathBuf> {
    let mut directories = Vec::new();
    let mut seen = HashSet::new();
    if let Some(root) = workspace_root {
        let canonical_root = fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
        if let Some(parent) = file.and_then(Path::parent) {
            let mut current = Some(parent.to_path_buf());
            while let Some(directory) = current {
                let canonical_directory =
                    fs::canonicalize(&directory).unwrap_or_else(|_| directory.clone());
                if !canonical_directory.starts_with(&canonical_root) {
                    break;
                }
                if seen.insert(path_key(&directory)) {
                    directories.push(directory.clone());
                }
                if canonical_directory == canonical_root {
                    break;
                }
                current = directory.parent().map(Path::to_path_buf);
            }
        }
        if seen.insert(path_key(root)) {
            directories.push(root.to_path_buf());
        }
    } else if let Some(parent) = file.and_then(Path::parent)
        && seen.insert(path_key(parent))
    {
        directories.push(parent.to_path_buf());
    }
    directories
}

fn environment_from_dir(directory: &Path, require_marker: bool) -> Option<PythonEnvironment> {
    if !directory.is_dir() {
        return None;
    }
    let is_conda = directory.join("conda-meta").is_dir();
    let is_venv = directory.join("pyvenv.cfg").is_file();
    if require_marker && !is_conda && !is_venv {
        return None;
    }
    let interpreter = interpreter_in_dir(directory)?;
    let name = directory
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "python".to_owned());
    let label = if is_conda {
        format!("conda: {name}")
    } else {
        format!("venv: {name}")
    };
    Some(PythonEnvironment {
        label,
        interpreter,
        venv_path: directory.parent().map(clean_path),
    })
}

fn interpreter_in_dir(directory: &Path) -> Option<PathBuf> {
    [
        directory.join("Scripts").join("python.exe"),
        directory.join("python.exe"),
        directory.join("bin").join("python"),
        directory.join("bin").join("python3"),
        directory.join("python"),
    ]
    .into_iter()
    .find(|path| path.is_file())
    .map(|path| clean_path(&path))
}

fn venv_path_for_interpreter(interpreter: &Path) -> Option<PathBuf> {
    let parent = interpreter.parent()?;
    let parent_name = parent.file_name()?.to_string_lossy();
    let env_dir =
        if parent_name.eq_ignore_ascii_case("Scripts") || parent_name.eq_ignore_ascii_case("bin") {
            parent.parent()?
        } else {
            parent
        };
    if env_dir.join("pyvenv.cfg").is_file() || env_dir.join("conda-meta").is_dir() {
        env_dir.parent().map(clean_path)
    } else {
        None
    }
}

fn global_conda_env_directories() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Some(paths) = env::var_os("CONDA_ENVS_PATH") {
        roots.extend(env::split_paths(&paths));
    }
    if let Some(home) = env::var_os("USERPROFILE")
        .or_else(|| env::var_os("HOME"))
        .map(PathBuf::from)
    {
        roots.push(home.join(".conda").join("envs"));
        for name in [
            "miniconda3",
            "anaconda3",
            "miniforge3",
            "mambaforge",
            "micromamba",
        ] {
            roots.push(home.join(name).join("envs"));
        }
    }
    let mut environments = Vec::new();
    for root in roots {
        let Ok(entries) = fs::read_dir(root) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() && path.join("conda-meta").is_dir() {
                environments.push(path);
            }
        }
    }
    environments.sort();
    environments
}

fn push_unique(
    environments: &mut Vec<PythonEnvironment>,
    seen: &mut HashSet<String>,
    environment: PythonEnvironment,
) {
    if seen.insert(path_key(&environment.interpreter)) {
        environments.push(environment);
    }
}

pub(super) fn path_key(path: &Path) -> String {
    let path = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let text = path.to_string_lossy().replace('/', "\\");
    if cfg!(windows) {
        text.to_lowercase()
    } else {
        text
    }
}

pub(super) fn clean_path(path: &Path) -> PathBuf {
    PathBuf::from(normalize_windows_extended_path(&path.to_string_lossy()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temporary_workspace(label: &str) -> PathBuf {
        let directory = env::temp_dir().join(format!(
            "nova-python-env-{label}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&directory).unwrap();
        directory
    }

    fn write_file(path: &Path) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "").unwrap();
    }

    #[test]
    fn detects_workspace_virtualenv_with_interpreter_and_venv_path() {
        let workspace = temporary_workspace("venv");
        let interpreter = workspace.join(".venv").join("Scripts").join("python.exe");
        write_file(&interpreter);
        write_file(&workspace.join(".venv").join("pyvenv.cfg"));
        let file = workspace.join("src").join("main.py");
        write_file(&file);

        let environments = detect_python_environments(Some(&workspace), Some(&file));
        let environment = environments
            .first()
            .expect("workspace virtualenv should be detected");
        assert_eq!(environment.interpreter, interpreter);
        assert_eq!(environment.venv_path.as_deref(), Some(workspace.as_path()));
        assert!(environment.label.contains(".venv"));

        fs::remove_dir_all(workspace).unwrap();
    }

    #[test]
    fn detects_conda_environment_in_workspace_and_at_workspace_root() {
        let workspace = temporary_workspace("conda");
        let env_interpreter = workspace.join("env").join("python.exe");
        write_file(&env_interpreter);
        write_file(&workspace.join("env").join("conda-meta").join("history"));

        let environments = detect_python_environments(Some(&workspace), None);
        let environment = environments
            .iter()
            .find(|environment| environment.interpreter == env_interpreter)
            .expect("conda environment should be detected");
        assert!(environment.label.starts_with("conda:"));
        assert_eq!(environment.venv_path.as_deref(), Some(workspace.as_path()));

        let root_interpreter = workspace.join("python.exe");
        write_file(&root_interpreter);
        write_file(&workspace.join("conda-meta").join("history"));
        let environments = detect_python_environments(Some(&workspace), None);
        assert!(
            environments
                .iter()
                .any(|environment| environment.interpreter == root_interpreter)
        );

        fs::remove_dir_all(workspace).unwrap();
    }

    #[test]
    fn configured_interpreter_resolves_relative_paths_and_wins_over_detection() {
        let workspace = temporary_workspace("configured");
        let relative = Path::new(".venv").join("Scripts").join("python.exe");
        let interpreter = workspace.join(&relative);
        write_file(&interpreter);
        write_file(&workspace.join(".venv").join("pyvenv.cfg"));

        let environment =
            resolve_python_environment(Some(&workspace), None, &relative.to_string_lossy())
                .expect("configured interpreter should resolve");
        assert_eq!(environment.interpreter, interpreter);
        assert_eq!(environment.venv_path.as_deref(), Some(workspace.as_path()));

        let custom = workspace.join("custom").join("python.exe");
        let environment =
            resolve_python_environment(Some(&workspace), None, &custom.to_string_lossy())
                .expect("explicit interpreter should be returned");
        assert_eq!(environment.interpreter, custom);
        assert_eq!(environment.venv_path, None);

        fs::remove_dir_all(workspace).unwrap();
    }
}
