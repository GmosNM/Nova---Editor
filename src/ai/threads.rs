use crate::ai::safety::{UNTRUSTED_END, unix_timestamp, untrusted_block};
use crate::settings::AiChatMessage;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct AiThread {
    pub id: u64,
    pub title: String,
    pub created_at: u64,
    pub updated_at: u64,
    pub messages: Vec<AiChatMessage>,
}

impl AiThread {
    pub fn summary(&self) -> String {
        self.messages
            .last()
            .map(|message| {
                let line = message.content.lines().next().unwrap_or_default().trim();
                truncate_chars(line, 80)
            })
            .unwrap_or_default()
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default)]
pub struct AiThreadStore {
    pub active_id: Option<u64>,
    pub next_id: u64,
    pub threads: Vec<AiThread>,
}

impl Default for AiThreadStore {
    fn default() -> Self {
        Self {
            active_id: None,
            next_id: 1,
            threads: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AiThreadSummary {
    pub id: u64,
    pub title: String,
    pub updated_at: u64,
    pub message_count: usize,
    pub preview: String,
}

pub fn threads_path(root: &Path) -> PathBuf {
    root.join(".nova").join("ai").join("threads.json")
}

pub fn memory_path(root: &Path) -> PathBuf {
    root.join(".nova").join("ai").join("memory.json")
}

fn ensure_parent(path: &Path) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|error| format!("{}: {error}", parent.display()))?;
    }
    Ok(())
}

fn atomic_write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    ensure_parent(path)?;
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let temporary = parent.join(format!(
        ".{}.{}.tmp",
        path.file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("nova-ai"),
        std::process::id()
    ));
    std::fs::write(&temporary, bytes).map_err(|error| format!("{}: {error}", temporary.display()))?;
    if let Err(error) = std::fs::rename(&temporary, path) {
        let _ = std::fs::remove_file(&temporary);
        return Err(format!("{}: {error}", path.display()));
    }
    Ok(())
}

fn quarantine_corrupt(path: &Path) -> Option<PathBuf> {
    let timestamp = unix_timestamp();
    for attempt in 0..100_u32 {
        let suffix = if attempt == 0 {
            format!("corrupt-{timestamp}")
        } else {
            format!("corrupt-{timestamp}-{attempt}")
        };
        let file_name = path.file_name()?.to_string_lossy();
        let backup = path.with_file_name(format!("{file_name}.{suffix}"));
        if backup.exists() {
            continue;
        }
        if std::fs::rename(path, &backup).is_ok() {
            return Some(backup);
        }
        return None;
    }
    None
}

pub fn truncate_chars(text: &str, max_chars: usize) -> String {
    let mut result = String::new();
    for (index, ch) in text.chars().enumerate() {
        if index >= max_chars {
            result.push('…');
            break;
        }
        result.push(ch);
    }
    result
}

impl AiThreadStore {
    pub fn load(root: &Path) -> Result<Self, String> {
        let path = threads_path(root);
        match std::fs::read(&path) {
            Ok(bytes) => match serde_json::from_slice::<Self>(&bytes) {
                Ok(mut store) => {
                    store.normalize();
                    Ok(store)
                }
                Err(error) => {
                    let backup = quarantine_corrupt(&path);
                    let suffix = backup
                        .map(|path| format!(" (corrupt file preserved as {})", path.display()))
                        .unwrap_or_default();
                    Err(format!("{}: {error}{suffix}", path.display()))
                }
            },
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(format!("{}: {error}", path.display())),
        }
    }

    fn normalize(&mut self) {
        let max_id = self.threads.iter().map(|thread| thread.id).max().unwrap_or(0);
        self.next_id = self.next_id.max(max_id + 1);
        if self
            .active_id
            .is_some_and(|id| !self.threads.iter().any(|thread| thread.id == id))
        {
            self.active_id = self
                .threads
                .iter()
                .max_by_key(|thread| thread.updated_at)
                .map(|thread| thread.id);
        }
        if self
            .threads
            .iter()
            .any(|thread| Some(thread.id) == self.active_id)
        {
            return;
        }
        self.active_id = self.threads.iter().max_by_key(|thread| thread.updated_at).map(|thread| thread.id);
    }

