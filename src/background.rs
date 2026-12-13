//! Authoritative background job registry and long-running test monitor.
//!
//! Tracks multi-minute and multi-hour engineering workloads (QEMU guest suites,
//! OS builds, compiler bootstraps, sanitizer runs) with persisted metadata,
//! safe process-ownership checks, completion wakeup notifications, and honest
//! disclosure when an external coding-agent bridge does not expose PID or
//! out-of-turn exit notifications.

use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicU64, Ordering},
        mpsc::{self, Receiver, Sender},
    },
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};

/// Default timeout for tracked background engineering jobs (4 hours).
/// Replaces the previous hardcoded 30-minute boundary so multi-hour QEMU,
/// kernel, compiler, and sanitizer suites are monitored without premature drop.
pub const DEFAULT_BACKGROUND_JOB_TIMEOUT_SECS: u64 = 4 * 60 * 60;

/// Maximum number of persisted background job records kept in workspace state.
pub const MAX_BACKGROUND_JOB_RECORDS: usize = 64;

/// Polling interval for lightweight OS liveness checks on background PIDs.
const MONITOR_POLL_INTERVAL: Duration = Duration::from_millis(250);

/// Lifecycle status of a tracked background job.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum BackgroundJobStatus {
    #[default]
    Running,
    Completed,
    Failed,
    TimedOut,
    Cancelled,
    /// Started by an external coding agent that does not expose a child PID or
    /// structured out-of-turn exit notification.
    UnmonitoredExternal,
}

impl BackgroundJobStatus {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::Completed => "completed",
            Self::Failed => "failed",
            Self::TimedOut => "timed-out",
            Self::Cancelled => "cancelled",
            Self::UnmonitoredExternal => "unmonitored-external",
        }
    }

    pub const fn is_active(self) -> bool {
        matches!(self, Self::Running | Self::UnmonitoredExternal)
    }

    pub const fn is_terminal(self) -> bool {
        !self.is_active()
    }
}

/// Verification semantics of a background job's outcome.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum BackgroundVerificationStatus {
    #[default]
    Pending,
    Passed,
    Failed,
    Unconfirmed,
    Cancelled,
}

impl BackgroundVerificationStatus {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Passed => "passed",
            Self::Failed => "failed",
            Self::Unconfirmed => "unconfirmed",
            Self::Cancelled => "cancelled",
        }
    }
}

/// Authoritative record of a tracked background job or long-running test.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct BackgroundJobRecord {
    pub id: String,
    /// Concise human-readable label (e.g. "QEMU — USB 4Kn integration").
    pub label: String,
    pub command: String,
    pub session_id: String,
    pub lifecycle_phase: String,
    pub executor: String,
    pub provider: String,
    pub started_at_ms: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub completed_at_ms: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pid: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pgid: Option<u32>,
    pub status: BackgroundJobStatus,
    pub last_activity_at_ms: i64,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub last_activity_note: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub log_path: Option<String>,
    pub timeout_seconds: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub completion_result: Option<String>,
    pub verification_status: BackgroundVerificationStatus,
    /// Explicitly populated when an external provider does not expose PID or
    /// structured completion notifications.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub monitoring_limitation: Option<String>,
    /// True once a post-completion continuation notification has been delivered.
    #[serde(default)]
    pub continuation_notified: bool,
}

impl BackgroundJobRecord {
    pub fn elapsed_ms(&self, now_ms: i64) -> u64 {
        let end = self.completed_at_ms.unwrap_or(now_ms);
        end.saturating_sub(self.started_at_ms).max(0) as u64
    }

    pub fn display_label(&self) -> String {
        if !self.label.trim().is_empty() {
            self.label.trim().to_owned()
        } else {
            summarize_command_label(&self.command)
        }
    }
}

/// Event pushed when a monitored background job changes state or finishes.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BackgroundJobEvent {
    pub job_id: String,
    pub status: BackgroundJobStatus,
    pub exit_code: Option<i32>,
    pub summary: String,
}

/// Thread-safe runtime registry for background jobs in the current workspace.
#[derive(Clone, Debug)]
pub struct BackgroundJobManager {
    inner: Arc<Mutex<ManagerState>>,
    seq: Arc<AtomicU64>,
    revision: Arc<AtomicU64>,
    events_tx: Sender<BackgroundJobEvent>,
    events_rx: Arc<Mutex<Receiver<BackgroundJobEvent>>>,
}

