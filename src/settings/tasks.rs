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
}

impl Default for TaskConfig {
    fn default() -> Self {
        Self {
            auto_save_before_tasks: true,
        }
    }
}