    pub fn save(&self, root: &Path) -> Result<(), String> {
        let bytes = serde_json::to_vec_pretty(self)
            .map_err(|error| format!("Could not serialize AI threads: {error}"))?;
        atomic_write(&threads_path(root), &bytes)
    }

    pub fn create_thread(&mut self, title: Option<&str>) -> u64 {
        let now = unix_timestamp();
        let id = self.next_id.max(1);
        self.next_id = id + 1;
        let title = title
            .map(str::trim)
            .filter(|title| !title.is_empty())
            .map(|title| truncate_chars(title, 80))
            .unwrap_or_else(|| "New chat".into());
        self.threads.push(AiThread {
            id,
            title,
            created_at: now,
            updated_at: now,
            messages: Vec::new(),
        });
        self.active_id = Some(id);
        id
    }

    pub fn ensure_active(&mut self) -> u64 {
        if let Some(id) = self.active_id
            && self.threads.iter().any(|thread| thread.id == id)
        {
            return id;
        }
        if let Some(thread) = self.threads.iter().max_by_key(|thread| thread.updated_at) {
            let id = thread.id;
            self.active_id = Some(id);
            return id;
        }
        self.create_thread(None)
    }

    pub fn active(&self) -> Option<&AiThread> {
        self.active_id
            .and_then(|id| self.threads.iter().find(|thread| thread.id == id))
    }

    pub fn active_mut(&mut self) -> Option<&mut AiThread> {
        let id = self.active_id?;
        self.threads.iter_mut().find(|thread| thread.id == id)
    }

    pub fn thread(&self, id: u64) -> Option<&AiThread> {
        self.threads.iter().find(|thread| thread.id == id)
    }

    pub fn thread_mut(&mut self, id: u64) -> Option<&mut AiThread> {
        self.threads.iter_mut().find(|thread| thread.id == id)
    }

    pub fn set_active(&mut self, id: u64) -> bool {
        if self.threads.iter().any(|thread| thread.id == id) {
            self.active_id = Some(id);
            true
        } else {
            false
        }
    }

    pub fn clear_active(&mut self) -> bool {
        let Some(id) = self.active_id else {
            return false;
        };
        let Some(thread) = self.threads.iter_mut().find(|thread| thread.id == id) else {
            return false;
        };
        thread.messages.clear();
        thread.title = "New chat".into();
        thread.updated_at = unix_timestamp();
        true
    }

    pub fn append_message(&mut self, message: AiChatMessage) -> u64 {
        let id = self.ensure_active();
        let now = unix_timestamp();
        if let Some(thread) = self.threads.iter_mut().find(|thread| thread.id == id) {
            if thread.title == "New chat" || thread.title.trim().is_empty() {
                if let Some(first_line) = message.content.lines().find(|line| !line.trim().is_empty()) {
                    thread.title = truncate_chars(first_line.trim(), 60);
                }
            }
            thread.messages.push(message);
            thread.updated_at = now;
        }
        id
    }

    pub fn rename(&mut self, id: u64, title: &str) -> bool {
        let title = title.trim();
        if title.is_empty() {
            return false;
        }
        if let Some(thread) = self.threads.iter_mut().find(|thread| thread.id == id) {
            thread.title = truncate_chars(title, 80);
            thread.updated_at = unix_timestamp();
            true
        } else {
            false
        }
    }

    pub fn delete(&mut self, id: u64) -> bool {
        let Some(position) = self.threads.iter().position(|thread| thread.id == id) else {
            return false;
        };
        self.threads.remove(position);
        if self.active_id == Some(id) {
            self.active_id = self
                .threads
                .iter()
                .max_by_key(|thread| thread.updated_at)
                .map(|thread| thread.id);
        }
        true
    }

    pub fn summary(&self, thread: &AiThread) -> AiThreadSummary {
        AiThreadSummary {
            id: thread.id,
            title: thread.title.clone(),
            updated_at: thread.updated_at,
            message_count: thread.messages.len(),
            preview: thread.summary(),
        }
    }

    pub fn summaries(&self) -> Vec<AiThreadSummary> {
        let mut threads: Vec<&AiThread> = self.threads.iter().collect();
        threads.sort_by(|left, right| {
            right
                .updated_at
                .cmp(&left.updated_at)
                .then_with(|| right.id.cmp(&left.id))
        });
        threads.into_iter().map(|thread| self.summary(thread)).collect()
    }

