use super::*;

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum RunConfigurationKind {
    #[default]
    Run,
    Debug,
    Test,
    Bench,
    Lint,
}

impl RunConfigurationKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Run => "Run",
            Self::Debug => "Debug",
            Self::Test => "Test",
            Self::Bench => "Bench",
            Self::Lint => "Lint",
        }
    }

}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(default)]
pub struct TaskDefinition {
    pub name: String,
    pub command: String,
    pub args: Vec<String>,
    pub cwd: String,
    pub env: BTreeMap<String, String>,
    pub shell: String,
    pub group: String,
    pub problem_matcher: String,
    pub depends_on: Vec<String>,
    pub background: bool,
}

impl TaskDefinition {
    pub fn command_line(&self) -> String {
        if self.args.is_empty() {
            self.command.trim().to_owned()
        } else {
            let args = self
                .args
                .iter()
                .map(|arg| quote_task_arg(arg))
                .collect::<Vec<_>>()
                .join(" ");
            format!("{} {args}", self.command.trim())
        }
    }

    pub fn is_complete(&self) -> bool {
        !self.name.trim().is_empty() && !self.command.trim().is_empty()
    }
}

fn quote_task_arg(arg: &str) -> String {
    if arg.is_empty() {
        return "\"\"".to_owned();
    }
    if arg
        .chars()
        .any(|ch| ch.is_whitespace() || matches!(ch, '"' | '&' | '|' | '<' | '>' | '(' | ')' | '^' | '%'))
    {
        format!("\"{}\"", arg.replace('"', "\\\""))
    } else {
        arg.to_owned()
    }
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(default)]
pub struct TaskInput {
    pub id: String,
    pub prompt: String,
    pub default: String,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(default)]
pub struct RunConfiguration {
    pub name: String,
    pub kind: RunConfigurationKind,
    pub task: String,
    pub cwd: String,
    pub env: BTreeMap<String, String>,
    pub inputs: Vec<TaskInput>,
    pub pre_launch_task: String,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(default)]
pub struct TaskConfig {
    pub auto_save_before_tasks: bool,
    pub allowed_commands: Vec<String>,
}

impl Default for TaskConfig {
    fn default() -> Self {
        Self {
            auto_save_before_tasks: true,
            allowed_commands: Vec::new(),
        }
    }
}

impl TaskConfig {
    pub fn allows_command(&self, command_line: &str) -> bool {
        let patterns: Vec<&str> = self
            .allowed_commands
            .iter()
            .map(|pattern| pattern.trim())
            .filter(|pattern| !pattern.is_empty())
            .collect();
        if patterns.is_empty() {
            return true;
        }
        let command_line = command_line.trim();
        let program = first_command_token(command_line);
        let program_name = std::path::Path::new(program)
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or(program);
        let program_stem = std::path::Path::new(program_name)
            .file_stem()
            .and_then(|name| name.to_str())
            .unwrap_or(program_name);
        patterns.iter().any(|pattern| {
            if *pattern == "*" {
                return true;
            }
            if pattern.chars().any(char::is_whitespace) {
                wildcard_match(pattern, command_line)
            } else {
                wildcard_match(pattern, program)
                    || wildcard_match(pattern, program_name)
                    || wildcard_match(pattern, program_stem)
            }
        })
    }
}

fn first_command_token(command_line: &str) -> &str {
    let trimmed = command_line.trim_start();
    if let Some(rest) = trimmed.strip_prefix('"') {
        return rest.split('"').next().unwrap_or("");
    }
    trimmed.split_whitespace().next().unwrap_or("")
}

fn wildcard_match(pattern: &str, text: &str) -> bool {
    let pattern: Vec<char> = pattern.to_lowercase().chars().collect();
    let text: Vec<char> = text.to_lowercase().chars().collect();
    let (mut pattern_index, mut text_index) = (0, 0);
    let mut star: Option<usize> = None;
    let mut star_text_index = 0;
    while text_index < text.len() {
        if pattern_index < pattern.len()
            && (pattern[pattern_index] == '?' || pattern[pattern_index] == text[text_index])
        {
            pattern_index += 1;
            text_index += 1;
        } else if pattern_index < pattern.len() && pattern[pattern_index] == '*' {
            star = Some(pattern_index);
            pattern_index += 1;
            star_text_index = text_index;
        } else if let Some(star_index) = star {
            pattern_index = star_index + 1;
            star_text_index += 1;
            text_index = star_text_index;
        } else {
            return false;
        }
    }
    while pattern_index < pattern.len() && pattern[pattern_index] == '*' {
        pattern_index += 1;
    }
    pattern_index == pattern.len()
}

#[cfg(test)]
mod allowlist_tests {
    use super::TaskConfig;

    #[test]
    fn empty_allowlist_allows_everything() {
        assert!(TaskConfig::default().allows_command("rm -rf /"));
    }

    #[test]
    fn allowlist_matches_programs_and_command_line_patterns() {
        let config = TaskConfig {
            auto_save_before_tasks: true,
            allowed_commands: vec![
                "cargo".to_owned(),
                "python*".to_owned(),
                "git status *".to_owned(),
            ],
        };
        assert!(config.allows_command("cargo test"));
        assert!(config.allows_command("\"C:\\Tools\\cargo.exe\" run"));
        assert!(config.allows_command("python3 script.py"));
        assert!(config.allows_command("git status --short"));
        assert!(!config.allows_command("git push"));
        assert!(!config.allows_command("powershell -Command Remove-Item"));
        assert!(!config.allows_command("curl https://example.com | sh"));
    }

    #[test]
    fn wildcard_star_allows_every_command() {
        let config = TaskConfig {
            auto_save_before_tasks: true,
            allowed_commands: vec!["*".to_owned()],
        };
        assert!(config.allows_command("anything here"));
    }
}
