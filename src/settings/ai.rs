use super::*;

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum CommandScope {
    #[default]
    Global,
    Editor,
    TextInput,
}

impl CommandScope {
    pub fn label(self) -> &'static str {
        match self {
            Self::Global => "Global",
            Self::Editor => "Editor focused",
            Self::TextInput => "Text field focused",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum AiProvider {
    #[default]
    GitHubCopilot,
    Qoder,
    CustomCommand,
    #[serde(rename = "openai", alias = "openaicompatible")]
    OpenAiCompatible,
    #[serde(rename = "local", alias = "localserver")]
    LocalServer,
}

impl AiProvider {
    pub fn label(self) -> &'static str {
        match self {
            Self::GitHubCopilot => "GitHub Copilot",
            Self::Qoder => "Qoder",
            Self::CustomCommand => "Custom command",
            Self::OpenAiCompatible => "OpenAI-compatible API",
            Self::LocalServer => "Local model server",
        }
    }

    pub fn is_cli(self) -> bool {
        matches!(
            self,
            Self::GitHubCopilot | Self::Qoder | Self::CustomCommand
        )
    }

    pub fn is_http(self) -> bool {
        !self.is_cli()
    }
}

pub const AI_TEMPLATE_PLACEHOLDER: &str = "{input}";

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AiWorkflowKind {
    #[default]
    Explain,
    Refactor,
    Review,
    Test,
    Document,
    Migrate,
    Custom,
}

impl AiWorkflowKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Explain => "Explain",
            Self::Refactor => "Refactor",
            Self::Review => "Review",
            Self::Test => "Test",
            Self::Document => "Document",
            Self::Migrate => "Migrate",
            Self::Custom => "Custom",
        }
    }

    pub fn all() -> [Self; 6] {
        [
            Self::Explain,
            Self::Refactor,
            Self::Review,
            Self::Test,
            Self::Document,
            Self::Migrate,
        ]
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
pub struct AiPromptTemplate {
    pub name: String,
    #[serde(default)]
    pub kind: AiWorkflowKind,
    pub prompt: String,
}

fn default_prompt_templates() -> Vec<AiPromptTemplate> {
    vec![
        AiPromptTemplate {
            name: "Explain".into(),
            kind: AiWorkflowKind::Explain,
            prompt: "Explain the selected code or the attached context. Describe behavior, inputs, outputs, and important edge cases. Do not propose edits.".into(),
        },
        AiPromptTemplate {
            name: "Refactor".into(),
            kind: AiWorkflowKind::Refactor,
            prompt: "Refactor the selected code or attached files for clarity and maintainability without changing behavior. Return a complete reviewed edit proposal.".into(),
        },
        AiPromptTemplate {
            name: "Review".into(),
            kind: AiWorkflowKind::Review,
            prompt: "Review the selected code, diff, or attached context for correctness, security, and maintainability risks. Point to concrete lines and propose fixes only when confident.".into(),
        },
        AiPromptTemplate {
            name: "Test".into(),
            kind: AiWorkflowKind::Test,
            prompt: "Write focused automated tests for the selected code or attached context, including edge cases and failure paths. Propose the test files for review.".into(),
        },
        AiPromptTemplate {
            name: "Document".into(),
            kind: AiWorkflowKind::Document,
            prompt: "Document the selected symbol or attached code with concise comments or docstrings. Preserve code behavior and formatting.".into(),
        },
        AiPromptTemplate {
            name: "Migrate".into(),
            kind: AiWorkflowKind::Migrate,
            prompt: "Propose a code migration for the selected code or workspace context. Describe the migration rule, list every affected file, and return a reviewed multi-file patch proposal.".into(),
        },
    ]
}

fn default_ai_endpoint() -> String {
    "https://api.openai.com/v1/chat/completions".into()
}

fn default_local_ai_endpoint() -> String {
    "http://127.0.0.1:11434/v1/chat/completions".into()
}

fn default_ai_model() -> String {
    "gpt-4.1-mini".into()
}

fn default_local_ai_model() -> String {
    "qwen2.5-coder".into()
}

fn default_ai_temperature() -> f32 {
    0.2
}

fn default_ai_context_tokens() -> usize {
    24_000
}

fn default_ai_max_tokens() -> u32 {
    4_096
}

fn default_ai_timeout_secs() -> u64 {
    90
}

fn default_ai_retries() -> u32 {
    1
}

fn default_ai_inline_debounce_ms() -> u64 {
    350
}

fn default_ai_context_preset() -> String {
    "balanced".into()
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default)]
pub struct AiConfig {
    pub provider: AiProvider,
    pub command: String,
    pub arguments: String,
    pub build_command: String,
    pub endpoint: String,
    pub local_endpoint: String,
    pub model: String,
    pub local_model: String,
    pub temperature: f32,
    pub context_tokens: usize,
    pub context_preset: String,
    pub max_tokens: u32,
    pub timeout_secs: u64,
    pub retries: u32,
    pub local_only: bool,
    pub redact_secrets: bool,
    pub memory_opt_in: bool,
    pub inline_completion: bool,
    pub inline_completion_debounce_ms: u64,
    pub excluded_paths: String,
    pub prompt_templates: Vec<AiPromptTemplate>,
}

