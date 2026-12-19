use super::*;

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub(crate) struct OperationRecord {
    pub timestamp: u64,
    pub repo: String,
    pub action: String,
    pub summary: String,
    pub undo_hint: Option<String>,
}

impl OperationRecord {
    pub fn time_label(&self) -> String {
        format_unix_utc(self.timestamp as i64)
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct OperationLog {
    pub records: Vec<OperationRecord>,
    pub path: Option<PathBuf>,
}

impl OperationLog {
    pub fn load(config_dir: Option<&Path>) -> Self {
        let path = config_dir.map(|dir| dir.join("git-operations.json"));
        let records = path
            .as_ref()
            .and_then(|path| fs::read(path).ok())
            .and_then(|bytes| serde_json::from_slice::<Vec<OperationRecord>>(&bytes).ok())
            .unwrap_or_default();
        Self { records, path }
    }

    pub fn record(
        &mut self,
        repo: &Path,
        action: impl Into<String>,
        summary: impl Into<String>,
        undo_hint: Option<String>,
    ) {
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_secs())
            .unwrap_or(0);
        self.records.push(OperationRecord {
            timestamp,
            repo: repo.display().to_string(),
            action: action.into(),
            summary: summary.into(),
            undo_hint,
        });
        if self.records.len() > 200 {
            let excess = self.records.len() - 200;
            self.records.drain(0..excess);
        }
        self.save();
    }

    fn save(&self) {
        let Some(path) = &self.path else {
            return;
        };
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(bytes) = serde_json::to_vec_pretty(&self.records) {
            let _ = atomic_replace_file(path, &bytes);
        }
    }
}
