use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct LaunchRequest {
    #[serde(default)]
    pub targets: Vec<OpenTarget>,
    #[serde(default)]
    pub new_window: bool,
    #[serde(default)]
    pub new_instance: bool,
    #[serde(default)]
    pub data_dir: Option<PathBuf>,
    #[serde(default)]
    pub portable: bool,
    #[serde(skip)]
    pub action: Option<CliAction>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum OpenTarget {
    Path(PathBuf),
    Goto {
        path: PathBuf,
        line: usize,
        column: usize,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum CliAction {
    Help,
    Version,
    ExportDiagnostics(PathBuf),
    RegisterShell,
    UnregisterShell,
}

impl LaunchRequest {
    pub(crate) fn forwarded_without_location(&self) -> Self {
        Self {
            targets: self.targets.clone(),
            new_window: self.new_window,
            new_instance: self.new_instance,
            data_dir: None,
            portable: false,
            action: None,
        }
    }
}

pub(crate) const USAGE: &str = "\
Nova - code editor

Usage:
  Nova [options] [path[:line[:column]] ...]
  Nova --goto <path:line[:column]>
  Nova update <keygen|sign|verify> ...

Options:
  -n, --new-window             Open targets in a new window
      --new-instance           Do not forward to an existing Nova instance
      --goto <path:line[:col]> Open a file at a line and column
      --portable               Store settings next to the executable (NovaData)
      --data-dir <path>        Use a custom data directory
      --setup                  Open the Nova custom installer window
      --uninstall              Open the Nova custom uninstaller window
      --export-diagnostics [path]
                               Write a diagnostics ZIP bundle and exit
      --register-shell         Register file associations and Open with Nova
      --unregister-shell       Remove per-user shell integration
  -h, --help                   Print help
  -V, --version                Print version";

pub(crate) fn parse_args(args: &[String]) -> Result<LaunchRequest, String> {
    let mut request = LaunchRequest::default();
    let mut index = 0;
    let mut positional_only = false;
    while index < args.len() {
        let arg = &args[index];
        if positional_only {
            request.targets.push(parse_target(arg)?);
            index += 1;
            continue;
        }
        match arg.as_str() {
            "--" => positional_only = true,
            "-h" | "--help" => request.action = Some(CliAction::Help),
            "-V" | "--version" => request.action = Some(CliAction::Version),
            "-n" | "--new-window" => request.new_window = true,
            "--new-instance" => request.new_instance = true,
            "--portable" => request.portable = true,
            "--register-shell" => request.action = Some(CliAction::RegisterShell),
            "--unregister-shell" => request.action = Some(CliAction::UnregisterShell),
            "-g" | "--goto" => {
                index += 1;
                let spec = args
                    .get(index)
                    .ok_or_else(|| "--goto requires a path:line[:column] argument".to_owned())?;
                request.targets.push(parse_target(spec)?);
            }
            "--data-dir" => {
                index += 1;
                let value = args
                    .get(index)
                    .ok_or_else(|| "--data-dir requires a path".to_owned())?;
                request.data_dir = Some(PathBuf::from(value));
            }
            "--export-diagnostics" => {
                let output = args
                    .get(index + 1)
                    .filter(|value| !value.starts_with('-'))
                    .map(PathBuf::from)
                    .unwrap_or_default();
                if !output.as_os_str().is_empty() {
                    index += 1;
                }
                request.action = Some(CliAction::ExportDiagnostics(output));
            }
            value if value.starts_with("--goto=") => {
                request.targets.push(parse_target(&value["--goto=".len()..])?);
            }
            value if value.starts_with("--data-dir=") => {
                request.data_dir = Some(PathBuf::from(&value["--data-dir=".len()..]));
            }
            value if value.starts_with("--export-diagnostics=") => {
                request.action = Some(CliAction::ExportDiagnostics(PathBuf::from(
                    &value["--export-diagnostics=".len()..],
                )));
            }
            value if value.starts_with('-') && value != "-" => {
                return Err(format!("unknown option: {value}"));
            }
            value => request.targets.push(parse_target(value)?),
        }
        index += 1;
    }
    Ok(request)
}

pub(crate) fn parse_target(spec: &str) -> Result<OpenTarget, String> {
    let trimmed = spec.trim();
    if trimmed.is_empty() {
        return Err("empty path argument".to_owned());
    }
    let trimmed = trimmed.trim_matches('"');
    let (path, line, column) = split_line_column(trimmed);
    if line == 0 {
        return Ok(OpenTarget::Path(PathBuf::from(path)));
    }
    Ok(OpenTarget::Goto {
        path: PathBuf::from(path),
        line: line.max(1),
        column: column.max(1),
    })
}

fn split_line_column(spec: &str) -> (String, usize, usize) {
    let mut base = spec;
    let mut numbers = Vec::new();
    for _ in 0..2 {
        let Some(colon) = base.rfind(':') else {
            break;
        };
        let suffix = &base[colon + 1..];
        if suffix.is_empty() || !suffix.bytes().all(|byte| byte.is_ascii_digit()) {
            break;
        }
        let Ok(value) = suffix.parse::<usize>() else {
            break;
        };
        let prefix = &base[..colon];
        if prefix.is_empty() || prefix.ends_with(':') {
            break;
        }
        numbers.push(value);
        base = prefix;
    }
    match numbers.as_slice() {
        [] => (spec.to_owned(), 0, 1),
        [line] => (base.to_owned(), *line, 1),
        [column, line, ..] => (base.to_owned(), *line, *column),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| (*value).to_owned()).collect()
    }

    #[test]
    fn parses_paths_goto_and_window_flags() {
        let request = parse_args(&args(&[
            "--new-window",
            "--goto",
            r"C:\work\main.rs:42:7",
            "README.md",
        ]))
        .unwrap();
        assert!(request.new_window);
        assert_eq!(
            request.targets,
            vec![
                OpenTarget::Goto {
                    path: PathBuf::from(r"C:\work\main.rs"),
                    line: 42,
                    column: 7,
                },
                OpenTarget::Path(PathBuf::from("README.md")),
            ]
        );
    }

    #[test]
    fn parses_portable_data_dir_and_actions() {
        let request = parse_args(&args(&["--portable", "--data-dir", r"D:\Nova"])).unwrap();
        assert!(request.portable);
        assert_eq!(request.data_dir, Some(PathBuf::from(r"D:\Nova")));
        assert_eq!(
            parse_args(&args(&["--data-dir=D:\\Nova2"])).unwrap().data_dir,
            Some(PathBuf::from(r"D:\Nova2"))
        );
        assert_eq!(
            parse_args(&args(&["--version"])).unwrap().action,
            Some(CliAction::Version)
        );
        assert_eq!(
            parse_args(&args(&["--export-diagnostics", "out.zip"]))
                .unwrap()
                .action,
            Some(CliAction::ExportDiagnostics(PathBuf::from("out.zip")))
        );
        assert_eq!(
            parse_args(&args(&["--unix-style", "--", "--odd-file"])).unwrap_err(),
            "unknown option: --unix-style"
        );
        let dashed = parse_args(&args(&["--", "--odd-file"])).unwrap();
        assert_eq!(
            dashed.targets,
            vec![OpenTarget::Path(PathBuf::from("--odd-file"))]
        );
    }

    #[test]
    fn parses_goto_with_drive_colons_and_single_line() {
        assert_eq!(
            parse_target(r"C:\a\b.txt:12").unwrap(),
            OpenTarget::Goto {
                path: PathBuf::from(r"C:\a\b.txt"),
                line: 12,
                column: 1,
            }
        );
        assert_eq!(
            parse_target("src/lib.rs").unwrap(),
            OpenTarget::Path(PathBuf::from("src/lib.rs"))
        );
        assert_eq!(
            parse_target("src/lib.rs:9:3").unwrap(),
            OpenTarget::Goto {
                path: PathBuf::from("src/lib.rs"),
                line: 9,
                column: 3,
            }
        );
        assert!(parse_args(&args(&["--bogus"])).is_err());
    }
}
