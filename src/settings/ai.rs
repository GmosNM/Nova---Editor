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

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum AiProvider {
    #[default]
    GitHubCopilot,
    Qoder,
    CustomCommand,
}

impl AiProvider {
    pub fn label(self) -> &'static str {
        match self {
            Self::GitHubCopilot => "GitHub Copilot",
            Self::Qoder => "Qoder",
            Self::CustomCommand => "Custom command",
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default)]
pub struct AiConfig {
    pub provider: AiProvider,
    pub command: String,
    pub arguments: String,
    pub build_command: String,
}

impl Default for AiConfig {
    fn default() -> Self {
        Self {
            provider: AiProvider::GitHubCopilot,
            command: "copilot".to_owned(),
            arguments: "-p".to_owned(),
            build_command: String::new(),
        }
    }
}

impl AiConfig {
    fn provider_defaults(provider: AiProvider) -> Option<(&'static str, &'static str)> {
        match provider {
            AiProvider::GitHubCopilot => Some(("copilot", "-p")),
            AiProvider::Qoder => Some(("qoder", "-p")),
            AiProvider::CustomCommand => None,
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
