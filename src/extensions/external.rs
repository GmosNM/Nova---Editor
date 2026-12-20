use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use super::manifest::ExternalFormatterContribution;

const MAX_EXTERNAL_INPUT: usize = 8 * 1024 * 1024;
const MAX_EXTERNAL_OUTPUT: usize = 16 * 1024 * 1024;
const MAX_EXTERNAL_STDERR: u64 = 64 * 1024;
const EXTERNAL_TIMEOUT: Duration = Duration::from_secs(20);

fn default_file_name(language: &str) -> String {
    let lower = language.to_ascii_lowercase();
    let extension = match lower.as_str() {
        "javascript" | "jsx" => "js",
        "typescript" => "ts",
        "tsx" => "tsx",
        "json" | "jsonc" => "json",
        "html" | "htm" => "html",
        "css" => "css",
        "scss" => "scss",
        "less" => "less",
        "markdown" | "md" => "md",
        "yaml" | "yml" => "yaml",
        "graphql" | "gql" => "graphql",
        "vue" => "vue",
        "handlebars" | "hbs" => "hbs",
        other if !other.is_empty() => other,
        _ => "txt",
    };
    format!("stdin.{extension}")
}

fn external_path(path: &Path) -> PathBuf {
    #[cfg(windows)]
    {
        let text = path.as_os_str().to_string_lossy();
        if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
            return PathBuf::from(format!(r"\\{rest}"));
        }
        if let Some(rest) = text.strip_prefix(r"\\?\") {
            return PathBuf::from(rest);
        }
    }
    path.to_path_buf()
}

fn external_path_string(path: &Path) -> String {
    external_path(path).to_string_lossy().into_owned()
}

fn resolve_argument(package_root: &Path, value: &str) -> String {
    if value.starts_with('-') || Path::new(value).is_absolute() {
        return value.to_owned();
    }
    super::manifest::resolve_package_path(package_root, value)
        .map(|path| external_path_string(&path))
        .unwrap_or_else(|| value.to_owned())
}

pub fn format_document(
    extension_id: &str,
    package_root: &Path,
    formatter: &ExternalFormatterContribution,
    language: &str,
    source: &str,
    file_path: Option<&Path>,
    workspace_root: Option<&Path>,
) -> Result<String, String> {
    if source.len() > MAX_EXTERNAL_INPUT {
        return Err(format!(
            "{extension_id}: document is larger than 8 MiB for external formatting"
        ));
    }
    let file_string = file_path
        .map(Path::to_path_buf)
        .map(|path| {
            if path.is_absolute() {
                path
            } else if let Some(root) = workspace_root {
                root.join(path)
            } else {
                path
            }
        })
        .map(|path| external_path_string(&path))
        .unwrap_or_else(|| {
            let name = default_file_name(language);
            workspace_root
                .map(|root| external_path_string(&root.join(&name)))
                .unwrap_or(name)
        });
    let workspace_string = workspace_root
        .map(external_path_string)
        .unwrap_or_default();
    let program = resolve_argument(package_root, formatter.command.trim());
    let args: Vec<String> = formatter
        .args
        .iter()
        .map(|arg| {
            let expanded = arg
                .replace("{file}", &file_string)
                .replace("{language}", language)
                .replace("{workspace}", &workspace_string);
            resolve_argument(package_root, &expanded)
        })
        .collect();
    let working_dir = workspace_root
        .map(Path::to_path_buf)
        .or_else(|| file_path.and_then(|path| path.parent()).map(Path::to_path_buf))
        .filter(|path| path.is_dir())
        .map(|path| external_path(&path))
        .unwrap_or_else(|| external_path(package_root));
    let mut command = Command::new(&program);
    command
        .args(&args)
        .current_dir(&working_dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    let mut child = command
        .spawn()
        .map_err(|error| format!("{extension_id}: could not start external formatter `{program}`: {error}"))?;
    let Some(mut stdin) = child.stdin.take() else {
        let _ = child.kill();
        let _ = child.wait();
        return Err(format!("{extension_id}: external formatter stdin was unavailable"));
    };
    let input = source.as_bytes().to_vec();
    let writer = std::thread::spawn(move || {
        let _ = stdin.write_all(&input);
    });
    let Some(stdout) = child.stdout.take() else {
        let _ = child.kill();
        let _ = child.wait();
        let _ = writer.join();
        return Err(format!("{extension_id}: external formatter stdout was unavailable"));
    };
    let Some(stderr) = child.stderr.take() else {
        let _ = child.kill();
        let _ = child.wait();
        let _ = writer.join();
        return Err(format!("{extension_id}: external formatter stderr was unavailable"));
    };
    let stdout_reader = std::thread::spawn(move || {
        let mut output = Vec::new();
        let mut limited = stdout.take((MAX_EXTERNAL_OUTPUT + 1) as u64);
        let _ = limited.read_to_end(&mut output);
        output
    });
    let stderr_reader = std::thread::spawn(move || {
        let mut output = Vec::new();
        let mut limited = stderr.take(MAX_EXTERNAL_STDERR);
        let _ = limited.read_to_end(&mut output);
        output
    });
    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if started.elapsed() > EXTERNAL_TIMEOUT => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(10)),
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = writer.join();
                return Err(format!("{extension_id}: waiting for external formatter failed: {error}"));
            }
        }
    };
    let _ = writer.join();
    let stdout = stdout_reader.join().unwrap_or_default();
    let stderr = stderr_reader.join().unwrap_or_default();
    let Some(status) = status else {
        return Err(format!(
            "{extension_id}: external formatter timed out after 20 seconds"
        ));
    };
    if stdout.len() > MAX_EXTERNAL_OUTPUT {
        return Err(format!(
            "{extension_id}: external formatter output exceeded 16 MiB"
        ));
    }
    if !status.success() {
        let detail = String::from_utf8_lossy(&stderr).trim().to_owned();
        return Err(if detail.is_empty() {
            format!("{extension_id}: external formatter exited with {status}")
        } else {
            format!("{extension_id}: external formatter failed: {detail}")
        });
    }
    String::from_utf8(stdout)
        .map_err(|_| format!("{extension_id}: external formatter returned non-UTF-8 output"))
}
