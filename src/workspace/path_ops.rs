use super::*;

// Conflict-safe file operations --------------------------------------------

fn normalize_lexical(path: &Path) -> PathBuf {
    use std::path::Component;
    let mut normalized = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Prefix(prefix) => normalized.push(prefix.as_os_str()),
            Component::RootDir => normalized.push(std::path::MAIN_SEPARATOR_STR),
            Component::CurDir => {}
            Component::ParentDir => {
                normalized.pop();
            }
            Component::Normal(part) => normalized.push(part),
        }
    }
    normalized
}

fn resolve_for_containment(path: &Path) -> io::Result<PathBuf> {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()?.join(path)
    };
    let normalized = normalize_lexical(&absolute);
    let mut existing = normalized.clone();
    let mut tail = Vec::new();
    while !existing.exists() {
        let Some(name) = existing.file_name() else {
            break;
        };
        tail.push(name.to_os_string());
        existing.pop();
    }
    let mut resolved = fs::canonicalize(&existing).unwrap_or(existing);
    for name in tail.iter().rev() {
        resolved.push(name);
    }
    Ok(resolved)
}

fn ensure_inside_roots(roots: &[PathBuf], path: &Path) -> io::Result<PathBuf> {
    if roots.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "path is outside the workspace",
        ));
    }
    let resolved = resolve_for_containment(path)?;
    let inside = roots.iter().any(|root| {
        resolve_for_containment(root).is_ok_and(|root| resolved.starts_with(root))
    });
    if !inside {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "path is outside the workspace",
        ));
    }
    Ok(resolved)
}

pub fn move_path(roots: &[PathBuf], source: &Path, destination: &Path) -> io::Result<()> {
    let source = ensure_inside_roots(roots, source)?;
    let destination = ensure_inside_roots(roots, destination)?;
    if source == destination {
        return Ok(());
    }
    if let Some(parent) = destination.parent()
        && !parent.exists()
    {
        fs::create_dir_all(parent)?;
    }
    if destination.exists() {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "destination already exists",
        ));
    }
    fs::rename(&source, &destination)
}

pub fn copy_path(roots: &[PathBuf], source: &Path, destination: &Path) -> io::Result<()> {
    let source = ensure_inside_roots(roots, source)?;
    let destination = ensure_inside_roots(roots, destination)?;
    if destination.exists() {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "destination already exists",
        ));
    }
    if source.is_dir() {
        copy_dir_recursive(&source, &destination)
    } else {
        if let Some(parent) = destination.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::copy(&source, &destination).map(|_| ())
    }
}

fn copy_dir_recursive(source: &Path, destination: &Path) -> io::Result<()> {
    fs::create_dir_all(destination)?;
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let target = destination.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_dir_recursive(&entry.path(), &target)?;
        } else {
            fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

pub fn duplicate_path(roots: &[PathBuf], source: &Path) -> io::Result<PathBuf> {
    let source = ensure_inside_roots(roots, source)?;
    let parent = source.parent().unwrap_or_else(|| Path::new("."));
    let name = source
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "path has no file name"))?;
    let (stem, extension) = if source.is_dir() {
        (name.as_str(), None)
    } else {
        let path = Path::new(&name);
        let stem = path
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
            .unwrap_or_else(|| name.clone());
        let extension = path.extension().map(|ext| ext.to_string_lossy().into_owned());
        return duplicate_named(parent, &stem, extension.as_deref());
    };
    duplicate_named(parent, stem, extension)
}

fn duplicate_named(parent: &Path, stem: &str, extension: Option<&str>) -> io::Result<PathBuf> {
    for index in 1..10_000 {
        let suffix = if index == 1 {
            " copy".to_owned()
        } else {
            format!(" copy {index}")
        };
        let name = match extension {
            Some(extension) => format!("{stem}{suffix}.{extension}"),
            None => format!("{stem}{suffix}"),
        };
        let candidate = parent.join(name);
        if candidate.exists() {
            continue;
        }
        // Use the source matching the requested duplicate name.
        let original_name = match extension {
            Some(extension) => format!("{stem}.{extension}"),
            None => stem.to_owned(),
        };
        let source = parent.join(original_name);
        if source.is_dir() {
            copy_dir_recursive(&source, &candidate)?;
        } else {
            fs::copy(&source, &candidate)?;
        }
        return Ok(candidate);
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "could not find an available duplicate name",
    ))
}