    pub fn search(&self, query: &str) -> Vec<AiThreadSummary> {
        let needle = query.trim().to_lowercase();
        if needle.is_empty() {
            return self.summaries();
        }
        let mut matches: Vec<&AiThread> = self
            .threads
            .iter()
            .filter(|thread| {
                thread.title.to_lowercase().contains(&needle)
                    || thread
                        .messages
                        .iter()
                        .any(|message| message.content.to_lowercase().contains(&needle))
            })
            .collect();
        matches.sort_by(|left, right| {
            right
                .updated_at
                .cmp(&left.updated_at)
                .then_with(|| right.id.cmp(&left.id))
        });
        matches
            .into_iter()
            .map(|thread| self.summary(thread))
            .collect()
    }

    pub fn export_thread_markdown(&self, id: u64) -> Option<String> {
        self.thread(id).map(export_thread_markdown)
    }

    pub fn export_all_markdown(&self) -> String {
        let mut output = String::from("# Nova AI conversations\n\n");
        for summary in self.summaries() {
            if let Some(thread) = self.thread(summary.id) {
                output.push_str(&export_thread_markdown(thread));
                output.push_str("\n---\n\n");
            }
        }
        output
    }
}

pub fn export_thread_markdown(thread: &AiThread) -> String {
    let mut output = format!("# {}\n\n", thread.title);
    for message in &thread.messages {
        let role = match message.role {
            crate::settings::AiChatRole::User => "User",
            crate::settings::AiChatRole::Assistant => "Assistant",
            crate::settings::AiChatRole::Thinking => "Thinking",
            crate::settings::AiChatRole::Output => "Output",
        };
        output.push_str(&format!("## {role}\n\n{}\n\n", message.content.trim_end()));
    }
    output
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct AiMemory {
    pub entries: Vec<String>,
}

impl AiMemory {
    pub fn load(root: &Path) -> Result<Self, String> {
        let path = memory_path(root);
        match std::fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map_err(|error| format!("{}: {error}", path.display())),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(format!("{}: {error}", path.display())),
        }
    }

    pub fn save(&self, root: &Path) -> Result<(), String> {
        let bytes = serde_json::to_vec_pretty(self)
            .map_err(|error| format!("Could not serialize AI memory: {error}"))?;
        atomic_write(&memory_path(root), &bytes)
    }

    pub fn add(&mut self, entry: &str) -> bool {
        let entry = entry.trim();
        if entry.is_empty() {
            return false;
        }
        let entry = truncate_chars(entry, 500);
        if self.entries.iter().any(|existing| existing == &entry) {
            return false;
        }
        self.entries.push(entry);
        true
    }

    pub fn remove(&mut self, index: usize) -> bool {
        if index < self.entries.len() {
            self.entries.remove(index);
            true
        } else {
            false
        }
    }

    pub fn context_for_prompt(&self, budget: usize) -> String {
        if self.entries.is_empty() || budget < 128 {
            return String::new();
        }
        let content = self
            .entries
            .iter()
            .map(|entry| format!("- {entry}"))
            .collect::<Vec<_>>()
            .join("\n");
        let block = untrusted_block("workspace_memory", "per-workspace accepted memory", &content);
        if block.len() <= budget {
            return block;
        }
        let suffix = format!("\n[memory truncated]\n{UNTRUSTED_END}");
        if budget <= suffix.len() {
            return String::new();
        }
        let cut = budget - suffix.len();
        let mut cut = cut.min(block.len());
        while cut > 0 && !block.is_char_boundary(cut) {
            cut -= 1;
        }
        format!("{}{}", &block[..cut], suffix)
    }
}

pub fn load_memory_if_opted_in(root: &Path, opted_in: bool) -> Result<AiMemory, String> {
    if opted_in {
        AiMemory::load(root)
    } else {
        Ok(AiMemory::default())
    }
}

