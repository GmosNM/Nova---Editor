use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorkspaceTemplate {
    Empty,
    RustBinary,
    PythonPackage,
    NodePackage,
    WebApp,
}

impl WorkspaceTemplate {
    pub const ALL: [Self; 5] = [
        Self::Empty,
        Self::RustBinary,
        Self::PythonPackage,
        Self::NodePackage,
        Self::WebApp,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Empty => "Empty folder with .nova workspace settings",
            Self::RustBinary => "Rust binary (Cargo)",
            Self::PythonPackage => "Python package",
            Self::NodePackage => "Node/TypeScript package",
            Self::WebApp => "Static web app",
        }
    }
}

pub fn create_template(
    root: &Path,
    template: WorkspaceTemplate,
    project_name: &str,
) -> io::Result<()> {
    if root.exists() && fs::read_dir(root)?.next().is_some() {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "template destination must be empty or new",
        ));
    }
    fs::create_dir_all(root)?;
    let name = if project_name.trim().is_empty() {
        root.file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| "project".to_owned())
    } else {
        project_name.trim().to_owned()
    };
    match template {
        WorkspaceTemplate::Empty => {
            fs::write(root.join("README.md"), format!("# {name}\n"))?;
        }
        WorkspaceTemplate::RustBinary => {
            let crate_name = name
                .chars()
                .map(|ch| if ch.is_alphanumeric() || ch == '_' || ch == '-' { ch } else { '-' })
                .collect::<String>()
                .to_lowercase();
            fs::write(
                root.join("Cargo.toml"),
                format!(
                    "[package]\nname = \"{crate_name}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n"
                ),
            )?;
            fs::create_dir_all(root.join("src"))?;
            fs::write(
                root.join("src").join("main.rs"),
                "fn main() {\n    println!(\"Hello from {name}\");\n}\n",
            )?;
            fs::write(root.join(".gitignore"), "/target\n")?;
            fs::write(root.join("README.md"), format!("# {name}\n\nRun with `cargo run`.\n"))?;
        }
        WorkspaceTemplate::PythonPackage => {
            let module = name
                .chars()
                .map(|ch| if ch.is_alphanumeric() || ch == '_' { ch } else { '_' })
                .collect::<String>()
                .to_lowercase();
            fs::create_dir_all(root.join(&module))?;
            fs::write(root.join(&module).join("__init__.py"), "")?;
            fs::write(
                root.join(&module).join("__main__.py"),
                format!("def main() -> None:\n    print(\"Hello from {name}\")\n\n\nif __name__ == \"__main__\":\n    main()\n"),
            )?;
            fs::write(
                root.join("pyproject.toml"),
                format!("[project]\nname = \"{module}\"\nversion = \"0.1.0\"\nrequires-python = \">=3.10\"\n"),
            )?;
            fs::write(root.join("README.md"), format!("# {name}\n\nRun with `python -m {module}`.\n"))?;
        }
        WorkspaceTemplate::NodePackage => {
            fs::write(
                root.join("package.json"),
                format!(
                    "{{\n  \"name\": \"{}\",\n  \"version\": \"0.1.0\",\n  \"private\": true,\n  \"scripts\": {{\n    \"start\": \"node src/index.js\",\n    \"test\": \"node --test\"\n  }}\n}}\n",
                    name.to_lowercase().replace(' ', "-")
                ),
            )?;
            fs::create_dir_all(root.join("src"))?;
            fs::write(
                root.join("src").join("index.js"),
                format!("console.log(\"Hello from {name}\");\n"),
            )?;
            fs::write(root.join(".gitignore"), "node_modules\n")?;
            fs::write(root.join("README.md"), format!("# {name}\n"))?;
        }
        WorkspaceTemplate::WebApp => {
            fs::write(
                root.join("index.html"),
                format!(
                    "<!doctype html>\n<html lang=\"en\">\n<head>\n  <meta charset=\"utf-8\">\n  <title>{name}</title>\n  <link rel=\"stylesheet\" href=\"style.css\">\n</head>\n<body>\n  <main>\n    <h1>{name}</h1>\n    <p>Ready to build.</p>\n  </main>\n  <script src=\"app.js\"></script>\n</body>\n</html>\n"
                ),
            )?;
            fs::write(
                root.join("style.css"),
                "body { font-family: system-ui, sans-serif; margin: 2rem; }\n",
            )?;
            fs::write(
                root.join("app.js"),
                "console.log(\"Web app started\");\n",
            )?;
            fs::write(root.join("README.md"), format!("# {name}\n\nOpen `index.html` in a browser.\n"))?;
        }
    }
    let nova = root.join(".nova");
    fs::create_dir_all(&nova)?;
    if !nova.join("settings.json").exists() {
        fs::write(nova.join("settings.json"), "{}\n")?;
    }
    Ok(())
}

#[cfg(windows)]
pub fn pick_folder() -> Result<Option<PathBuf>, String> {
    use std::{ffi::OsString, os::windows::ffi::OsStringExt, ptr::null_mut};

    use windows_sys::Win32::{
        System::Com::CoTaskMemFree,
        UI::Shell::{
            BIF_EDITBOX, BIF_NEWDIALOGSTYLE, BIF_RETURNONLYFSDIRS, BROWSEINFOW, SHBrowseForFolderW,
            SHGetPathFromIDListW,
        },
    };

    let title: Vec<u16> = "Open Workspace Folder\0".encode_utf16().collect();
    let mut display_name = vec![0u16; 32_768];
    let browse_info = BROWSEINFOW {
        hwndOwner: null_mut(),
        pidlRoot: null_mut(),
        pszDisplayName: display_name.as_mut_ptr(),
        lpszTitle: title.as_ptr(),
        ulFlags: BIF_RETURNONLYFSDIRS | BIF_NEWDIALOGSTYLE | BIF_EDITBOX,
        ..Default::default()
    };
    let item_id = unsafe { SHBrowseForFolderW(&browse_info) };
    if item_id.is_null() {
        return Ok(None);
    }

    let mut path = vec![0u16; 32_768];
    let result = unsafe { SHGetPathFromIDListW(item_id, path.as_mut_ptr()) };
    unsafe {
        CoTaskMemFree(item_id.cast());
    }
    if result == 0 {
        return Err("Could not read the selected folder path.".to_owned());
    }

    let length = path.iter().position(|ch| *ch == 0).unwrap_or(path.len());
    Ok(Some(PathBuf::from(OsString::from_wide(&path[..length]))))
}

#[cfg(not(windows))]
pub fn pick_folder() -> Result<Option<PathBuf>, String> {
    Err("Folder picking is currently only available on Windows.".to_owned())
}
