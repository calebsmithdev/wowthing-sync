use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

const INITIAL_BACKOFF: Duration = Duration::from_secs(30);
const MAX_BACKOFF: Duration = Duration::from_secs(5 * 60);

struct Schedule {
    due: Option<Instant>,
    backoff: Option<Duration>,
}

pub struct ReadyUpload {
    pub file: PathBuf,
    backoff: Option<Duration>,
}
impl ReadyUpload {
    pub fn is_retry(&self) -> bool {
        self.backoff.is_some()
    }
}

/// One pending entry per file. Taking work only removes that entry: later changes
/// enqueue another upload, including changes observed after an in-flight request.
#[derive(Default)]
pub struct SyncQueue {
    pending: BTreeMap<PathBuf, Schedule>,
}
impl SyncQueue {
    fn schedule(&mut self, file: PathBuf, due: Instant) {
        self.pending.insert(
            file,
            Schedule {
                due: Some(due),
                backoff: None,
            },
        );
    }
    pub fn changed(&mut self, file: PathBuf, now: Instant) {
        self.schedule(file, now + Duration::from_secs(1));
    }
    pub fn manual(&mut self, files: impl IntoIterator<Item = PathBuf>, now: Instant) {
        for file in files {
            self.schedule(file, now);
        }
    }
    pub fn retry(&mut self, upload: ReadyUpload, now: Instant, retry_after: Option<Duration>) {
        let backoff = upload
            .backoff
            .map_or(INITIAL_BACKOFF, |delay| (delay * 2).min(MAX_BACKOFF));
        let delay = backoff.max(retry_after.unwrap_or_default());
        // A server delay beyond the clock's range can still be overridden by
        // a fresh write or manual sync. Keep any newer scheduled work intact.
        self.pending.entry(upload.file).or_insert(Schedule {
            due: now.checked_add(delay),
            backoff: Some(backoff),
        });
    }
    pub fn next_due(&self) -> Option<Instant> {
        self.pending.values().filter_map(|entry| entry.due).min()
    }
    pub fn take_ready(&mut self, now: Instant) -> Option<ReadyUpload> {
        let file = self
            .pending
            .iter()
            .find(|(_, entry)| entry.due.is_some_and(|due| due <= now))
            .map(|(file, _)| file.clone())?;
        let entry = self.pending.remove(&file)?;
        Some(ReadyUpload {
            file,
            backoff: entry.backoff,
        })
    }
    pub fn retain(&mut self, is_present: impl Fn(&Path) -> bool) {
        self.pending.retain(|file, _| is_present(file));
    }
    pub fn has_fresh_work(&self) -> bool {
        self.pending.values().any(|entry| entry.backoff.is_none())
    }
    pub fn len(&self) -> usize {
        self.pending.len()
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    fn take_file(queue: &mut SyncQueue, now: Instant) -> Option<PathBuf> {
        queue.take_ready(now).map(|upload| upload.file)
    }

    #[test]
    fn deadlines_follow_debounce_and_ready_work_never_requires_a_sleep() {
        let now = Instant::now();
        let mut queue = SyncQueue::default();
        assert_eq!(queue.next_due(), None);
        queue.changed(PathBuf::from("a"), now);
        assert_eq!(queue.next_due(), Some(now + Duration::from_secs(1)));
        queue.manual([PathBuf::from("b"), PathBuf::from("c")], now);
        assert_eq!(queue.next_due(), Some(now));
        assert_eq!(take_file(&mut queue, now), Some(PathBuf::from("b")));
        assert_eq!(queue.next_due(), Some(now));
        assert_eq!(take_file(&mut queue, now), Some(PathBuf::from("c")));
        assert_eq!(queue.next_due(), Some(now + Duration::from_secs(1)));
    }
    #[test]
    fn coalesces_and_waits_for_settled_writes() {
        let mut queue = SyncQueue::default();
        let now = Instant::now();
        let file = PathBuf::from("a");
        queue.changed(file.clone(), now);
        queue.changed(file.clone(), now + Duration::from_millis(900));
        assert_eq!(queue.len(), 1);
        assert!(queue.take_ready(now + Duration::from_secs(1)).is_none());
        assert_eq!(
            take_file(&mut queue, now + Duration::from_secs(2)),
            Some(file)
        );
    }
    #[test]
    fn a_pending_change_survives_discovery_failure_and_recovers() {
        let now = Instant::now();
        let file = PathBuf::from("collector.lua");
        let mut queue = SyncQueue::default();
        queue.changed(file.clone(), now);
        // A failed scan supplies no replacement file list. The worker must not
        // prune pending work until it has a successful discovery result.
        let failed_scan: Result<Vec<PathBuf>, ()> = Err(());
        if let Ok(files) = failed_scan {
            queue.retain(|file| files.iter().any(|entry| entry == file));
        }
        queue.retain(|path| path == file); // recovery, same fingerprint
        assert_eq!(
            take_file(&mut queue, now + Duration::from_secs(2)),
            Some(file)
        );
    }
    #[test]
    fn manual_work_coalesces_and_changes_during_upload_are_retained() {
        let mut queue = SyncQueue::default();
        let now = Instant::now();
        let file = PathBuf::from("a");
        queue.manual([file.clone(), file.clone()], now);
        let in_flight = queue.take_ready(now).unwrap();
        queue.changed(file.clone(), now);
        queue.retry(in_flight, now, None);
        queue.manual([PathBuf::from("b")], now);
        assert_eq!(take_file(&mut queue, now), Some(PathBuf::from("b")));
        assert_eq!(
            take_file(&mut queue, now + Duration::from_secs(1)),
            Some(file)
        );
    }

    #[test]
    fn retries_the_same_file_with_capped_backoff() {
        let mut queue = SyncQueue::default();
        let mut now = Instant::now();
        let file = PathBuf::from("collector.lua");
        queue.manual([file.clone()], now);
        let mut upload = queue.take_ready(now).unwrap();
        for seconds in [30, 60, 120, 240, 300, 300] {
            queue.retry(upload, now, None);
            let due = now + Duration::from_secs(seconds);
            assert_eq!(queue.next_due(), Some(due));
            assert!(queue.take_ready(due - Duration::from_millis(1)).is_none());
            upload = queue.take_ready(due).unwrap();
            assert_eq!(upload.file, file);
            assert!(upload.is_retry());
            now = due;
        }

        // A successful attempt completes the taken work without rescheduling it.
        drop(upload);
        assert_eq!(queue.next_due(), None);
        queue.changed(file, now);
        let changed_due = now + Duration::from_secs(1);
        let upload = queue.take_ready(changed_due).unwrap();
        assert!(!upload.is_retry());
        queue.retry(upload, changed_due, None);
        assert_eq!(queue.next_due(), Some(changed_due + INITIAL_BACKOFF));
    }

    #[test]
    fn honors_retry_after_beyond_the_local_cap() {
        let mut queue = SyncQueue::default();
        let now = Instant::now();
        let file = PathBuf::from("collector.lua");
        queue.manual([file.clone()], now);
        let upload = queue.take_ready(now).unwrap();
        let server_delay = Duration::from_secs(15 * 60);
        queue.retry(upload, now, Some(server_delay));
        assert_eq!(queue.next_due(), Some(now + server_delay));
        assert!(queue.take_ready(now + MAX_BACKOFF).is_none());
        let upload = queue.take_ready(now + server_delay).unwrap();
        assert_eq!(upload.file, file);
        queue.retry(upload, now + server_delay, Some(Duration::from_secs(1)));
        assert_eq!(
            queue.next_due(),
            Some(now + server_delay + INITIAL_BACKOFF * 2)
        );
    }

    #[test]
    fn changes_and_manual_sync_override_retry_backoff_and_removal_prunes_it() {
        let mut queue = SyncQueue::default();
        let now = Instant::now();
        let changed = PathBuf::from("changed.lua");
        let manual = PathBuf::from("manual.lua");
        let removed = PathBuf::from("removed.lua");
        queue.manual([changed.clone(), manual.clone(), removed.clone()], now);
        for _ in 0..3 {
            let upload = queue.take_ready(now).unwrap();
            queue.retry(upload, now, Some(Duration::from_secs(3600)));
        }
        assert!(!queue.has_fresh_work());
        queue.retain(|file| file != removed);
        queue.changed(changed.clone(), now);
        queue.manual([manual.clone()], now);
        assert!(queue.has_fresh_work());
        let upload = queue.take_ready(now).unwrap();
        assert_eq!(upload.file, manual);
        assert!(!upload.is_retry());
        let due = now + Duration::from_secs(1);
        let upload = queue.take_ready(due).unwrap();
        assert_eq!(upload.file, changed);
        assert!(!upload.is_retry());
        assert_eq!(queue.next_due(), None);
    }
}