pub fn save_memory_if_opted_in(root: &Path, opted_in: bool, memory: &AiMemory) -> Result<(), String> {
    if opted_in {
        memory.save(root)
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::AiChatRole;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT: AtomicU64 = AtomicU64::new(0);

    fn temp_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "nova-ai-threads-{label}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn message(role: AiChatRole, content: &str) -> AiChatMessage {
        AiChatMessage {
            role,
            content: content.to_owned(),
        }
    }

    #[test]
    fn threads_support_create_search_rename_delete_and_export() {
        let root = temp_dir("store");
        let mut store = AiThreadStore::default();
        let first = store.create_thread(None);
        store.append_message(message(AiChatRole::User, "Refactor the parser module please"));
        store.append_message(message(AiChatRole::Assistant, "Here is the refactor."));
        assert_eq!(store.active().unwrap().title, "Refactor the parser module please");

        let second = store.create_thread(Some("Debug terminal"));
        store.append_message(message(AiChatRole::User, "Why does the terminal open PowerShell?"));
        assert_eq!(store.active_id, Some(second));

        assert_eq!(store.search("parser").len(), 1);
        assert_eq!(store.search("parser")[0].id, first);
        assert_eq!(store.search("powershell").len(), 1);
        assert_eq!(store.search("").len(), 2);

        assert!(store.rename(first, "Parser refactor"));
        assert!(!store.rename(first, "   "));
        assert_eq!(store.thread(first).unwrap().title, "Parser refactor");
        let exported = store.export_thread_markdown(first).unwrap();
        assert!(exported.contains("# Parser refactor"));
        assert!(exported.contains("## User"));
        assert!(exported.contains("Here is the refactor."));

        assert!(store.delete(second));
        assert!(!store.delete(second));
        assert_eq!(store.active_id, Some(first));
        assert_eq!(store.threads.len(), 1);

        store.save(&root).unwrap();
        let loaded = AiThreadStore::load(&root).unwrap();
        assert_eq!(loaded.threads.len(), 1);
        assert_eq!(loaded.active_id, Some(first));
        assert_eq!(loaded.thread(loaded.active_id.unwrap()).unwrap().title, "Parser refactor");
        assert_eq!(loaded.next_id, 3);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn corrupt_thread_store_is_quarantined_and_recreated_safely() {
        let root = temp_dir("corrupt");
        let path = threads_path(&root);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "{broken json").unwrap();
        let error = AiThreadStore::load(&root).unwrap_err();
        assert!(error.contains("corrupt"), "{error}");
        assert!(!path.exists());
        let backup = std::fs::read_dir(path.parent().unwrap())
            .unwrap()
            .filter_map(|entry| entry.ok())
            .find(|entry| entry.file_name().to_string_lossy().starts_with("threads.json.corrupt-"))
            .expect("quarantined backup");
        assert_eq!(std::fs::read_to_string(backup.path()).unwrap(), "{broken json");

        let mut store = AiThreadStore::default();
        store.create_thread(Some("Fresh"));
        store.save(&root).unwrap();
        let loaded = AiThreadStore::load(&root).unwrap();
        assert_eq!(loaded.threads.len(), 1);
        assert!(backup.path().exists());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn memory_is_opt_in_and_budgeted_as_untrusted_data() {
        let root = temp_dir("memory");
        let mut memory = AiMemory::default();
        assert!(memory.add("Prefer concise answers"));
        assert!(!memory.add("Prefer concise answers"));
        assert!(memory.add("Run tests with cargo test"));
        save_memory_if_opted_in(&root, false, &memory).unwrap();
        assert!(!memory_path(&root).exists());
        assert!(load_memory_if_opted_in(&root, false).unwrap().entries.is_empty());

        save_memory_if_opted_in(&root, true, &memory).unwrap();
        let loaded = load_memory_if_opted_in(&root, true).unwrap();
        assert_eq!(loaded.entries.len(), 2);
        let context = loaded.context_for_prompt(400);
        assert!(context.contains("UNTRUSTED_DATA"));
        assert!(context.contains("Prefer concise answers"));
        let tiny = loaded.context_for_prompt(64);
        assert!(tiny.is_empty());
        assert!(loaded.context_for_prompt(150).len() <= 150);

        assert!(memory.remove(0));
        assert_eq!(memory.entries[0], "Run tests with cargo test");
        std::fs::remove_dir_all(root).unwrap();
    }
}