#[derive(Debug, Default)]
struct ManagerState {
    jobs: BTreeMap<String, BackgroundJobRecord>,
    /// PIDs spawned directly by this manager (so cancellation NEVER kills
    /// unrelated user processes).
    owned_pids: BTreeMap<String, (u32, Option<u32>)>,
}

impl Default for BackgroundJobManager {
    fn default() -> Self {
        Self::new()
    }
}

impl BackgroundJobManager {
    pub fn new() -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            inner: Arc::new(Mutex::new(ManagerState::default())),
            seq: Arc::new(AtomicU64::new(1)),
            revision: Arc::new(AtomicU64::new(0)),
            events_tx: tx,
            events_rx: Arc::new(Mutex::new(rx)),
        }
    }

    pub fn revision(&self) -> u64 {
        self.revision.load(Ordering::Acquire)
    }

    /// Seeds persisted records on session startup without duplicating active jobs
    /// and reconciles PIDs that exited while GoshCoder was stopped.
    pub fn restore_records(&self, records: &[BackgroundJobRecord]) {
        let now = now_ms();
        let mut guard = lock(&self.inner);
        let mut max_num = 0u64;
        for rec in records {
            if let Some(num) = rec
                .id
                .strip_prefix("bg-")
                .and_then(|s| s.parse::<u64>().ok())
            {
                max_num = max_num.max(num);
            }
            let mut reconciled = rec.clone();
            if reconciled.status == BackgroundJobStatus::Running
                && (reconciled.pid.is_some() || reconciled.pgid.is_some())
            {
                let alive = reconciled.pid.is_some_and(is_process_alive)
                    || reconciled.pgid.is_some_and(is_process_group_alive);
                if !alive {
                    // Process exited while GoshCoder was closed; never fabricate
                    // a successful exit code when the exit status was not observed.
                    reconciled.status = BackgroundJobStatus::Completed;
                    reconciled.completed_at_ms = Some(now);
                    reconciled.last_activity_at_ms = now;
                    reconciled.verification_status = BackgroundVerificationStatus::Unconfirmed;
                    reconciled.completion_result = Some(
                        "Process no longer running on restart; inspect its log or re-verify before assuming pass."
                            .to_owned(),
                    );
                }
            }
            guard.jobs.insert(reconciled.id.clone(), reconciled);
        }
        trim_jobs_locked(&mut guard.jobs);
        let to_watch: Vec<(String, u32, Option<u32>, u64)> = guard
            .jobs
            .values()
            .filter(|j| j.status == BackgroundJobStatus::Running)
            .filter_map(|j| {
                let p = j.pid.or(j.pgid)?;
                Some((j.id.clone(), p, j.pgid, j.timeout_seconds))
            })
            .collect();
        drop(guard);
        let next = max_num.saturating_add(1);
        let _ = self.seq.fetch_max(next, Ordering::AcqRel);
        self.revision.fetch_add(1, Ordering::Release);
        for (id, pid, pgid, timeout) in to_watch {
            self.watch_pid(id, pid, pgid, timeout);
        }
    }

    /// Registers a new background job (preventing duplicates for an already
    /// active job with identical command and active PID/session).
    #[allow(clippy::too_many_arguments)]
    pub fn register(
        &self,
        command: impl Into<String>,
        label: Option<String>,
        session_id: impl Into<String>,
        lifecycle_phase: impl Into<String>,
        executor: impl Into<String>,
        provider: impl Into<String>,
        pid: Option<u32>,
        pgid: Option<u32>,
        owned: bool,
        log_path: Option<String>,
        timeout_seconds: Option<u64>,
        monitoring_limitation: Option<String>,
    ) -> BackgroundJobRecord {
        let command = command.into();
        let session_id = session_id.into();
        let now = now_ms();
        let mut guard = lock(&self.inner);
        // Deduplicate against an already-active job with same command (or same live PID).
        if let Some(existing) = guard.jobs.values().find(|j| {
            j.status.is_active()
                && ((pid.is_some() && j.pid == pid)
                    || (j.command.trim() == command.trim() && j.session_id == session_id))
        }) {
            return existing.clone();
        }
        let id_num = self.seq.fetch_add(1, Ordering::AcqRel);
        let id = format!("bg-{id_num}");
        let status = if monitoring_limitation.is_some() && pid.is_none() {
            BackgroundJobStatus::UnmonitoredExternal
        } else {
            BackgroundJobStatus::Running
        };
        let computed_label = label
            .filter(|l| !l.trim().is_empty())
            .unwrap_or_else(|| summarize_command_label(&command));
        let rec = BackgroundJobRecord {
            id: id.clone(),
            label: computed_label,
            command,
            session_id,
            lifecycle_phase: lifecycle_phase.into(),
            executor: executor.into(),
            provider: provider.into(),
            started_at_ms: now,
            completed_at_ms: None,
            pid,
            pgid,
            status,
            last_activity_at_ms: now,
            last_activity_note: if status == BackgroundJobStatus::UnmonitoredExternal {
                "External agent background task (provider does not expose PID/exit callback)"
                    .to_owned()
            } else {
                "Waiting for completion before continuing".to_owned()
            },
            log_path,
            timeout_seconds: timeout_seconds
                .unwrap_or(DEFAULT_BACKGROUND_JOB_TIMEOUT_SECS)
                .max(10),
            exit_code: None,
            completion_result: None,
            verification_status: BackgroundVerificationStatus::Pending,
            monitoring_limitation,
            continuation_notified: false,
        };
        if owned && let Some(p) = pid {
            guard.owned_pids.insert(id.clone(), (p, pgid));
        }
        guard.jobs.insert(id, rec.clone());
        trim_jobs_locked(&mut guard.jobs);
        drop(guard);
        self.revision.fetch_add(1, Ordering::Release);
        rec
    }

    /// Spawns a lightweight, non-busy OS watcher thread for a registered job
    /// with a known PID/PGID (plus optional log file for activity updates).
    /// When the process exits (or times out), updates the record and pushes a
    /// [`BackgroundJobEvent`] so waiting loops wake immediately.
    pub fn watch_pid(&self, job_id: String, pid: u32, pgid: Option<u32>, timeout_seconds: u64) {
        let manager = self.clone();
        thread::spawn(move || {
            let started = std::time::Instant::now();
            let timeout = Duration::from_secs(timeout_seconds.max(10));
            let mut last_log_len: Option<u64> = None;
            loop {
                let Some(current) = manager.get(&job_id) else {
                    return;
                };
                if current.status.is_terminal() {
                    return;
                }
                if let Some(ref lp) = current.log_path
                    && let Ok(meta) = fs::metadata(lp)
                {
                    let len = meta.len();
                    if last_log_len.is_some_and(|prev| len > prev) {
                        manager.touch_activity(&job_id, "Log output updated");
                    }
                    last_log_len = Some(len);
                }
                let alive = is_process_alive(pid) || pgid.is_some_and(is_process_group_alive);
                if !alive {
                    let tail = current
                        .log_path
                        .as_deref()
                        .and_then(read_log_tail)
                        .unwrap_or_default();
                    let summary = if tail.is_empty() {
                        format!("Background job `{}` exited.", current.display_label())
                    } else {
                        format!(
                            "Background job `{}` exited. Output tail:\n{}",
                            current.display_label(),
                            tail
                        )
                    };
                    // Exit code cannot be retrieved via waitpid for a detached
                    // non-direct descendant; mark verification as Unconfirmed so
                    // GoshCoder never assumes pass without verifying log/result.
                    manager.complete(
                        &job_id,
                        BackgroundJobStatus::Completed,
                        None,
                        BackgroundVerificationStatus::Unconfirmed,
                        summary,
                    );
                    return;
                }
                if started.elapsed() >= timeout {
                    manager.complete(
                        &job_id,
                        BackgroundJobStatus::TimedOut,
                        None,
                        BackgroundVerificationStatus::Unconfirmed,
                        format!(
                            "Background job `{}` exceeded timeout ({timeout_seconds}s) and is still running.",
                            current.display_label()
                        ),
                    );
                    return;
                }
                thread::sleep(MONITOR_POLL_INTERVAL);
            }
        });
    }

    /// Updates last-observed activity timestamp & note for a running job.
    pub fn touch_activity(&self, job_id: &str, note: impl Into<String>) {
        let now = now_ms();
        let mut guard = lock(&self.inner);
        if let Some(rec) = guard.jobs.get_mut(job_id) {
            rec.last_activity_at_ms = now;
            let n = note.into();
            if !n.trim().is_empty() {
                rec.last_activity_note = n;
            }
            drop(guard);
            self.revision.fetch_add(1, Ordering::Release);
        }
    }

    /// Marks a job complete / failed / timed-out / cancelled and emits an event.
    pub fn complete(
        &self,
        job_id: &str,
        status: BackgroundJobStatus,
        exit_code: Option<i32>,
        verification_status: BackgroundVerificationStatus,
        summary: impl Into<String>,
    ) -> Option<BackgroundJobRecord> {
        let summary = summary.into();
        let now = now_ms();
        let mut guard = lock(&self.inner);
        let rec = guard.jobs.get_mut(job_id)?;
        if rec.status.is_terminal() {
            return Some(rec.clone());
        }
        rec.status = status;
        rec.completed_at_ms = Some(now);
        rec.last_activity_at_ms = now;
        rec.exit_code = exit_code;
        rec.verification_status = verification_status;
        rec.completion_result = Some(summary.clone());
        rec.last_activity_note = match (status, exit_code) {
            (BackgroundJobStatus::Completed, Some(0)) => "Completed (exit 0)".to_owned(),
            (BackgroundJobStatus::Completed, Some(c)) => format!("Completed (exit {c})"),
            (BackgroundJobStatus::Completed, None) => "Exited (verify output)".to_owned(),
            (BackgroundJobStatus::Failed, Some(c)) => format!("Failed (exit {c})"),
            (BackgroundJobStatus::Failed, None) => "Failed".to_owned(),
            (BackgroundJobStatus::TimedOut, _) => "Timed out".to_owned(),
            (BackgroundJobStatus::Cancelled, _) => "Cancelled".to_owned(),
            _ => status.as_str().to_owned(),
        };
        let out = rec.clone();
        guard.owned_pids.remove(job_id);
        drop(guard);
        self.revision.fetch_add(1, Ordering::Release);
        let _ = self.events_tx.send(BackgroundJobEvent {
            job_id: job_id.to_owned(),
            status,
            exit_code,
            summary,
        });
        Some(out)
    }

    /// Completes an active job matching a command/tool signature (used when
    /// external bridges like Muse report `BackgroundFinished` by call/command).
    pub fn complete_by_command(
        &self,
        command: &str,
        is_error: bool,
        exit_code: Option<i32>,
        confirmed: bool,
        output: &str,
    ) -> Option<BackgroundJobRecord> {
        let target_id = {
            let guard = lock(&self.inner);
            guard
                .jobs
                .values()
                .rev()
                .find(|j| j.status.is_active() && j.command.trim() == command.trim())
                .map(|j| j.id.clone())
        }?;
        let status = if !confirmed {
            BackgroundJobStatus::TimedOut
        } else if is_error || exit_code.is_some_and(|c| c != 0) {
            BackgroundJobStatus::Failed
        } else {
            BackgroundJobStatus::Completed
        };
        let verification = if !confirmed {
            BackgroundVerificationStatus::Unconfirmed
        } else if status == BackgroundJobStatus::Failed {
            BackgroundVerificationStatus::Failed
        } else {
            BackgroundVerificationStatus::Passed
        };
        let summary = if output.trim().is_empty() {
            format!("Background job `{command}` {}.", status.as_str())
        } else {
            format!(
                "Background job `{command}` {}:\n{}",
                status.as_str(),
                clip_tail(output.trim(), 2_000)
            )
        };
        self.complete(&target_id, status, exit_code, verification, summary)
    }

    /// Safely cancels a job owned by this manager (NEVER kills unrelated user processes).
    pub fn cancel_job(&self, job_id: &str) -> Result<BackgroundJobRecord, String> {
        let owned = {
            let guard = lock(&self.inner);
            if !guard.jobs.contains_key(job_id) {
                return Err(format!("unknown background job {job_id:?}"));
            }
            guard.owned_pids.get(job_id).copied()
        };
        if let Some((pid, pgid)) = owned {
            terminate_owned_process(pid, pgid);
        }
        self.complete(
            job_id,
            BackgroundJobStatus::Cancelled,
            None,
            BackgroundVerificationStatus::Cancelled,
            "Cancelled by user.".to_owned(),
        )
        .ok_or_else(|| format!("background job {job_id:?} could not be cancelled"))
    }

    /// Marks all completed jobs as continuation-notified after dispatching their summary.
    pub fn mark_notified(&self, job_ids: &[String]) {
        let mut guard = lock(&self.inner);
        let mut changed = false;
        for id in job_ids {
            if let Some(rec) = guard.jobs.get_mut(id)
                && !rec.continuation_notified
            {
                rec.continuation_notified = true;
                changed = true;
            }
        }
        drop(guard);
        if changed {
            self.revision.fetch_add(1, Ordering::Release);
        }
    }

    pub fn get(&self, job_id: &str) -> Option<BackgroundJobRecord> {
        lock(&self.inner).jobs.get(job_id).cloned()
    }

    pub fn list(&self) -> Vec<BackgroundJobRecord> {
        let mut items: Vec<BackgroundJobRecord> =
            lock(&self.inner).jobs.values().cloned().collect();
        items.sort_by_key(|j| (j.started_at_ms, j.id.clone()));
        items
    }

    pub fn snapshot_records(&self) -> Vec<BackgroundJobRecord> {
        self.list()
    }

    pub fn has_running(&self) -> bool {
        lock(&self.inner)
            .jobs
            .values()
            .any(|j| j.status.is_active())
    }

    pub fn active_jobs(&self) -> Vec<BackgroundJobRecord> {
        self.list()
            .into_iter()
            .filter(|j| j.status.is_active())
            .collect()
    }

    /// Monitored jobs with a live OS watcher or bridge completion callback.
    pub fn monitored_running_jobs(&self) -> Vec<BackgroundJobRecord> {
        self.list()
            .into_iter()
            .filter(|j| j.status == BackgroundJobStatus::Running)
            .collect()
    }

    /// External jobs whose provider cannot report exit notifications automatically.
    pub fn unmonitored_external_jobs(&self) -> Vec<BackgroundJobRecord> {
        self.list()
            .into_iter()
            .filter(|j| j.status == BackgroundJobStatus::UnmonitoredExternal)
            .collect()
    }

    /// Terminal jobs whose completion has not yet been delivered for continuation.
    pub fn unnotified_finished_jobs(&self) -> Vec<BackgroundJobRecord> {
        self.list()
            .into_iter()
            .filter(|j| j.status.is_terminal() && !j.continuation_notified)
            .collect()
    }

    /// Non-blockingly drains pending completion events.
    pub fn drain_events(&self) -> Vec<BackgroundJobEvent> {
        let rx = lock(&self.events_rx);
        let mut out = Vec::new();
        while let Ok(ev) = rx.try_recv() {
            out.push(ev);
        }
        out
    }

    /// Blocks up to `timeout` waiting for the next completion event (used by
    /// non-interactive `goshcoder run` to await active background jobs without
    /// busy polling).
    pub fn wait_next_event(&self, timeout: Duration) -> Option<BackgroundJobEvent> {
        lock(&self.events_rx).recv_timeout(timeout).ok()
    }
}