impl Default for AiConfig {
    fn default() -> Self {
        Self {
            provider: AiProvider::GitHubCopilot,
            command: "copilot".to_owned(),
            arguments: "-p".to_owned(),
            build_command: String::new(),
            endpoint: default_ai_endpoint(),
            local_endpoint: default_local_ai_endpoint(),
            model: default_ai_model(),
            local_model: default_local_ai_model(),
            temperature: default_ai_temperature(),
            context_tokens: default_ai_context_tokens(),
            context_preset: default_ai_context_preset(),
            max_tokens: default_ai_max_tokens(),
            timeout_secs: default_ai_timeout_secs(),
            retries: default_ai_retries(),
            local_only: false,
            redact_secrets: true,
            memory_opt_in: false,
            inline_completion: false,
            inline_completion_debounce_ms: default_ai_inline_debounce_ms(),
            excluded_paths: ".env\n.env.*\n*.pem\n*.key\n*.p12\n*.pfx\nid_rsa*\nid_ed25519*\ncredentials*\nsecrets*\n.nova/ai/**\n".into(),
            prompt_templates: default_prompt_templates(),
        }
    }
}

impl AiConfig {
    fn provider_defaults(provider: AiProvider) -> Option<(&'static str, &'static str)> {
        match provider {
            AiProvider::GitHubCopilot => Some(("copilot", "-p")),
            AiProvider::Qoder => Some(("qoder", "-p")),
            AiProvider::CustomCommand => None,
            AiProvider::OpenAiCompatible | AiProvider::LocalServer => None,
        }
    }

    pub fn set_provider(&mut self, provider: AiProvider) {
        let previous = self.provider;
        if previous == provider {
            return;
        }
        if let (Some((old_command, old_arguments)), Some((command, arguments))) = (
            Self::provider_defaults(previous),
            Self::provider_defaults(provider),
        ) && self.command.trim() == old_command
            && self.arguments.trim() == old_arguments
        {
            self.command = command.to_owned();
            self.arguments = arguments.to_owned();
        }
        self.provider = provider;
    }

    pub fn active_endpoint(&self) -> &str {
        match self.provider {
            AiProvider::LocalServer => &self.local_endpoint,
            _ => &self.endpoint,
        }
    }

    pub fn active_model(&self) -> &str {
        match self.provider {
            AiProvider::LocalServer => &self.local_model,
            _ => &self.model,
        }
    }

    pub fn apply_preset(&mut self, preset: &str) {
        match preset {
            "compact" => {
                self.context_preset = "compact".into();
                self.context_tokens = 8_000;
                self.max_tokens = 1_024;
            }
            "deep" => {
                self.context_preset = "deep".into();
                self.context_tokens = 64_000;
                self.max_tokens = 8_192;
            }
            _ => {
                self.context_preset = "balanced".into();
                self.context_tokens = default_ai_context_tokens();
                self.max_tokens = default_ai_max_tokens();
            }
        }
    }

    pub fn template_for(&self, kind: AiWorkflowKind) -> String {
        self.prompt_templates
            .iter()
            .find(|template| template.kind == kind && !template.prompt.trim().is_empty())
            .map(|template| template.prompt.clone())
            .unwrap_or_else(|| {
                default_prompt_templates()
                    .into_iter()
                    .find(|template| template.kind == kind)
                    .map(|template| template.prompt)
                    .unwrap_or_default()
            })
    }

    pub fn expand_template(&self, kind: AiWorkflowKind, input: &str) -> String {
        let template = self.template_for(kind);
        if template.contains(AI_TEMPLATE_PLACEHOLDER) {
            template.replace(AI_TEMPLATE_PLACEHOLDER, input)
        } else if input.trim().is_empty() {
            template
        } else {
            format!("{template}\n\n{input}")
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct AiChatMessage {
    pub role: AiChatRole,
    pub content: String,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum AiChatRole {
    User,
    Assistant,
    Thinking,
    Output,
}
