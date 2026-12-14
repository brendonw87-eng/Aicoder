//! Revisioned, project-scoped collaborative plans. Approval never executes code.
use serde::{Deserialize, Serialize};
use std::{fs, io, path::{Path, PathBuf}};
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Approval { Draft, Approved, Rejected }
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Task { pub title: String, pub done: bool }
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Milestone { pub title: String, pub tasks: Vec<Task> }
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Plan {
    pub id: String, pub project: String, pub revision: u64,
    pub title: String, pub description: String, pub milestones: Vec<Milestone>,
    pub approval: Approval,
}
fn invalid(msg: &str) -> io::Error { io::Error::new(io::ErrorKind::InvalidInput, msg) }
fn safe_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 128 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}
pub struct PlanStore { root: PathBuf }
impl PlanStore {
    pub fn open(root: &Path) -> io::Result<Self> {
        fs::create_dir_all(root)?;
        Ok(Self { root: root.to_owned() })
    }
    fn path(&self, project: &str, id: &str, revision: u64) -> io::Result<PathBuf> {
        if !safe_id(project) || !safe_id(id) || revision == 0 { return Err(invalid("Invalid plan identity")); }
        Ok(self.root.join(project).join(id).join(format!("{revision:020}.json")))
    }
    pub fn load(&self, project: &str, id: &str) -> io::Result<Plan> {
        let first = self.path(project, id, 1)?;
        let mut latest = None;
        for entry in fs::read_dir(first.parent().unwrap())? {
            let entry = entry?;
            let name = entry.file_name();
            let Some(name) = name.to_str() else { continue };
            let Some(n) = name.strip_suffix(".json").and_then(|s| s.parse::<u64>().ok()) else { continue };
            if name != format!("{n:020}.json") || n == 0 { continue; }
            latest = Some(latest.map_or(n, |old: u64| old.max(n)));
        }
        let revision = latest.ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "Plan missing"))?;
        let bytes = fs::read(self.path(project, id, revision)?)?;
        if bytes.len() > 262144 { return Err(invalid("Plan exceeds size limit")); }
        let plan: Plan = serde_json::from_slice(&bytes).map_err(io::Error::other)?;
        if plan.project != project || plan.id != id || plan.revision != revision {
            return Err(invalid("Stored plan identity mismatch"));
        }
        Ok(plan)
    }
    fn publish(&self, plan: &Plan) -> io::Result<()> {
        let path = self.path(&plan.project, &plan.id, plan.revision)?;
        let bytes = serde_json::to_vec_pretty(plan).map_err(io::Error::other)?;
        if bytes.len() > 262144 || plan.title.trim().is_empty() { return Err(invalid("Invalid plan content")); }
        let dir = path.parent().unwrap();
        fs::create_dir_all(dir)?;
        // Publish immutable revisions atomically, without overwriting a concurrent writer.
        let temporary = dir.join(format!(".{}.tmp", uuid::Uuid::new_v4()));
        let result = (|| {
            use std::io::Write;
            let mut file = fs::OpenOptions::new().create_new(true).write(true).open(&temporary)?;
            file.write_all(&bytes)?;
            file.sync_all()?;
            drop(file);
            fs::hard_link(&temporary, &path)
        })();
        let _ = fs::remove_file(&temporary);
        result
    }
    pub fn history(&self, project: &str, id: &str) -> io::Result<Vec<Plan>> {
        let latest = self.load(project, id)?;
        if latest.revision > 1000 { return Err(invalid("History limit exceeded")); }
        (1..=latest.revision).map(|revision| {
            let bytes = fs::read(self.path(project, id, revision)?)?;
            if bytes.len() > 262144 { return Err(invalid("Plan exceeds size limit")); }
            let plan: Plan = serde_json::from_slice(&bytes).map_err(io::Error::other)?;
            if plan.id != id || plan.project != project || plan.revision != revision {
                return Err(invalid("Stored plan identity mismatch"));
            }
            Ok(plan)
        }).collect()
    }
    pub fn list(&self, project: &str) -> io::Result<Vec<Plan>> {
        if !safe_id(project) { return Err(invalid("Invalid project")); }
        let entries = match fs::read_dir(self.root.join(project)) {
            Ok(entries) => entries,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(vec![]),
            Err(e) => return Err(e),
        };
        let mut plans = Vec::new();
        for entry in entries {
            let entry = entry?;
            if !entry.file_type()?.is_dir() { continue; }
            let name = entry.file_name();
            if let Some(id) = name.to_str().filter(|id| safe_id(id)) {
                plans.push(self.load(project, id)?);
                if plans.len() > 1000 { return Err(invalid("Plan count limit exceeded")); }
            }
        }
        plans.sort_by(|a,b| a.id.cmp(&b.id));
        Ok(plans)
    }
    pub fn create(&self, project: &str, title: &str, description: &str) -> io::Result<Plan> {
        let plan = Plan { id: uuid::Uuid::new_v4().to_string(), project: project.into(), revision: 1,
            title: title.into(), description: description.into(), milestones: Vec::new(), approval: Approval::Draft };
        self.publish(&plan)?;
        Ok(plan)
    }
    pub fn revise(&self, project: &str, id: &str, expected: u64, title: String, description: String, milestones: Vec<Milestone>) -> io::Result<Plan> {
        let mut plan = self.load(project, id)?;
        if plan.revision != expected { return Err(invalid("Stale revision")); }
        plan.revision = expected.checked_add(1).ok_or_else(|| invalid("Revision overflow"))?;
        plan.title = title; plan.description = description; plan.milestones = milestones;
        plan.approval = Approval::Draft;
        self.publish(&plan)?;
        Ok(plan)
    }
    pub fn decide(&self, project: &str, id: &str, expected: u64, approval: Approval) -> io::Result<Plan> {
        let mut plan = self.load(project, id)?;
        if plan.revision != expected || plan.approval != Approval::Draft || approval == Approval::Draft {
            return Err(invalid("Invalid or stale approval transition"));
        }
        plan.revision = expected.checked_add(1).ok_or_else(|| invalid("Revision overflow"))?;
        plan.approval = approval;
        self.publish(&plan)?;
        Ok(plan)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn persistence_scope_and_revision_approval() {
        let root = std::env::temp_dir().join(format!("aicoder-plan-{}", uuid::Uuid::new_v4()));
        let store = PlanStore::open(&root).unwrap();
        let p = store.create("project-a", "Build", "Design first").unwrap();
        assert!(store.load("project-b", &p.id).is_err());
        assert!(store.load("../escape", &p.id).is_err());
        let approved = store.decide("project-a", &p.id, 1, Approval::Approved).unwrap();
        assert_eq!(approved.revision, 2);
        assert!(store.decide("project-a", &p.id, 1, Approval::Rejected).is_err());
        let revised = store.revise("project-a", &p.id, 2, "Build v2".into(), "New scope".into(), vec![
            Milestone { title: "Tests".into(), tasks: vec![Task { title: "Regression".into(), done: false }] }
        ]).unwrap();
        assert_eq!(revised.approval, Approval::Draft);
        assert_eq!(PlanStore::open(&root).unwrap().load("project-a", &p.id).unwrap(), revised);
        assert!(store.revise("project-a", &p.id, 2, "Stale".into(), "".into(), vec![]).is_err());
        assert_eq!(store.list("project-a").unwrap(), vec![revised.clone()]);
        assert!(store.list("project-b").unwrap().is_empty());
        assert_eq!(store.history("project-a", &p.id).unwrap().len(), 3);
        assert!(store.history("project-b", &p.id).is_err());
        fs::remove_dir_all(root).unwrap();
    }
}