/// Builds a concise, readable job label (e.g. "QEMU — USB 4Kn integration").
pub fn summarize_command_label(command: &str) -> String {
    let trimmed = command.trim();
    if trimmed.is_empty() {
        return "Background process".to_owned();
    }
    let lower = trimmed.to_ascii_lowercase();
    let short_cmd: String = trimmed
        .lines()
        .next()
        .unwrap_or(trimmed)
        .trim()
        .chars()
        .take(48)
        .collect();
    if lower.contains("qemu") {
        if lower.contains("usb") {
            return "QEMU — USB integration".to_owned();
        }
        if lower.contains("nvme") {
            return "QEMU — NVMe integration".to_owned();
        }
        if lower.contains("virtio") {
            return "QEMU — VirtIO integration".to_owned();
        }
        if lower.contains("acpi") {
            return "QEMU — ACPI integration".to_owned();
        }
        return format!("QEMU — {short_cmd}");
    }
    short_cmd
}

/// Allocates a private per-job log file path under `<agent_dir>/logs/`.
pub fn allocate_job_log_path(agent_dir: &Path, job_hint: &str) -> Option<PathBuf> {
    let dir = agent_dir.join("logs");
    fs::create_dir_all(&dir).ok()?;
    let safe: String = job_hint
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .take(24)
        .collect();
    Some(dir.join(format!("bg-{}-{}.log", now_ms(), safe)))
}

