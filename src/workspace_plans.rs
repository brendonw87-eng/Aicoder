//! Revisioned, project-scoped collaborative plans. Approval never executes code.
use serde::{Deserialize, Serialize};
use std::{
    fs, io,
    path::{Path, PathBuf},
};
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Approval {
    Draft,
    Approved,
    Rejected,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Task {
    pub title: String,
    pub done: bool,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Milestone {
    pub title: String,
    pub tasks: Vec<Task>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Plan {
    pub id: String,
    pub project: String,
    pub revision: u64,
    pub title: String,
    pub description: String,
    pub milestones: Vec<Milestone>,
    pub approval: Approval,
}
fn invalid(msg: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, msg)
}
fn safe_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}
pub struct PlanStore {
    root: PathBuf,
}
impl PlanStore {
    pub fn open(root: &Path) -> io::Result<Self> {
        fs::create_dir_all(root)?;
        Ok(Self {
            root: root.to_owned(),
        })
    }
    fn path(&self, project: &str, id: &str, revision: u64) -> io::Result<PathBuf> {
        if !safe_id(project) || !safe_id(id) || revision == 0 {
            return Err(invalid("Invalid plan identity"));
        }
        Ok(self
            .root
            .join(project)
            .join(id)
            .join(format!("{revision:020}.json")))
    }
    pub fn load(&self, project: &str, id: &str) -> io::Result<Plan> {
        let first = self.path(project, id, 1)?;
        let mut latest = None;
        for entry in fs::read_dir(first.parent().unwrap())? {
            let entry = entry?;
            let name = entry.file_name();
            let Some(name) = name.to_str() else { continue };
            let Some(n) = name
                .strip_suffix(".json")
                .and_then(|s| s.parse::<u64>().ok())
            else {
                continue;
            };
            if name != format!("{n:020}.json") || n == 0 {
                continue;
            }
            latest = Some(latest.map_or(n, |old: u64| old.max(n)));
        }
        let revision =
            latest.ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "Plan missing"))?;
        let bytes = fs::read(self.path(project, id, revision)?)?;
        if bytes.len() > 262144 {
            return Err(invalid("Plan exceeds size limit"));
        }
        let plan: Plan = serde_json::from_slice(&bytes).map_err(io::Error::other)?;
        if plan.project != project || plan.id != id || plan.revision != revision {
            return Err(invalid("Stored plan identity mismatch"));
        }
        Ok(plan)
    }
    fn publish(&self, plan: &Plan) -> io::Result<()> {
        let path = self.path(&plan.project, &plan.id, plan.revision)?;
        let bytes = serde_json::to_vec_pretty(plan).map_err(io::Error::other)?;
        if bytes.len() > 262144 || plan.title.trim().is_empty() {
            return Err(invalid("Invalid plan content"));
        }
        let dir = path.parent().unwrap();
        fs::create_dir_all(dir)?;
        // Publish immutable revisions atomically, without overwriting a concurrent writer.
        let temporary = dir.join(format!(".{}.tmp", uuid::Uuid::new_v4()));
        let result = (|| {
            use std::io::Write;
            let mut file = fs::OpenOptions::new()
                .create_new(true)
                .write(true)
                .open(&temporary)?;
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
        if latest.revision > 1000 {
            return Err(invalid("History limit exceeded"));
        }
        (1..=latest.revision)
            .map(|revision| {
                let bytes = fs::read(self.path(project, id, revision)?)?;
                if bytes.len() > 262144 {
                    return Err(invalid("Plan exceeds size limit"));
                }
                let plan: Plan = serde_json::from_slice(&bytes).map_err(io::Error::other)?;
                if plan.id != id || plan.project != project || plan.revision != revision {
                    return Err(invalid("Stored plan identity mismatch"));
                }
                Ok(plan)
            })
            .collect()
    }
    pub fn list(&self, project: &str) -> io::Result<Vec<Plan>> {
        if !safe_id(project) {
            return Err(invalid("Invalid project"));
        }
        let entries = match fs::read_dir(self.root.join(project)) {
            Ok(entries) => entries,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(vec![]),
            Err(e) => return Err(e),
        };
        let mut plans = Vec::new();
        for entry in entries {
            let entry = entry?;
            if !entry.file_type()?.is_dir() {
                continue;
            }
            let name = entry.file_name();
            if let Some(id) = name.to_str().filter(|id| safe_id(id)) {
                plans.push(self.load(project, id)?);
                if plans.len() > 1000 {
                    return Err(invalid("Plan count limit exceeded"));
                }
            }
        }
        plans.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(plans)
    }
    pub fn create(&self, project: &str, title: &str, description: &str) -> io::Result<Plan> {
        let plan = Plan {
            id: uuid::Uuid::new_v4().to_string(),
            project: project.into(),
            revision: 1,
            title: title.into(),
            description: description.into(),
            milestones: Vec::new(),
            approval: Approval::Draft,
        };
        self.publish(&plan)?;
        Ok(plan)
    }
    pub fn revise(
        &self,
        project: &str,
        id: &str,
        expected: u64,
        title: String,
        description: String,
        milestones: Vec<Milestone>,
    ) -> io::Result<Plan> {
        let mut plan = self.load(project, id)?;
        if plan.revision != expected {
            return Err(invalid("Stale revision"));
        }
        plan.revision = expected
            .checked_add(1)
            .ok_or_else(|| invalid("Revision overflow"))?;
        plan.title = title;
        plan.description = description;
        plan.milestones = milestones;
        plan.approval = Approval::Draft;
        self.publish(&plan)?;
        Ok(plan)
    }
    pub fn decide(
        &self,
        project: &str,
        id: &str,
        expected: u64,
        approval: Approval,
    ) -> io::Result<Plan> {
        let mut plan = self.load(project, id)?;
        if plan.revision != expected
            || plan.approval != Approval::Draft
            || approval == Approval::Draft
        {
            return Err(invalid("Invalid or stale approval transition"));
        }
        plan.revision = expected
            .checked_add(1)
            .ok_or_else(|| invalid("Revision overflow"))?;
        plan.approval = approval;
        self.publish(&plan)?;
        Ok(plan)
    }
}
/// A durable record of an operator-managed handover, not an execution engine.
/// External progress is explicitly operator-reported, never inferred from approval.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ExecutionState {
    Prepared,
    Started,
    Succeeded,
    Failed,
    Cancelled,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExecutionRecord {
    pub id: String,
    pub project: String,
    pub plan_id: String,
    pub approved_revision: u64,
    pub sequence: u64,
    pub state: ExecutionState,
    pub evidence: String,
}
impl PlanStore {
    fn execution_dir(&self, project: &str, plan_id: &str, id: &str) -> io::Result<PathBuf> {
        if !safe_id(project) || !safe_id(plan_id) || !safe_id(id) {
            return Err(invalid("Invalid execution identity"));
        }
        Ok(self
            .root
            .join(project)
            .join(plan_id)
            .join("executions")
            .join(id))
    }
    fn publish_execution(&self, record: &ExecutionRecord) -> io::Result<()> {
        let dir = self.execution_dir(&record.project, &record.plan_id, &record.id)?;
        let path = dir.join(format!("{:020}.json", record.sequence));
        if record.evidence.len() > 16000 {
            return Err(invalid("Evidence exceeds limit"));
        }
        fs::create_dir_all(&dir)?;
        let temp = dir.join(format!(".{}.tmp", uuid::Uuid::new_v4()));
        let result = (|| {
            use std::io::Write;
            let mut file = fs::OpenOptions::new()
                .create_new(true)
                .write(true)
                .open(&temp)?;
            file.write_all(&serde_json::to_vec_pretty(record).map_err(io::Error::other)?)?;
            file.sync_all()?;
            drop(file);
            fs::hard_link(&temp, &path)
        })();
        let _ = fs::remove_file(&temp);
        result
    }
    pub fn list_executions(
        &self,
        project: &str,
        plan_id: &str,
    ) -> io::Result<Vec<ExecutionRecord>> {
        self.load(project, plan_id)?;
        let root = self.execution_dir(project, plan_id, "placeholder")?;
        let entries = match fs::read_dir(root.parent().unwrap()) {
            Ok(entries) => entries,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(vec![]),
            Err(e) => return Err(e),
        };
        let mut records = Vec::new();
        for entry in entries {
            let entry = entry?;
            if !entry.file_type()?.is_dir() {
                continue;
            }
            if let Some(id) = entry.file_name().to_str().filter(|id| safe_id(id)) {
                records.push(self.execution(project, plan_id, id)?);
                if records.len() > 1000 {
                    return Err(invalid("Execution count limit exceeded"));
                }
            }
        }
        records.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(records)
    }
    pub fn execution_history(
        &self,
        project: &str,
        plan_id: &str,
        id: &str,
    ) -> io::Result<Vec<ExecutionRecord>> {
        let latest = self.execution(project, plan_id, id)?;
        if latest.sequence > 1000 {
            return Err(invalid("Execution history limit exceeded"));
        }
        let dir = self.execution_dir(project, plan_id, id)?;
        (1..=latest.sequence)
            .map(|sequence| {
                let bytes = fs::read(dir.join(format!("{sequence:020}.json")))?;
                if bytes.len() > 131072 {
                    return Err(invalid("Execution record exceeds limit"));
                }
                let record: ExecutionRecord =
                    serde_json::from_slice(&bytes).map_err(io::Error::other)?;
                if record.project != project
                    || record.plan_id != plan_id
                    || record.id != id
                    || record.sequence != sequence
                    || record.approved_revision != latest.approved_revision
                {
                    return Err(invalid("Execution history identity mismatch"));
                }
                Ok(record)
            })
            .collect()
    }
    pub fn prepare_execution(
        &self,
        project: &str,
        plan_id: &str,
        expected: u64,
    ) -> io::Result<ExecutionRecord> {
        let plan = self.load(project, plan_id)?;
        if plan.revision != expected || plan.approval != Approval::Approved {
            return Err(invalid("Current approved revision required"));
        }
        let record = ExecutionRecord {
            id: uuid::Uuid::new_v4().to_string(),
            project: project.into(),
            plan_id: plan_id.into(),
            approved_revision: expected,
            sequence: 1,
            state: ExecutionState::Prepared,
            evidence: String::new(),
        };
        self.publish_execution(&record)?;
        Ok(record)
    }
    pub fn execution(&self, project: &str, plan_id: &str, id: &str) -> io::Result<ExecutionRecord> {
        let dir = self.execution_dir(project, plan_id, id)?;
        let mut latest = 0;
        for entry in fs::read_dir(&dir)? {
            let entry = entry?;
            let name = entry.file_name();
            if let Some(name) = name.to_str()
                && let Some(n) = name
                    .strip_suffix(".json")
                    .and_then(|s| s.parse::<u64>().ok())
                && name == format!("{n:020}.json")
            {
                latest = latest.max(n);
            }
        }
        if latest == 0 {
            return Err(invalid("Execution not found"));
        }
        let bytes = fs::read(dir.join(format!("{latest:020}.json")))?;
        if bytes.len() > 131072 {
            return Err(invalid("Execution record exceeds limit"));
        }
        let record: ExecutionRecord = serde_json::from_slice(&bytes).map_err(io::Error::other)?;
        if record.project != project
            || record.plan_id != plan_id
            || record.id != id
            || record.sequence != latest
        {
            return Err(invalid("Execution identity mismatch"));
        }
        Ok(record)
    }
    pub fn report_execution(
        &self,
        project: &str,
        plan_id: &str,
        id: &str,
        expected: u64,
        state: ExecutionState,
        evidence: String,
    ) -> io::Result<ExecutionRecord> {
        use ExecutionState::*;
        let mut record = self.execution(project, plan_id, id)?;
        if record.sequence != expected
            || !matches!(
                (&record.state, &state),
                (Prepared, Started | Cancelled) | (Started, Succeeded | Failed | Cancelled)
            )
        {
            return Err(invalid("Invalid or stale execution transition"));
        }
        if state == Started {
            let plan = self.load(project, plan_id)?;
            if plan.revision != record.approved_revision || plan.approval != Approval::Approved {
                return Err(invalid("Handover approval is stale"));
            }
        }
        if matches!(state, Succeeded | Failed) && evidence.trim().is_empty() {
            return Err(invalid("Outcome evidence required"));
        }
        record.sequence = expected
            .checked_add(1)
            .ok_or_else(|| invalid("Sequence overflow"))?;
        record.state = state;
        record.evidence = evidence;
        self.publish_execution(&record)?;
        Ok(record)
    }
}

/// Native authorization is separate from operator-reported execution records.
/// The permit is intentionally not serializable or cloneable. The durable claim
/// is never removed or reused, including after a crash.
#[derive(Debug)]
pub struct NativeBuildPermit {
    project: String,
    plan_id: String,
    approved_revision: u64,
    execution_id: String,
    workdir: PathBuf,
}

impl NativeBuildPermit {
    pub fn execution_id(&self) -> &str {
        &self.execution_id
    }

    pub fn workdir(&self) -> &Path {
        &self.workdir
    }

    /// Check again at each future dispatch boundary while holding the project
    /// registry lock. This is authorization, not a filesystem sandbox.
    pub fn validate(
        &self,
        projects: &crate::workspace_projects::ProjectStore,
        plans: &PlanStore,
    ) -> io::Result<()> {
        let (workdir, _) = projects.session_context(&self.project, None)?;
        let plan = plans.load(&self.project, &self.plan_id)?;
        if workdir != self.workdir
            || plan.revision != self.approved_revision
            || plan.approval != Approval::Approved
        {
            return Err(invalid("Native Build authorization is stale"));
        }
        Ok(())
    }
}

impl PlanStore {
    /// Explicit native authorization only; ordinary approval and external
    /// execution records cannot produce this permit. Caller must serialize
    /// project and plan mutations using the registry lock.
    pub fn claim_native_build(
        &self,
        projects: &crate::workspace_projects::ProjectStore,
        project: &str,
        plan_id: &str,
        approved_revision: u64,
        execution_id: &str,
    ) -> io::Result<NativeBuildPermit> {
        if !safe_id(execution_id) {
            return Err(invalid("Invalid native execution identity"));
        }
        let (workdir, _) = projects.session_context(project, None)?;
        let permit = NativeBuildPermit {
            project: project.into(),
            plan_id: plan_id.into(),
            approved_revision,
            execution_id: execution_id.into(),
            workdir,
        };
        permit.validate(projects, self)?;
        // Global identity namespace, not per plan: the same execution cannot
        // be claimed under a different project or revision.
        let dir = self.root.join(".native-build-claims");
        fs::create_dir_all(&dir)?;
        let claims = dir.join(".v2");
        fs::create_dir_all(&claims)?;
        let path = claims.join(format!("claim-{}", execution_id.to_ascii_lowercase()));
        // Also honor claims written by the initial unprefixed implementation.
        if dir.join(execution_id.to_ascii_lowercase()).exists() {
            return Err(invalid("Native execution identity already claimed"));
        }
        use std::io::Write;
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)?;
        let evidence = serde_json::json!({
            "project": project,
            "plan_id": plan_id,
            "approved_revision": approved_revision,
            "execution_id": execution_id,
            "workdir": permit.workdir,
        });
        file.write_all(&serde_json::to_vec(&evidence).map_err(io::Error::other)?)?;
        file.sync_all()?;
        #[cfg(unix)]
        {
            fs::File::open(&claims)?.sync_all()?;
            fs::File::open(&dir)?.sync_all()?;
            fs::File::open(&self.root)?.sync_all()?;
        }
        // Fail closed if approval changed during claim. Never erase a claim.
        permit.validate(projects, self)?;
        Ok(permit)
    }
}

