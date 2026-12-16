//! Local project registry. One process owns a registry at a time; changes
//! are append-only snapshots, so an interrupted write cannot replace a
//! previously committed snapshot. Never put credentials in project memory.
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

const MAX_MEMORY_BYTES: usize = 64 * 1024;
const MAX_SNAPSHOT_BYTES: u64 = 16 * 1024 * 1024;

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ConversationMode {
    #[default]
    Chat,
    Plan,
    Audit,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Project {
    pub id: String,
    pub name: String,
    pub workdir: PathBuf,
    pub memories: BTreeMap<String, String>,
    pub conversations: BTreeMap<String, String>,
    #[serde(default)]
    council_history: BTreeMap<String, serde_json::Value>,
    #[serde(default)]
    conversation_modes: BTreeMap<String, ConversationMode>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Registry {
    selected: Option<String>,
    projects: BTreeMap<String, Project>,
    #[serde(default)]
    retired_conversations: BTreeMap<String, ConversationMode>,
}

pub struct ProjectStore {
    root: PathBuf,
    generation: u64,
    registry: Registry,
    // Keep this handle alive for the entire registry ownership lifetime.
    _lock: fs::File,
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

fn validate_label(value: &str) -> io::Result<()> {
    if value.trim().is_empty() || value.len() > 256 || value.chars().any(char::is_control) {
        return Err(invalid("Invalid project, memory or conversation label"));
    }
    Ok(())
}

impl ProjectStore {
    /// root must be a trusted, user-owned application-data directory.
    /// The OS releases the exclusive file lock on process exit, including a crash.
    /// Never unlink the lock file: all contenders must lock the same inode/file.
    /// A legacy lock directory is deliberately rejected; it may have a live owner.
    pub fn open(root: &Path) -> io::Result<Self> {
        fs::create_dir_all(root)?;
        let lock = root.join("registry.lock");
        let guard = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(lock)?;
        guard.try_lock().map_err(io::Error::other)?;
        let mut latest = None;
        for entry in fs::read_dir(root)? {
            let entry = entry?;
            let name = entry.file_name();
            let Some(name) = name.to_str() else { continue };
            let Some(n) = name
                .strip_prefix("registry-")
                .and_then(|v| v.strip_suffix(".json"))
                .and_then(|v| v.parse::<u64>().ok())
            else {
                continue;
            };
            if latest.as_ref().is_none_or(|(old, _)| n > *old) {
                latest = Some((n, entry.path()));
            }
        }
        let (generation, registry) = match latest {
            Some((n, path)) => {
                if fs::metadata(&path)?.len() > MAX_SNAPSHOT_BYTES {
                    return Err(invalid("Registry too large"));
                }
                let data = fs::read(path)?;
                let registry: Registry = serde_json::from_slice(&data).map_err(io::Error::other)?;
                if registry
                    .selected
                    .as_ref()
                    .is_some_and(|id| !registry.projects.contains_key(id))
                {
                    return Err(invalid("Invalid selected project"));
                }
                (n, registry)
            }
            None => (0, Registry::default()),
        };
        Ok(Self {
            root: root.to_path_buf(),
            generation,
            registry,
            _lock: guard,
        })
    }

    fn commit(&mut self, next: Registry) -> io::Result<()> {
        let generation = self
            .generation
            .checked_add(1)
            .ok_or_else(|| invalid("Registry generation exhausted"))?;
        let bytes = serde_json::to_vec(&next).map_err(io::Error::other)?;
        if bytes.len() as u64 > MAX_SNAPSHOT_BYTES {
            return Err(invalid("Registry too large"));
        }
        let temporary = self.root.join(format!("pending-{}", uuid::Uuid::new_v4()));
        let target = self.root.join(format!("registry-{generation}.json"));
        let result = (|| {
            let mut file = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&temporary)?;
            file.write_all(&bytes)?;
            file.sync_all()?;
            drop(file);
            fs::rename(&temporary, &target)?;
            Ok::<(), io::Error>(())
        })();
        if result.is_err() {
            let _ = fs::remove_file(&temporary);
        }
        result?;
        self.registry = next;
        self.generation = generation;
        // Older snapshots are retained for recovery; logical deletion is not
        // physical erasure. A future explicit purge must remove them.
        Ok(())
    }

    /// Remove obsolete registry snapshots. The latest committed generation is
    /// never removed. Caller must hold the registry's exclusive process lock.
    /// This removes files, not secure physical erasure of storage media.
    pub fn purge_obsolete_snapshots(&self) -> io::Result<usize> {
        let mut removed = 0;
        for entry in fs::read_dir(&self.root)? {
            let entry = entry?;
            let name = entry.file_name();
            let Some(name) = name.to_str() else { continue };
            let Some(generation) = name
                .strip_prefix("registry-")
                .and_then(|v| v.strip_suffix(".json"))
                .and_then(|v| v.parse::<u64>().ok())
            else {
                continue;
            };
            if generation < self.generation && entry.file_type()?.is_file() {
                fs::remove_file(entry.path())?;
                removed += 1;
            }
        }
        Ok(removed)
    }

    pub fn list(&self) -> impl Iterator<Item = &Project> {
        self.registry.projects.values()
    }
    pub fn get(&self, id: &str) -> Option<&Project> {
        self.registry.projects.get(id)
    }
    pub fn selected(&self) -> Option<&Project> {
        self.registry
            .selected
            .as_deref()
            .and_then(|id| self.get(id))
    }

    pub fn create(&mut self, name: &str, workdir: &Path) -> io::Result<String> {
        validate_label(name)?;
        let workdir = workdir.canonicalize()?;
        if !workdir.is_dir() {
            return Err(invalid("Project directory required"));
        }
        let id = uuid::Uuid::new_v4().to_string();
        let mut next = self.registry.clone();
        next.projects.insert(
            id.clone(),
            Project {
                id: id.clone(),
                name: name.into(),
                workdir,
                memories: BTreeMap::new(),
                conversations: BTreeMap::new(),
                council_history: BTreeMap::new(),
                conversation_modes: BTreeMap::new(),
            },
        );
        self.commit(next)?;
        Ok(id)
    }

    pub fn select(&mut self, id: &str) -> io::Result<()> {
        let mut next = self.registry.clone();
        if !next.projects.contains_key(id) {
            return Err(invalid("Unknown project"));
        }
        next.selected = Some(id.into());
        self.commit(next)
    }

    pub fn rename(&mut self, id: &str, name: &str) -> io::Result<()> {
        validate_label(name)?;
        self.edit(id, |project| {
            project.name = name.into();
            Ok(())
        })
    }

    /// Removes registry metadata, never the user's working directory.
    pub fn delete(&mut self, id: &str) -> io::Result<()> {
        let mut next = self.registry.clone();
        let project = next
            .projects
            .remove(id)
            .ok_or_else(|| invalid("Unknown project"))?;
        for session_id in project.conversations.keys() {
            next.retired_conversations.insert(
                session_id.clone(),
                project
                    .conversation_modes
                    .get(session_id)
                    .copied()
                    .unwrap_or_default(),
            );
        }
        next.retired_conversations
            .extend(project.conversation_modes);
        if next.selected.as_deref() == Some(id) {
            next.selected = None;
        }
        self.commit(next)
    }

    fn edit(
        &mut self,
        id: &str,
        change: impl FnOnce(&mut Project) -> io::Result<()>,
    ) -> io::Result<()> {
        let mut next = self.registry.clone();
        let project = next
            .projects
            .get_mut(id)
            .ok_or_else(|| invalid("Unknown project"))?;
        change(project)?;
        self.commit(next)
    }

    /// Resolve a project and validate that a requested conversation belongs
    /// to that project before any runtime session is opened.
    pub fn session_context(
        &self,
        id: &str,
        session_id: Option<&str>,
    ) -> io::Result<(PathBuf, String)> {
        let project = self.get(id).ok_or_else(|| invalid("Unknown project"))?;
        if let Some(session_id) = session_id
            && !project.conversations.contains_key(session_id)
        {
            return Err(invalid("Conversation does not belong to this project"));
        }
        let memory = self.retrieve_memory(id, "", 16 * 1024)?;
        Ok((project.workdir.clone(), memory))
    }

    /// Deterministic local lexical retrieval; keys identify curated sources.
    /// Whole entries only, measured after JSON escaping, never truncated.
    pub fn retrieve_memory(&self, id: &str, query: &str, budget: usize) -> io::Result<String> {
        let project = self.get(id).ok_or_else(|| invalid("Unknown project"))?;
        if !(2..=16384).contains(&budget) {
            return Err(invalid("Invalid memory context budget"));
        }
        let terms: std::collections::BTreeSet<_> = query
            .split(|ch: char| !ch.is_alphanumeric())
            .filter(|term| term.chars().count() >= 3)
            .map(str::to_lowercase)
            .collect();
        let mut ranked: Vec<_> = project
            .memories
            .iter()
            .filter_map(|(key, value)| {
                let name = key.to_lowercase();
                let content = value.to_lowercase();
                let priority = ["goal", "decision", "constraint", "requirement"]
                    .iter()
                    .any(|prefix| name.starts_with(prefix));
                let score: usize = terms
                    .iter()
                    .map(|term| {
                        usize::from(name.contains(term)) * 3 + usize::from(content.contains(term))
                    })
                    .sum();
                (priority || terms.is_empty() || score > 0).then_some((priority, score, key, value))
            })
            .collect();
        ranked.sort_by(|a, b| {
            b.0.cmp(&a.0)
                .then_with(|| b.1.cmp(&a.1))
                .then_with(|| a.2.cmp(b.2))
        });
        let mut selected = BTreeMap::new();
        for (_, _, key, value) in ranked {
            selected.insert(key, value);
            if serde_json::to_vec(&selected)
                .map_err(io::Error::other)?
                .len()
                > budget
            {
                selected.remove(key);
            }
        }
        serde_json::to_string(&selected).map_err(io::Error::other)
    }

    /// Council results are separate from curated memory and native session IDs.
    pub fn council_history(&self, id: &str) -> io::Result<&BTreeMap<String, serde_json::Value>> {
        Ok(&self
            .get(id)
            .ok_or_else(|| invalid("Unknown project"))?
            .council_history)
    }

    pub fn save_council_record(
        &mut self,
        id: &str,
        execution: &str,
        record: serde_json::Value,
    ) -> io::Result<()> {
        if execution.len() != 32
            || !execution.bytes().all(|byte| byte.is_ascii_hexdigit())
            || record
                .get("execution_id")
                .and_then(serde_json::Value::as_str)
                != Some(execution)
            || serde_json::to_vec(&record).map_err(io::Error::other)?.len() > 128 * 1024
        {
            return Err(invalid("Invalid Council record"));
        }
        self.edit(id, |project| {
            if project.council_history.len() >= 32
                || project.council_history.contains_key(execution)
            {
                return Err(invalid("Council history full or identity already exists"));
            }
            project.council_history.insert(execution.into(), record);
            Ok(())
        })
    }

    pub fn memory(&self, id: &str, key: &str) -> Option<&str> {
        self.get(id)?.memories.get(key).map(String::as_str)
    }
    pub fn put_memory(&mut self, id: &str, key: &str, value: &str) -> io::Result<()> {
        validate_label(key)?;
        if value.len() > MAX_MEMORY_BYTES {
            return Err(invalid("Memory too large"));
        }
        self.edit(id, |project| {
            project.memories.insert(key.into(), value.into());
            Ok(())
        })
    }
    pub fn delete_memory(&mut self, id: &str, key: &str) -> io::Result<()> {
        self.edit(id, |project| {
            project
                .memories
                .remove(key)
                .ok_or_else(|| invalid("Unknown memory"))?;
            Ok(())
        })
    }

    /// Conversation IDs are opaque metadata, not filesystem paths. The
    /// runtime must separately verify ownership before resuming a session.
    pub fn conversation_mode(&self, id: &str, session_id: &str) -> io::Result<ConversationMode> {
        let project = self.get(id).ok_or_else(|| invalid("Unknown project"))?;
        if !project.conversations.contains_key(session_id) {
            return Err(invalid("Conversation does not belong to this project"));
        }
        Ok(project
            .conversation_modes
            .get(session_id)
            .copied()
            .unwrap_or_default())
    }

    pub fn link_conversation(&mut self, id: &str, session_id: &str, title: &str) -> io::Result<()> {
        self.link_conversation_mode(id, session_id, title, ConversationMode::Chat)
    }

    pub fn link_conversation_mode(
        &mut self,
        id: &str,
        session_id: &str,
        title: &str,
        mode: ConversationMode,
    ) -> io::Result<()> {
        validate_label(session_id)?;
        validate_label(title)?;
        if self.registry.retired_conversations.contains_key(session_id) {
            return Err(invalid("Conversation identity has been retired"));
        }
        if self.list().any(|p| {
            p.id != id
                && (p.conversations.contains_key(session_id)
                    || p.conversation_modes.contains_key(session_id))
        }) {
            return Err(invalid("Conversation belongs to another project"));
        }
        self.edit(id, |project| {
            if (project.conversations.contains_key(session_id)
                || project.conversation_modes.contains_key(session_id))
                && project
                    .conversation_modes
                    .get(session_id)
                    .copied()
                    .unwrap_or_default()
                    != mode
            {
                return Err(invalid("Conversation mode is immutable"));
            }
            project.conversation_modes.insert(session_id.into(), mode);
            project
                .conversations
                .insert(session_id.into(), title.into());
            Ok(())
        })
    }
    pub fn unlink_conversation(&mut self, id: &str, session_id: &str) -> io::Result<()> {
        self.edit(id, |project| {
            project
                .conversation_modes
                .entry(session_id.into())
                .or_default();
            project
                .conversations
                .remove(session_id)
                .ok_or_else(|| invalid("Unknown conversation"))?;
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn council_history_is_project_owned_immutable_and_durable() {
        let root = std::env::temp_dir().join(format!("aicoder-council-{}", uuid::Uuid::new_v4()));
        let mut store = ProjectStore::open(&root).unwrap();
        let a = store.create("A", &root).unwrap();
        let b = store.create("B", &root).unwrap();
        let execution = "a".repeat(32);
        let record = serde_json::json!({"execution_id":execution,"prompt":"Plan","findings":[]});
        store
            .save_council_record(&a, &execution, record.clone())
            .unwrap();
        assert!(
            store
                .save_council_record(&a, &execution, record.clone())
                .is_err()
        );
        assert!(store.council_history(&b).unwrap().is_empty());
        drop(store);
        let mut store = ProjectStore::open(&root).unwrap();
        assert_eq!(
            store.council_history(&a).unwrap().get(&execution),
            Some(&record)
        );
        assert!(store.council_history(&b).unwrap().is_empty());
        store.delete(&a).unwrap();
        assert!(store.council_history(&a).is_err());
        drop(store);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn conversation_mode_survives_restart_and_rejects_relabeling() {
        let root = std::env::temp_dir().join(format!("aicoder-mode-{}", uuid::Uuid::new_v4()));
        let mut store = ProjectStore::open(&root).unwrap();
        let a = store.create("A", &root).unwrap();
        let b = store.create("B", &root).unwrap();
        store
            .link_conversation_mode(&a, "plan", "Plan", ConversationMode::Plan)
            .unwrap();
        assert!(store.link_conversation(&a, "plan", "Chat").is_err());
        store
            .link_conversation_mode(&a, "audit", "Audit", ConversationMode::Audit)
            .unwrap();
        assert!(
            store
                .link_conversation_mode(&a, "audit", "Plan", ConversationMode::Plan)
                .is_err()
        );
        assert!(store.conversation_mode(&b, "audit").is_err());
        assert!(store.conversation_mode(&b, "plan").is_err());
        drop(store);
        let mut store = ProjectStore::open(&root).unwrap();
        assert_eq!(
            store.conversation_mode(&a, "plan").unwrap(),
            ConversationMode::Plan
        );
        assert_eq!(
            store.conversation_mode(&a, "audit").unwrap(),
            ConversationMode::Audit
        );
        store.unlink_conversation(&a, "audit").unwrap();
        assert!(store.link_conversation(&b, "audit", "Chat").is_err());
        store.unlink_conversation(&a, "plan").unwrap();
        assert!(store.link_conversation(&a, "plan", "Chat").is_err());
        assert!(store.link_conversation(&b, "plan", "Chat").is_err());
        drop(store);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn deleted_project_conversations_cannot_be_reassigned() {
        let root = std::env::temp_dir().join(format!("aicoder-retired-{}", uuid::Uuid::new_v4()));
        let mut store = ProjectStore::open(&root).unwrap();
        let a = store.create("A", &root).unwrap();
        let b = store.create("B", &root).unwrap();
        store
            .link_conversation_mode(&a, "plan", "Plan", ConversationMode::Plan)
            .unwrap();
        store.link_conversation(&a, "chat", "Chat").unwrap();
        store.unlink_conversation(&a, "plan").unwrap();
        store.delete(&a).unwrap();
        store.purge_obsolete_snapshots().unwrap();
        drop(store);
        let mut store = ProjectStore::open(&root).unwrap();
        for session_id in ["plan", "chat"] {
            assert!(store.link_conversation(&b, session_id, "Chat").is_err());
            assert!(
                store
                    .link_conversation_mode(&b, session_id, "Plan", ConversationMode::Plan)
                    .is_err()
            );
            assert!(store.session_context(&b, Some(session_id)).is_err());
        }
        drop(store);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn legacy_conversation_defaults_to_chat() {
        let root = std::env::temp_dir().join(format!("aicoder-legacy-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&root).unwrap();
        let data = serde_json::json!({"selected":"a","projects":{"a":{"id":"a","name":"A","workdir":root,"memories":{},"conversations":{"old":"Legacy"}}}});
        fs::write(
            root.join("registry-1.json"),
            serde_json::to_vec(&data).unwrap(),
        )
        .unwrap();
        let mut store = ProjectStore::open(&root).unwrap();
        assert_eq!(
            store.conversation_mode("a", "old").unwrap(),
            ConversationMode::Chat
        );
        assert!(
            store
                .link_conversation_mode("a", "old", "Plan", ConversationMode::Plan)
                .is_err()
        );
        drop(store);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn relevant_memory_prioritizes_curated_decisions_and_fits_serialized_budget() {
        let root = std::env::temp_dir().join(format!("aicoder-retrieval-{}", uuid::Uuid::new_v4()));
        let mut store = ProjectStore::open(&root).unwrap();
        let a = store.create("A", &root).unwrap();
        let b = store.create("B", &root).unwrap();
        store
            .put_memory(&a, "decision", "Use local storage")
            .unwrap();
        store.put_memory(&a, "aaa", "unrelated").unwrap();
        store.put_memory(&a, "storage", "SQLite evidence").unwrap();
        store.put_memory(&b, "secret", "other project").unwrap();
        let result = store.retrieve_memory(&a, "storage", 60).unwrap();
        let data: serde_json::Value = serde_json::from_str(&result).unwrap();
        assert_eq!(data["decision"], "Use local storage");
        assert_eq!(data["storage"], "SQLite evidence");
        assert!(data.get("secret").is_none());
        assert!(data.get("aaa").is_none());
        assert!(result.len() <= 60);
        assert_eq!(store.retrieve_memory(&a, "storage", 60).unwrap(), result);
        store
            .put_memory(&a, "unicode", &"雪\\\"".repeat(100))
            .unwrap();
        assert!(store.retrieve_memory(&a, "unicode", 60).unwrap().len() <= 60);
        drop(store);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn registry_lock_file_retains_exclusion_and_legacy_directory_fails_closed() {
        let root = std::env::temp_dir().join(format!("aicoder-lock-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(root.join("registry.lock")).unwrap();
        assert!(ProjectStore::open(&root).is_err());
        fs::remove_dir(root.join("registry.lock")).unwrap();
        let first = ProjectStore::open(&root).unwrap();
        assert!(ProjectStore::open(&root).is_err());
        drop(first);
        assert!(root.join("registry.lock").is_file());
        let second = ProjectStore::open(&root).unwrap();
        assert!(ProjectStore::open(&root).is_err());
        drop(second);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn project_memory_isolation_and_restart() {
        let root = std::env::temp_dir().join(format!("aicoder-test-{}", uuid::Uuid::new_v4()));
        let mut store = ProjectStore::open(&root).unwrap();
        let a = store.create("A", &root).unwrap();
        let b = store.create("B", &root).unwrap();
        store.select(&a).unwrap();
        store.put_memory(&a, "goal", "alpha").unwrap();
        store.put_memory(&b, "goal", "beta").unwrap();
        store
            .link_conversation(&a, "session-one", "First chat")
            .unwrap();
        assert!(store.link_conversation(&b, "session-one", "Wrong").is_err());
        assert!(store.session_context(&b, Some("session-one")).is_err());
        assert!(store.session_context("missing", None).is_err());
        let (_, context) = store.session_context(&a, Some("session-one")).unwrap();
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&context).unwrap()["goal"],
            "alpha"
        );
        let (_, other) = store.session_context(&b, None).unwrap();
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&other).unwrap()["goal"],
            "beta"
        );
        store
            .put_memory(&b, "oversized", &"x".repeat(16 * 1024))
            .unwrap();
        let (_, bounded) = store.session_context(&b, None).unwrap();
        assert!(bounded.len() <= 16384);
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&bounded).unwrap()["goal"],
            "beta"
        );
        store.delete_memory(&b, "oversized").unwrap();
        assert_eq!(store.memory(&a, "goal"), Some("alpha"));
        assert_eq!(store.memory(&b, "goal"), Some("beta"));
        assert!(ProjectStore::open(&root).is_err());
        drop(store);
        let mut store = ProjectStore::open(&root).unwrap();
        assert_eq!(store.selected().unwrap().id, a);
        assert_eq!(store.memory(&b, "goal"), Some("beta"));
        store.put_memory(&a, "goal", "edited").unwrap();
        store.delete_memory(&a, "goal").unwrap();
        assert_eq!(store.memory(&a, "goal"), None);
        assert_eq!(store.memory(&b, "goal"), Some("beta"));
        assert!(store.purge_obsolete_snapshots().unwrap() > 0);
        assert_eq!(store.purge_obsolete_snapshots().unwrap(), 0);
        drop(store);
        let mut store = ProjectStore::open(&root).unwrap();
        assert_eq!(store.memory(&a, "goal"), None);
        assert_eq!(store.memory(&b, "goal"), Some("beta"));
        store.rename(&b, "Renamed").unwrap();
        store.delete(&a).unwrap();
        assert!(store.selected().is_none());
        assert_eq!(store.get(&b).unwrap().name, "Renamed");
        drop(store);
        fs::remove_dir_all(root).unwrap();
    }
}