fn read_log_tail(path: &str) -> Option<String> {
    let content = fs::read_to_string(path).ok()?;
    let trimmed = content.trim();
    if trimmed.is_empty() {
        return None;
    }
    Some(clip_tail(trimmed, 1_500))
}

fn clip_tail(text: &str, max_bytes: usize) -> String {
    if text.len() <= max_bytes {
        return text.to_owned();
    }
    let mut start = text.len().saturating_sub(max_bytes);
    while start < text.len() && !text.is_char_boundary(start) {
        start += 1;
    }
    format!("…{}", &text[start..])
}

fn trim_jobs_locked(jobs: &mut BTreeMap<String, BackgroundJobRecord>) {
    while jobs.len() > MAX_BACKGROUND_JOB_RECORDS {
        let victim = jobs
            .values()
            .filter(|j| j.status.is_terminal())
            .min_by_key(|j| j.started_at_ms)
            .map(|j| j.id.clone())
            .or_else(|| {
                jobs.values()
                    .min_by_key(|j| j.started_at_ms)
                    .map(|j| j.id.clone())
            });
        match victim {
            Some(id) => {
                jobs.remove(&id);
            }
            None => break,
        }
    }
}

/// Safe non-destructive liveness check for a PID (never sends a terminating signal).
pub fn is_process_alive(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    #[cfg(unix)]
    {
        unsafe extern "C" {
            fn kill(pid: i32, sig: i32) -> i32;
        }
        let Ok(p) = i32::try_from(pid) else {
            return false;
        };
        if p <= 0 {
            return false;
        }
        // SAFETY: kill(pid, 0) performs only existence/permission check.
        let rc = unsafe { kill(p, 0) };
        if rc == 0 {
            return true;
        }
        // EPERM means the process exists even if owned differently.
        std::io::Error::last_os_error().raw_os_error() == Some(1)
    }
    #[cfg(windows)]
    {
        use std::ffi::c_void;
        const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
        const STILL_ACTIVE: u32 = 259;
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut c_void;
            fn GetExitCodeProcess(handle: *mut c_void, code: *mut u32) -> i32;
            fn CloseHandle(handle: *mut c_void) -> i32;
        }
        // SAFETY: Standard Win32 read-only process query on `pid`.
        unsafe {
            let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if handle.is_null() {
                return false;
            }
            let mut code = 0u32;
            let ok = GetExitCodeProcess(handle, &mut code) != 0 && code == STILL_ACTIVE;
            CloseHandle(handle);
            ok
        }
    }
    #[cfg(not(any(unix, windows)))]
    {
        false
    }
}