impl PlanStore {
    /// Append immutable execution evidence, never operator-supplied results.
    pub fn native_tool_evidence(
        &self,
        permit: &NativeBuildPermit,
        sequence: usize,
        tool: &str,
        phase: &str,
    ) -> io::Result<()> {
        let dir = self.root.join(".native-build-claims").join(".v2");
        let name = format!(
            "event-{}-{sequence:04}-{phase}.json",
            permit.execution_id.to_ascii_lowercase()
        );
        let evidence = serde_json::json!({
            "project": permit.project,
            "plan_id": permit.plan_id,
            "revision": permit.approved_revision,
            "execution_id": permit.execution_id,
            "sequence": sequence,
            "tool": tool,
            "phase": phase,
        });
        use std::io::Write;
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(dir.join(name))?;
        file.write_all(&serde_json::to_vec(&evidence).map_err(io::Error::other)?)?;
        file.sync_all()?;
        #[cfg(unix)]
        fs::File::open(&dir)?.sync_all()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn native_build_claim_is_scoped_single_use_and_revocable() {
        let root = std::env::temp_dir().join(format!("aicoder-claim-{}", uuid::Uuid::new_v4()));
        let mut projects =
            crate::workspace_projects::ProjectStore::open(&root.join("registry")).unwrap();
        let project = projects.create("A", &root).unwrap();
        let other = projects.create("B", &root).unwrap();
        let plans = PlanStore::open(&root.join("plans")).unwrap();
        let plan = plans.create(&project, "Build", "Design").unwrap();
        assert!(
            plans
                .claim_native_build(&projects, &project, &plan.id, 1, "run-one")
                .is_err()
        );
        plans
            .decide(&project, &plan.id, 1, Approval::Approved)
            .unwrap();
        assert!(
            plans
                .claim_native_build(&projects, &other, &plan.id, 2, "run-one")
                .is_err()
        );
        let permit = plans
            .claim_native_build(&projects, &project, &plan.id, 2, "run-one")
            .unwrap();
        assert_eq!(permit.execution_id(), "run-one");
        permit.validate(&projects, &plans).unwrap();
        let reopened = PlanStore::open(&root.join("plans")).unwrap();
        assert!(
            reopened
                .claim_native_build(&projects, &project, &plan.id, 2, "RUN-ONE")
                .is_err()
        );
        plans
            .revise(&project, &plan.id, 2, "Changed".into(), "".into(), vec![])
            .unwrap();
        assert!(permit.validate(&projects, &plans).is_err());
        assert!(
            plans
                .claim_native_build(&projects, &project, &plan.id, 2, "run-two")
                .is_err()
        );
        plans
            .decide(&project, &plan.id, 3, Approval::Approved)
            .unwrap();
        let second = plans
            .claim_native_build(&projects, &project, &plan.id, 4, "run-two")
            .unwrap();
        projects.delete(&project).unwrap();
        assert!(second.validate(&projects, &plans).is_err());
        drop(projects);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn native_build_legacy_claims_remain_consumed() {
        let root = std::env::temp_dir().join(format!("aicoder-legacy-{}", uuid::Uuid::new_v4()));
        let mut projects =
            crate::workspace_projects::ProjectStore::open(&root.join("registry")).unwrap();
        let project = projects.create("A", &root).unwrap();
        let plans = PlanStore::open(&root.join("plans")).unwrap();
        let plan = plans.create(&project, "Build", "Scope").unwrap();
        plans
            .decide(&project, &plan.id, 1, Approval::Approved)
            .unwrap();
        let claims = root.join("plans").join(".native-build-claims");
        fs::create_dir_all(&claims).unwrap();
        fs::write(claims.join("legacy-run"), b"partial claim").unwrap();
        assert!(
            plans
                .claim_native_build(&projects, &project, &plan.id, 2, "LEGACY-RUN")
                .is_err()
        );
        drop(projects);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn execution_requires_current_approval_and_evidence() {
        let root = std::env::temp_dir().join(format!("aicoder-run-{}", uuid::Uuid::new_v4()));
        let store = PlanStore::open(&root).unwrap();
        let p = store.create("project-a", "Build", "Design").unwrap();
        assert!(store.prepare_execution("project-a", &p.id, 1).is_err());
        store
            .decide("project-a", &p.id, 1, Approval::Approved)
            .unwrap();
        let run = store.prepare_execution("project-a", &p.id, 2).unwrap();
        assert!(store.execution("project-b", &p.id, &run.id).is_err());
        assert!(
            store
                .report_execution(
                    "project-a",
                    &p.id,
                    &run.id,
                    1,
                    ExecutionState::Succeeded,
                    "test".into()
                )
                .is_err()
        );
        let started = store
            .report_execution(
                "project-a",
                &p.id,
                &run.id,
                1,
                ExecutionState::Started,
                "operator started".into(),
            )
            .unwrap();
        assert!(
            store
                .report_execution(
                    "project-a",
                    &p.id,
                    &run.id,
                    2,
                    ExecutionState::Succeeded,
                    "".into()
                )
                .is_err()
        );
        let done = store
            .report_execution(
                "project-a",
                &p.id,
                &run.id,
                started.sequence,
                ExecutionState::Succeeded,
                "operator reported tests".into(),
            )
            .unwrap();
        assert_eq!(
            PlanStore::open(&root)
                .unwrap()
                .execution("project-a", &p.id, &run.id)
                .unwrap(),
            done
        );
        assert_eq!(
            store.list_executions("project-a", &p.id).unwrap(),
            vec![done.clone()]
        );
        assert_eq!(
            store
                .execution_history("project-a", &p.id, &run.id)
                .unwrap()
                .len(),
            3
        );
        assert!(
            store
                .execution_history("project-b", &p.id, &run.id)
                .is_err()
        );
        let stale = store.prepare_execution("project-a", &p.id, 2).unwrap();
        store
            .revise("project-a", &p.id, 2, "Changed".into(), "".into(), vec![])
            .unwrap();
        assert!(
            store
                .report_execution(
                    "project-a",
                    &p.id,
                    &stale.id,
                    1,
                    ExecutionState::Started,
                    "".into()
                )
                .is_err()
        );
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn persistence_scope_and_revision_approval() {
        let root = std::env::temp_dir().join(format!("aicoder-plan-{}", uuid::Uuid::new_v4()));
        let store = PlanStore::open(&root).unwrap();
        let p = store.create("project-a", "Build", "Design first").unwrap();
        assert!(store.load("project-b", &p.id).is_err());
        assert!(store.load("../escape", &p.id).is_err());
        let approved = store
            .decide("project-a", &p.id, 1, Approval::Approved)
            .unwrap();
        assert_eq!(approved.revision, 2);
        assert!(
            store
                .decide("project-a", &p.id, 1, Approval::Rejected)
                .is_err()
        );
        let revised = store
            .revise(
                "project-a",
                &p.id,
                2,
                "Build v2".into(),
                "New scope".into(),
                vec![Milestone {
                    title: "Tests".into(),
                    tasks: vec![Task {
                        title: "Regression".into(),
                        done: false,
                    }],
                }],
            )
            .unwrap();
        assert_eq!(revised.approval, Approval::Draft);
        assert_eq!(
            PlanStore::open(&root)
                .unwrap()
                .load("project-a", &p.id)
                .unwrap(),
            revised
        );
        assert!(
            store
                .revise("project-a", &p.id, 2, "Stale".into(), "".into(), vec![])
                .is_err()
        );
        assert_eq!(store.list("project-a").unwrap(), vec![revised.clone()]);
        assert!(store.list("project-b").unwrap().is_empty());
        assert_eq!(store.history("project-a", &p.id).unwrap().len(), 3);
        assert!(store.history("project-b", &p.id).is_err());
        fs::remove_dir_all(root).unwrap();
    }
}
