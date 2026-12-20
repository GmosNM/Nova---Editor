use super::*;

pub const WORKSPACE_FILE_VERSION: u32 = 1;

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct WorkspaceFile {
    #[serde(default)]
    pub version: u32,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub folders: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settings: Option<crate::settings::WorkspaceSettings>,
}

impl WorkspaceFile {
    pub fn migrate(&mut self) -> io::Result<bool> {
        if self.version > WORKSPACE_FILE_VERSION {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "workspace file version {} is newer than supported version {}",
                    self.version, WORKSPACE_FILE_VERSION
                ),
            ));
        }
        if self.version == WORKSPACE_FILE_VERSION {
            return Ok(false);
        }
        self.folders = self
            .folders
            .iter()
            .map(|folder| folder.trim().to_owned())
            .filter(|folder| !folder.is_empty())
            .collect();
        self.version = WORKSPACE_FILE_VERSION;
        Ok(true)
    }
}

#[derive(Clone, Debug)]
pub struct LoadedWorkspaceFile {
    pub path: PathBuf,
    pub name: String,
    pub roots: Vec<PathBuf>,
    pub settings: crate::settings::WorkspaceSettings,
}

pub fn is_workspace_file(path: &Path) -> bool {
    path.extension()
        .and_then(OsStr::to_str)
        .is_some_and(|extension| extension.eq_ignore_ascii_case("nova-workspace"))
}

pub fn load_workspace_file(path: &Path) -> io::Result<LoadedWorkspaceFile> {
    let path = fs::canonicalize(path)?;
    let contents = fs::read_to_string(&path)?;
    let mut file: WorkspaceFile = serde_json::from_str(&contents)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    file.migrate()?;
    let base = path.parent().unwrap_or_else(|| Path::new("."));
    let mut roots = Vec::new();
    for folder in &file.folders {
        let folder_path = Path::new(folder);
        let resolved = if folder_path.is_absolute() {
            folder_path.to_path_buf()
        } else {
            base.join(folder_path)
        };
        match canonical_directory(&resolved) {
            Ok(root) => {
                if !roots.contains(&root) {
                    roots.push(root);
                }
            }
            Err(error) => return Err(io::Error::new(error.kind(), format!("{folder}: {error}"))),
        }
    }
    if roots.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "workspace file has no valid folders",
        ));
    }
    let name = if file.name.trim().is_empty() {
        roots[0]
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Workspace".to_owned())
    } else {
        file.name.clone()
    };
    Ok(LoadedWorkspaceFile {
        path,
        name,
        roots,
        settings: file.settings.unwrap_or_default(),
    })
}

pub fn save_workspace_file(
    path: &Path,
    name: &str,
    roots: &[PathBuf],
    settings: &crate::settings::WorkspaceSettings,
) -> io::Result<()> {
    let target = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()?.join(path)
    };
    let base = target.parent().unwrap_or_else(|| Path::new("."));
    if !base.is_dir() {
        fs::create_dir_all(base)?;
    }
    let folders = roots
        .iter()
        .map(|root| {
            let canonical = fs::canonicalize(root).unwrap_or_else(|_| root.clone());
            let canonical_base = fs::canonicalize(base).unwrap_or_else(|_| base.to_path_buf());
            canonical
                .strip_prefix(&canonical_base)
                .map(|relative| relative.to_string_lossy().replace('\\', "/"))
                .unwrap_or_else(|_| canonical.to_string_lossy().replace('\\', "/"))
        })
        .collect();
    let file = WorkspaceFile {
        version: WORKSPACE_FILE_VERSION,
        name: name.to_owned(),
        folders,
        settings: (!settings.is_empty()).then(|| settings.clone()),
    };
    let contents = serde_json::to_vec_pretty(&file)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    fs::write(target, contents)
}