fn is_process_group_alive(pgid: u32) -> bool {
    if pgid == 0 {
        return false;
    }
    #[cfg(unix)]
    {
        unsafe extern "C" {
            fn kill(pid: i32, sig: i32) -> i32;
        }
        let Ok(g) = i32::try_from(pgid) else {
            return false;
        };
        if g <= 0 {
            return false;
        }
        // SAFETY: kill(-pgid, 0) checks process group existence without signalling.
        let rc = unsafe { kill(-g, 0) };
        rc == 0 || std::io::Error::last_os_error().raw_os_error() == Some(1)
    }
    #[cfg(not(unix))]
    {
        is_process_alive(pgid)
    }
}

fn terminate_owned_process(pid: u32, pgid: Option<u32>) {
    #[cfg(unix)]
    {
        const SIGTERM: i32 = 15;
        unsafe extern "C" {
            fn kill(pid: i32, sig: i32) -> i32;
        }
        if let Some(g) = pgid
            && let Ok(gi) = i32::try_from(g)
            && gi > 1
        {
            // SAFETY: Only invoked for process groups explicitly recorded in `owned_pids`.
            unsafe {
                let _ = kill(-gi, SIGTERM);
            }
            return;
        }
        if let Ok(pi) = i32::try_from(pid)
            && pi > 1
        {
            // SAFETY: Only invoked for PIDs explicitly recorded in `owned_pids`.
            unsafe {
                let _ = kill(pi, SIGTERM);
            }
        }
    }
    #[cfg(windows)]
    {
        let _ = pgid;
        use std::ffi::c_void;
        const PROCESS_TERMINATE: u32 = 0x0001;
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut c_void;
            fn TerminateProcess(handle: *mut c_void, exit_code: u32) -> i32;
            fn CloseHandle(handle: *mut c_void) -> i32;
        }
        // SAFETY: Only invoked for PIDs explicitly recorded in `owned_pids`.
        unsafe {
            let handle = OpenProcess(PROCESS_TERMINATE, 0, pid);
            if !handle.is_null() {
                let _ = TerminateProcess(handle, 1);
                CloseHandle(handle);
            }
        }
    }
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn register_deduplicates_active_jobs_and_emits_completion_event() {
        let mgr = BackgroundJobManager::new();
        let j1 = mgr.register(
            "qemu-system-x86_64 -usb 4kn",
            None,
            "sess-1",
            "hardening",
            "claude-code/opus-5.5",
            "claude-code",
            None,
            None,
            false,
            None,
            None,
            None,
        );
        let j2 = mgr.register(
            "qemu-system-x86_64 -usb 4kn",
            None,
            "sess-1",
            "hardening",
            "claude-code/opus-5.5",
            "claude-code",
            None,
            None,
            false,
            None,
            None,
            None,
        );
        assert_eq!(j1.id, j2.id);
        assert_eq!(j1.label, "QEMU — USB integration");
        assert_eq!(j1.timeout_seconds, DEFAULT_BACKGROUND_JOB_TIMEOUT_SECS);
        assert_eq!(mgr.active_jobs().len(), 1);

        let done = mgr
            .complete(
                &j1.id,
                BackgroundJobStatus::Completed,
                Some(0),
                BackgroundVerificationStatus::Passed,
                "All 12 USB 4Kn tests passed",
            )
            .expect("completed");
        assert_eq!(done.status, BackgroundJobStatus::Completed);
        assert_eq!(done.exit_code, Some(0));
        let events = mgr.drain_events();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].job_id, j1.id);
        assert_eq!(mgr.active_jobs().len(), 0);
        assert_eq!(mgr.unnotified_finished_jobs().len(), 1);
        mgr.mark_notified(std::slice::from_ref(&j1.id));
        assert_eq!(mgr.unnotified_finished_jobs().len(), 0);
    }

    #[test]
    fn unmonitored_external_job_is_explicitly_labeled_and_preserved_across_restore() {
        let mgr = BackgroundJobManager::new();
        let rec = mgr.register(
            "Start-Process qemu",
            Some("QEMU — USB 4Kn integration".to_owned()),
            "sess-2",
            "hardening",
            "claude-code/opus-5.5",
            "claude-code",
            None,
            None,
            false,
            None,
            None,
            Some(
                "Claude Code stream-json does not expose child PID or out-of-turn exit events"
                    .to_owned(),
            ),
        );
        assert_eq!(rec.status, BackgroundJobStatus::UnmonitoredExternal);
        assert!(rec.monitoring_limitation.is_some());

        let restored = BackgroundJobManager::new();
        restored.restore_records(&mgr.list());
        assert_eq!(restored.unmonitored_external_jobs().len(), 1);
        assert_eq!(
            restored.unmonitored_external_jobs()[0].label,
            "QEMU — USB 4Kn integration"
        );
    }

    #[test]
    fn watch_pid_detects_real_process_exit_without_assuming_pass() {
        #[cfg(unix)]
        let mut child = std::process::Command::new("sh")
            .args(["-c", "sleep 0.15"])
            .spawn()
            .expect("spawn short sleeper");
        #[cfg(windows)]
        let mut child = std::process::Command::new("cmd")
            .args(["/C", "ping -n 2 127.0.0.1 >nul"])
            .spawn()
            .expect("spawn short sleeper");
        let pid = child.id();
        let mgr = BackgroundJobManager::new();
        let rec = mgr.register(
            "short sleeper",
            Some("Short sleeper".to_owned()),
            "sess-3",
            "hardening",
            "omni/opus-high",
            "omni",
            Some(pid),
            None,
            true,
            None,
            Some(30),
            None,
        );
        mgr.watch_pid(rec.id.clone(), pid, None, 30);
        let _ = child.wait();
        let ev = mgr
            .wait_next_event(Duration::from_secs(5))
            .expect("completion event");
        assert_eq!(ev.job_id, rec.id);
        let final_rec = mgr.get(&rec.id).expect("record");
        assert_eq!(final_rec.status, BackgroundJobStatus::Completed);
        assert_eq!(
            final_rec.verification_status,
            BackgroundVerificationStatus::Unconfirmed
        );
    }
}
