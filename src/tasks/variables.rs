use super::*;

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
pub struct TaskVariableContext {
    pub workspace_root: PathBuf,
    pub active_file: Option<PathBuf>,
    pub inputs: BTreeMap<String, String>,
}

impl Default for TaskVariableContext {
    fn default() -> Self {
        Self {
            workspace_root: PathBuf::new(),
            active_file: None,
            inputs: BTreeMap::new(),
        }
    }
}

pub fn resolve_variables(text: &str, context: &TaskVariableContext) -> String {
    let mut result = text.to_owned();
    let root = context.workspace_root.display().to_string();
    result = result.replace("${workspaceFolder}", &root);
    result = result.replace("${workspaceRoot}", &root);
    if let Some(file) = context.active_file.as_ref() {
        let file_text = file.display().to_string();
        let dir = file
            .parent()
            .map(|path| path.display().to_string())
            .unwrap_or_default();
        let basename = file
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let stem = file
            .file_stem()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let extension = file
            .extension()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let relative = file
            .strip_prefix(&context.workspace_root)
            .map(|path| path.display().to_string())
            .unwrap_or_else(|_| file_text.clone());
        result = result.replace("${file}", &file_text);
        result = result.replace("${fileDirname}", &dir);
        result = result.replace("${fileBasename}", &basename);
        result = result.replace("${fileBasenameNoExtension}", &stem);
        result = result.replace("${fileExtname}", &extension);
        result = result.replace("${relativeFile}", &relative);
    }
    let mut output = String::with_capacity(result.len());
    let mut rest = result.as_str();
    while let Some(index) = rest.find("${env:") {
        output.push_str(&rest[..index]);
        let after = &rest[index + 6..];
        if let Some(end) = after.find('}') {
            let name = &after[..end];
            output.push_str(&std::env::var(name).unwrap_or_default());
            rest = &after[end + 1..];
        } else {
            output.push_str(&rest[index..]);
            rest = "";
            break;
        }
    }
    output.push_str(rest);
    let mut result = output;
    for (id, value) in &context.inputs {
        result = result.replace(&format!("${{input:{id}}}"), value);
    }
    result
}

pub fn resolve_task_env(
    task_env: &BTreeMap<String, String>,
    context: &TaskVariableContext,
) -> BTreeMap<String, String> {
    task_env
        .iter()
        .map(|(key, value)| (key.clone(), resolve_variables(value, context)))
        .collect()
}

pub fn task_dependency_chain<'a>(
    tasks: &'a [TaskDefinition],
    target: &str,
) -> Result<Vec<&'a TaskDefinition>, String> {
    fn visit<'a>(
        tasks: &'a [TaskDefinition],
        name: &str,
        stack: &mut Vec<String>,
        visiting: &mut HashSet<String>,
        visited: &mut HashSet<String>,
        chain: &mut Vec<&'a TaskDefinition>,
    ) -> Result<(), String> {
        let key = name.to_ascii_lowercase();
        if visited.contains(&key) {
            return Ok(());
        }
        if !visiting.insert(key.clone()) {
            return Err(format!("Task dependency cycle detected at {name}"));
        }
        let task = tasks
            .iter()
            .find(|task| task.name.eq_ignore_ascii_case(name))
            .ok_or_else(|| format!("Task not found: {name}"))?;
        stack.push(task.name.clone());
        for dependency in &task.depends_on {
            visit(tasks, dependency, stack, visiting, visited, chain)?;
        }
        stack.pop();
        visiting.remove(&key);
        visited.insert(key);
        chain.push(task);
        Ok(())
    }
    let mut chain = Vec::new();
    let mut visiting = HashSet::new();
    let mut visited = HashSet::new();
    let mut stack = Vec::new();
    visit(tasks, target, &mut stack, &mut visiting, &mut visited, &mut chain)?;
    Ok(chain)
}

pub fn build_run_configurations(tasks: &[TaskDefinition]) -> Vec<RunConfiguration> {
    let mut configurations = Vec::new();
    let select = |groups: &[&str], prefer: &[&str]| -> Option<&TaskDefinition> {
        for needle in prefer {
            if let Some(task) = tasks.iter().find(|task| {
                task.name.to_ascii_lowercase().contains(needle)
            }) {
                return Some(task);
            }
        }
        tasks
            .iter()
            .find(|task| groups.iter().any(|group| task.group.eq_ignore_ascii_case(group)))
    };
    if let Some(task) = select(&["build"], &["run", "start", "main"]) {
        configurations.push(RunConfiguration {
            name: format!("Run {}", task.name),
            kind: RunConfigurationKind::Run,
            task: task.name.clone(),
            ..RunConfiguration::default()
        });
    }
    if let Some(task) = select(&["test"], &["test"]) {
        configurations.push(RunConfiguration {
            name: format!("Test {}", task.name),
            kind: RunConfigurationKind::Test,
            task: task.name.clone(),
            ..RunConfiguration::default()
        });
    }
    if let Some(task) = select(&["lint"], &["lint", "clippy", "vet"]) {
        configurations.push(RunConfiguration {
            name: format!("Lint {}", task.name),
            kind: RunConfigurationKind::Lint,
            task: task.name.clone(),
            ..RunConfiguration::default()
        });
    }
    if let Some(task) = select(&["bench"], &["bench"]) {
        configurations.push(RunConfiguration {
            name: format!("Bench {}", task.name),
            kind: RunConfigurationKind::Bench,
            task: task.name.clone(),
            ..RunConfiguration::default()
        });
    }
    if let Some(task) = select(&["build"], &["run", "start", "main"]) {
        configurations.push(RunConfiguration {
            name: format!("Debug {}", task.name),
            kind: RunConfigurationKind::Debug,
            task: task.name.clone(),
            ..RunConfiguration::default()
        });
    }
    configurations
}

