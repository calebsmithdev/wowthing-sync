//! These tests start SyncService itself, with real capability reads, HTTP requests,
//! queue/retry orchestration and atomic Preferences. No Tauri window or OS secrets.
use super::*;
use std::{
    io::{Read, Write},
    net::{Shutdown, TcpListener, TcpStream},
};

struct Server {
    endpoint: String,
    requests: Arc<Mutex<Vec<serde_json::Value>>>,
    events: Arc<Mutex<Vec<String>>>,
    stop: Arc<AtomicBool>,
    thread: Option<thread::JoinHandle<()>>,
}
impl Server {
    fn new(responses: Vec<(u16, Duration)>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let endpoint = format!("http://{}/upload/", listener.local_addr().unwrap());
        let requests = Arc::new(Mutex::new(Vec::new()));
        let output = requests.clone();
        let events = Arc::new(Mutex::new(Vec::new()));
        let trace = events.clone();
        let stop = Arc::new(AtomicBool::new(false));
        let stopping = stop.clone();
        let responses = Arc::new(responses);
        let thread = thread::spawn(move || {
            let mut handlers = Vec::new();
            while !stopping.load(Ordering::Acquire) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let responses = responses.clone();
                        let output = output.clone();
                        let stopping = stopping.clone();
                        let trace = trace.clone();
                        handlers.push(thread::spawn(move || {
                            serve(stream, responses, output, trace, stopping)
                        }));
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(5))
                    }
                    Err(error) => panic!("mock accept failed: {error}"),
                }
            }
            for handler in handlers {
                handler.join().unwrap();
            }
        });
        Self {
            endpoint,
            requests,
            events,
            stop,
            thread: Some(thread),
        }
    }
    fn bodies(&self) -> Vec<String> {
        self.requests
            .lock()
            .unwrap()
            .iter()
            .map(|v| v["luaFile"].as_str().unwrap().to_string())
            .collect()
    }
}
impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        self.thread.take().unwrap().join().unwrap();
    }
}
fn serve(
    mut stream: TcpStream,
    responses: Arc<Vec<(u16, Duration)>>,
    requests: Arc<Mutex<Vec<serde_json::Value>>>,
    events: Arc<Mutex<Vec<String>>>,
    stop: Arc<AtomicBool>,
) {
    // Winsock inherits the nonblocking listener's mode on accepted sockets.
    // The request handler uses blocking reads with explicit deadlines.
    stream.set_nonblocking(false).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    stream
        .set_write_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    let mut bytes = Vec::new();
    let mut buffer = [0; 4096];
    let response = loop {
        let count = match stream.read(&mut buffer) {
            Ok(0) => return, // Cancellation may abandon a connected request.
            Err(error) => {
                events.lock().unwrap().push(format!("read: {error}"));
                return;
            }
            Ok(count) => count,
        };
        bytes.extend_from_slice(&buffer[..count]);
        if let Some(end) = bytes.windows(4).position(|v| v == b"\r\n\r\n") {
            let headers = String::from_utf8_lossy(&bytes[..end]);
            // Only uploads carry a body; local port probes may also reach this listener.
            let Some(len) = headers.lines().find_map(|line| {
                line.to_ascii_lowercase()
                    .strip_prefix("content-length: ")
                    .map(str::to_owned)
            }) else {
                return;
            };
            let len: usize = len.parse().unwrap();
            if bytes.len() >= end + 4 + len {
                let body: serde_json::Value =
                    serde_json::from_slice(&bytes[end + 4..end + 4 + len]).unwrap();
                assert_eq!(body["apiKey"], "synthetic-worker-key");
                let mut requests = requests.lock().unwrap();
                let response = responses
                    .get(requests.len())
                    .copied()
                    .unwrap_or((200, Duration::ZERO));
                requests.push(body);
                events.lock().unwrap().push(format!(
                    "request {}: HTTP {}",
                    requests.len(),
                    response.0
                ));
                break response;
            }
        }
    };
    let start = Instant::now();
    while start.elapsed() < response.1 && !stop.load(Ordering::Acquire) {
        thread::sleep(Duration::from_millis(5));
    }
    // Send complete headers, then half-close and wait for the peer to close so
    // the fixture completes a graceful HTTP/TCP exchange on every platform.
    let reply = format!(
        "HTTP/1.1 {} Fixture\r\nContent-Length: 0\r\nConnection: close\r\nRetry-After: 0\r\n\r\n",
        response.0
    );
    if let Err(error) = stream
        .write_all(reply.as_bytes())
        .and_then(|()| stream.shutdown(Shutdown::Write))
    {
        events.lock().unwrap().push(format!("response: {error}"));
        return;
    }
    // The read timeout bounds cleanup even if a client does not close.
    while let Ok(count) = stream.read(&mut buffer) {
        if count == 0 {
            break;
        }
    }
}
#[test]
fn mock_server_reads_delayed_requests_on_nonblocking_accepted_sockets() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let mut client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    client
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    client
        .set_write_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    let accepting = Instant::now();
    let stream = loop {
        match listener.accept() {
            Ok((stream, _)) => break stream,
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                assert!(accepting.elapsed() < Duration::from_secs(3));
                thread::sleep(Duration::from_millis(5));
            }
            Err(error) => panic!("mock accept failed: {error}"),
        }
    };
    // Reproduce Windows inheritance on every platform, exercising serve itself.
    stream.set_nonblocking(true).unwrap();
    let requests = Arc::new(Mutex::new(Vec::new()));
    let events = Arc::new(Mutex::new(Vec::new()));
    let output = requests.clone();
    let trace = events.clone();
    let handler = thread::spawn(move || {
        serve(
            stream,
            Arc::new(vec![(200, Duration::ZERO)]),
            output,
            trace,
            Arc::new(AtomicBool::new(false)),
        )
    });
    thread::sleep(Duration::from_millis(250));
    let body = serde_json::json!({
        "apiKey": "synthetic-worker-key",
        "luaFile": "delayed request"
    })
    .to_string();
    write!(
        client,
        "POST /upload/ HTTP/1.1\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
    .unwrap();
    let mut reply = String::new();
    client.read_to_string(&mut reply).unwrap();
    drop(client);
    handler.join().unwrap();
    assert!(reply.starts_with("HTTP/1.1 200 "), "{reply:?}");
    assert_eq!(requests.lock().unwrap().len(), 1);
    assert_eq!(requests.lock().unwrap()[0]["luaFile"], "delayed request");
    assert_eq!(*events.lock().unwrap(), ["request 1: HTTP 200"]);
}
#[derive(Clone)]
struct Io {
    store: Arc<crate::preferences::Preferences>,
    endpoint: String,
    timeout: Duration,
    notifications: Arc<Mutex<Vec<BatchSummary>>>,
    key: Result<Option<String>, String>,
    states: Arc<Mutex<Vec<SyncStatus>>>,
    key_reads: Arc<AtomicU64>,
    watcher_setup_attempts: Arc<AtomicU64>,
    watcher_setup_fails: bool,
}
impl WorkerIo for Io {
    fn preferences(&self) -> Result<Arc<crate::preferences::Preferences>, String> {
        Ok(self.store.clone())
    }
    fn key(&self) -> Result<Option<String>, String> {
        self.key_reads.fetch_add(1, Ordering::Release);
        self.key.clone()
    }
    fn reload(&self) {}
    fn emit(&self, status: &SyncStatus) {
        self.states.lock().unwrap().push(status.clone());
    }

    fn notify(&self, summary: BatchSummary) -> Result<(), String> {
        self.notifications.lock().unwrap().push(summary);
        Ok(())
    }
    fn watcher_setup_fails(&self) -> bool {
        self.watcher_setup_attempts.fetch_add(1, Ordering::Release);
        self.watcher_setup_fails
    }
    fn endpoint(&self) -> &str {
        &self.endpoint
    }
    fn client(&self) -> Result<reqwest::Client, String> {
        reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(self.timeout)
            .build()
            .map_err(|e| e.to_string())
    }
}
fn file(root: &Path, account: &str, body: &str) -> PathBuf {
    let path = root.join(format!(
        "WTF/Account/{account}/SavedVariables/WoWthing_Collector.lua"
    ));
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, body).unwrap();
    path
}
fn io(temp: &tempfile::TempDir, server: &Server) -> Io {
    Io {
        store: Arc::new(
            crate::preferences::Preferences::load(temp.path().join("settings.json")).unwrap(),
        ),
        endpoint: server.endpoint.clone(),
        timeout: Duration::from_secs(3),
        notifications: Default::default(),
        key: Ok(Some("synthetic-worker-key".into())),
        states: Default::default(),
        key_reads: Default::default(),
        watcher_setup_attempts: Default::default(),
        watcher_setup_fails: false,
    }
}
fn wait(label: &str, condition: impl Fn() -> bool) {
    wait_with_diagnostics(label, condition, String::new);
}
fn wait_with_diagnostics(
    label: &str,
    condition: impl Fn() -> bool,
    diagnostics: impl Fn() -> String,
) {
    wait_with_timeout(label, Duration::from_secs(15), condition, diagnostics);
}
fn wait_with_timeout(
    label: &str,
    timeout: Duration,
    condition: impl Fn() -> bool,
    diagnostics: impl Fn() -> String,
) {
    let start = Instant::now();
    while !condition() {
        assert!(
            start.elapsed() < timeout,
            "timed out: {label}; {}",
            diagnostics()
        );
        thread::sleep(Duration::from_millis(10));
    }
}
// cap-std opens directories without FILE_SHARE_DELETE, so on Windows deleting a
// directory fails with ERROR_SHARING_VIOLATION (32) while a polling scan holds
// it open. Scans are short, so retry until the scan releases it (#100).
fn remove_during_scans(label: &str, remove: impl Fn() -> std::io::Result<()>) {
    const ERROR_SHARING_VIOLATION: i32 = 32;
    let start = Instant::now();
    loop {
        match remove() {
            Ok(()) => return,
            Err(error)
                if cfg!(windows)
                    && error.raw_os_error() == Some(ERROR_SHARING_VIOLATION)
                    && start.elapsed() < Duration::from_secs(15) =>
            {
                thread::sleep(Duration::from_millis(10));
            }
            Err(error) => panic!("{label}: {error}"),
        }
    }
}
fn configure(service: &SyncService, root: &Path) {
    service
        .configure(Some(crate::collector_fs::ApprovedRoot::open(root).unwrap()))
        .unwrap();
}

// Key reads precede scanning. Three further passes guarantee at least two
// completed scans, even if the last observed pass is still in progress.
fn wait_for_worker_passes(io: &Io, passes: u64) {
    let initial = io.key_reads.load(Ordering::Acquire);
    wait("repeated worker passes", || {
        io.key_reads.load(Ordering::Acquire) >= initial + passes
    });
}

#[test]
fn real_worker_bounds_legacy_history_in_memory_without_startup_writes() {
    let temp = tempfile::tempdir().unwrap();
    let server = Server::new(vec![]);
    let mut io = io(&temp, &server);
    let history: BTreeMap<_, _> = (0..900)
        .map(|index| {
            (
                format!(
                    "/old-root/{}-{index}/WoWthing_Collector.lua",
                    "雪\\\"".repeat(90)
                ),
                index,
            )
        })
        .collect();
    io.store
        .commit("account-uploads", Some(serde_json::json!(history)))
        .unwrap();
    let original = std::fs::read(temp.path().join("settings.json")).unwrap();
    io.key = Ok(None);
    let service = SyncService::start_with_io(io.clone());
    wait("bounded history hydration", || {
        !service.snapshot().uploads.is_empty()
    });
    let uploads = service.snapshot().uploads;
    assert!(uploads.len() < history.len());
    assert!(serde_json::to_vec(&uploads).unwrap().len() <= MAX_UPLOAD_HISTORY_BYTES);
    assert_eq!(uploads.values().max(), Some(&899));
    service.shutdown();
    assert_eq!(
        std::fs::read(temp.path().join("settings.json")).unwrap(),
        original
    );
    assert_eq!(
        io.store.get("account-uploads"),
        Some(serde_json::json!(history))
    );
    assert!(server.bodies().is_empty());
}

#[test]
fn real_worker_bounds_history_through_account_and_root_churn_and_restart() {
    let temp = tempfile::tempdir().unwrap();
    let server = Server::new(vec![]);
    let io = io(&temp, &server);
    let base = crate::collector_fs::display_path(&temp.path().canonicalize().unwrap());
    let mut root = base.join("root-0");
    let mut collector = file(&root, "CURRENT", "root 0");
    let history: BTreeMap<_, _> = (0..900)
        .map(|index| {
            (
                format!(
                    "/old-root/{}/WTF/Account/{index}/SavedVariables/WoWthing_Collector.lua",
                    "雪\\\"".repeat(90)
                ),
                index,
            )
        })
        .collect();
    io.store
        .commit_many([
            ("program-folder", Some(serde_json::json!(root))),
            ("account-uploads", Some(serde_json::json!(history))),
            (
                "api-key-local",
                Some(serde_json::json!("unrelated-synthetic-key")),
            ),
            ("notifications-enabled", Some(serde_json::json!(false))),
        ])
        .unwrap();
    let service = SyncService::start_with_io(io.clone());
    wait("legacy history replaced by current account", || {
        let status = service.snapshot();
        status.uploads.len() == 1 && status.last_success.is_some()
    });
    // Multiple root changes must replace history, rather than accumulate it.
    for index in 1..4 {
        root = base.join(format!("root-{index}"));
        collector = file(&root, "CURRENT", &format!("root {index}"));
        io.store
            .commit("program-folder", Some(serde_json::json!(root)))
            .unwrap();
        configure(&service, &root);
        wait("new root history persisted", || {
            service.snapshot().uploads.len() == 1
                && io.store.get("account-uploads").is_some_and(|value| {
                    value[crate::collector_fs::display_path(&collector)
                        .to_string_lossy()
                        .as_ref()]
                    .as_u64()
                    .is_some()
                })
        });
    }
    for index in 0..3 {
        std::fs::remove_file(&collector).unwrap();
        collector = file(&root, &format!("NEW-{index}"), &format!("account {index}"));
        service.manual().unwrap();
        wait("account churn prunes prior account", || {
            let history = io.store.get("account-uploads").unwrap();
            history.as_object().unwrap().len() == 1
                && history[crate::collector_fs::display_path(&collector)
                    .to_string_lossy()
                    .as_ref()]
                .as_u64()
                .is_some()
        });
    }
    let uploads = service.snapshot().uploads;
    let last_success = service.snapshot().last_success;
    // An empty (present but unreadable) collector retains its last good time.
    std::fs::write(&collector, "").unwrap();
    service.manual().unwrap();
    wait("empty collector failure", || {
        !service.snapshot().failures.is_empty()
    });
    assert_eq!(service.snapshot().uploads, uploads);
    // A failed whole scan cannot establish that any account disappeared.
    for index in 0..1000 {
        std::fs::write(root.join(format!("WTF/Account/EXCESS-{index}")), "").unwrap();
    }
    service.manual().unwrap();
    wait("incomplete scan", || {
        service
            .snapshot()
            .error
            .is_some_and(|error| error.contains("too many entries"))
    });
    assert_eq!(service.snapshot().uploads, uploads);
    for index in 0..1000 {
        std::fs::remove_file(root.join(format!("WTF/Account/EXCESS-{index}"))).unwrap();
    }
    service.manual().unwrap();
    wait("scan recovers with failed-present collector", || {
        service
            .snapshot()
            .error
            .is_some_and(|error| error.contains("No readable"))
    });
    assert_eq!(service.snapshot().uploads, uploads);
    service.shutdown();
    let store =
        Arc::new(crate::preferences::Preferences::load(temp.path().join("settings.json")).unwrap());
    assert_eq!(
        store.get("api-key-local"),
        Some(serde_json::json!("unrelated-synthetic-key"))
    );
    assert_eq!(
        store.get("notifications-enabled"),
        Some(serde_json::json!(false))
    );
    let service = SyncService::start_with_io(Io {
        store: store.clone(),
        ..io.clone()
    });
    wait("restart retains current account timestamp", || {
        service.snapshot().uploads == uploads && service.snapshot().last_success == last_success
    });
    // A successful empty scan persists pruning even without another upload.
    std::fs::remove_file(&collector).unwrap();
    service.manual().unwrap();
    wait("empty history persisted", || {
        store.get("account-uploads") == Some(serde_json::json!({}))
    });
    service.shutdown();
    let reloaded =
        crate::preferences::Preferences::load(temp.path().join("settings.json")).unwrap();
    assert_eq!(reloaded.get("account-uploads"), Some(serde_json::json!({})));
    assert_eq!(
        reloaded.get("last-success").and_then(|v| v.as_u64()),
        last_success
    );
    assert_eq!(server.bodies().len(), 7);
}

#[test]
fn real_worker_attempts_failed_watcher_setup_once_until_reconfigured_or_scan_error() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("_retail_");
    file(&root, "GOOD", "initial");
    let server = Server::new(vec![]);
    let mut io = io(&temp, &server);
    io.watcher_setup_fails = true;
    io.store
        .commit("program-folder", Some(serde_json::json!(root)))
        .unwrap();
    let service = SyncService::start_with_io(io.clone());
    wait("initial upload with failed watcher setup", || {
        service.snapshot().last_success.is_some()
    });
    wait_for_worker_passes(&io, 3);
    assert_eq!(io.watcher_setup_attempts.load(Ordering::Acquire), 1);

    // Even reconfiguring the same directory explicitly permits a new attempt.
    configure(&service, &root);
    wait("configured watcher setup", || {
        io.watcher_setup_attempts.load(Ordering::Acquire) == 2
    });
    wait_for_worker_passes(&io, 3);
    assert_eq!(io.watcher_setup_attempts.load(Ordering::Acquire), 2);

    // The scan limit counts all entries. Regular files trigger the same error
    // without Windows directory capabilities blocking concurrent removal.
    for index in 0..1000 {
        std::fs::write(root.join(format!("WTF/Account/EXCESS-{index}")), "").unwrap();
    }
    wait("root discarded after scan error", || {
        service
            .snapshot()
            .error
            .is_some_and(|e| e.contains("too many entries"))
    });
    wait_for_worker_passes(&io, 3);
    assert_eq!(io.watcher_setup_attempts.load(Ordering::Acquire), 2);
    for index in 0..1000 {
        std::fs::remove_file(root.join(format!("WTF/Account/EXCESS-{index}"))).unwrap();
    }
    wait("watcher setup after scan recovery", || {
        io.watcher_setup_attempts.load(Ordering::Acquire) == 3
    });
    wait_for_worker_passes(&io, 3);
    service.shutdown();
    assert_eq!(io.watcher_setup_attempts.load(Ordering::Acquire), 3);
}

#[cfg(unix)]
#[test]
fn real_worker_retries_failed_watcher_setup_for_replaced_root() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("_retail_");
    file(&root, "GOOD", "initial");
    let server = Server::new(vec![]);
    let mut io = io(&temp, &server);
    io.watcher_setup_fails = true;
    io.store
        .commit("program-folder", Some(serde_json::json!(root)))
        .unwrap();
    let service = SyncService::start_with_io(io.clone());
    wait("initial upload with failed watcher setup", || {
        service.snapshot().last_success.is_some()
    });
    wait_for_worker_passes(&io, 3);
    assert_eq!(io.watcher_setup_attempts.load(Ordering::Acquire), 1);

    let staged = temp.path().join("staged");
    file(&staged, "GOOD", "replacement");
    std::fs::rename(&root, temp.path().join("backup")).unwrap();
    std::fs::rename(&staged, &root).unwrap();
    wait("replacement upload", || {
        server.bodies().contains(&"replacement".into())
    });
    wait_for_worker_passes(&io, 3);
    assert_eq!(io.watcher_setup_attempts.load(Ordering::Acquire), 2);

    // An unavailable path discards the root and permits one setup on return,
    // without reuploading the unchanged collector.
    let missing = temp.path().join("missing");
    std::fs::rename(&root, &missing).unwrap();
    wait("configured root unavailable", || {
        service.snapshot().error.is_some()
    });
    wait_for_worker_passes(&io, 3);
    assert_eq!(io.watcher_setup_attempts.load(Ordering::Acquire), 2);
    std::fs::rename(&missing, &root).unwrap();
    wait("watcher setup after root returns", || {
        io.watcher_setup_attempts.load(Ordering::Acquire) == 3
    });
    wait_for_worker_passes(&io, 3);
    service.shutdown();
    assert_eq!(io.watcher_setup_attempts.load(Ordering::Acquire), 3);
    assert_eq!(server.bodies(), ["initial", "replacement"]);
}

#[cfg(unix)]
#[test]
fn real_worker_recovers_deleted_and_replaced_roots_without_reconfiguration() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("_retail_");
    let backup = temp.path().join("_retail_.bak");
    let staged = temp.path().join("_retail_.staged");
    file(&root, "GOOD", "initial");
    file(&root, "UNCHANGED", "unchanged");
    let server = Server::new(vec![]);
    let io = io(&temp, &server);
    io.store
        .commit("program-folder", Some(serde_json::json!(root)))
        .unwrap();
    let service = SyncService::start_with_io(io);
    wait("initial uploads drained", || {
        server.bodies().len() == 2
            && !service.snapshot().is_processing
            && service.snapshot().pending == 0
    });

    // Detach the whole tree before deleting it so a scan cannot observe
    // individual accounts disappearing and legitimately forget their uploads.
    std::fs::rename(&root, &backup).unwrap();
    // Native events are hints; allow the 30-second reconciliation if deletion
    // or rename does not wake a platform watcher. No manual sync/configure calls.
    wait_with_timeout(
        "deleted root unavailable",
        RECONCILE_INTERVAL + Duration::from_secs(10),
        // Wait for the missing-root state, rather than any intermediate error.
        || {
            service
                .snapshot()
                .error
                .is_some_and(|error| error.contains("selected WoW folder is unavailable"))
        },
        || serde_json::to_string(&service.snapshot()).unwrap(),
    );
    let missing = service.snapshot();
    let error = missing.error.unwrap();
    assert!(
        error.contains("selected WoW folder is unavailable"),
        "{error}"
    );
    assert!(error.contains("Sync will retry automatically."), "{error}");
    assert_eq!(error.matches("choose it again").count(), 1, "{error}");
    assert!(missing.files.is_empty());
    assert_eq!(server.bodies(), ["initial", "unchanged"]);
    std::fs::remove_dir_all(&backup).unwrap();

    // Publish a complete tree at once: a scan during staged writes could
    // legitimately forget temporarily absent accounts and upload them again.
    file(&staged, "UNCHANGED", "unchanged");
    file(&staged, "GOOD", "restored");
    std::fs::rename(&staged, &root).unwrap();
    wait("restored root uploaded automatically", || {
        server.bodies().contains(&"restored".into())
            && service.snapshot().error.is_none()
            && !service.snapshot().is_processing
            && service.snapshot().pending == 0
    });
    assert_eq!(server.bodies(), ["initial", "unchanged", "restored"]);

    // The held Dir still reads the renamed tree; only handle identity reveals
    // that a valid new directory now occupies the configured path.
    file(&staged, "UNCHANGED", "unchanged");
    file(&staged, "GOOD", "replaced");
    std::fs::rename(&root, &backup).unwrap();
    std::fs::rename(&staged, &root).unwrap();
    file(&backup, "GOOD", "must never upload from backup");
    wait_with_timeout(
        "replacement root uploaded automatically",
        RECONCILE_INTERVAL + Duration::from_secs(10),
        || {
            server.bodies().contains(&"replaced".into())
                && !service.snapshot().is_processing
                && service.snapshot().pending == 0
        },
        || serde_json::to_string(&service.snapshot()).unwrap(),
    );
    file(&backup, "GOOD", "another ignored backup write");
    file(&root, "GOOD", "current tree write");
    wait("replacement watcher tracks current tree", || {
        server.bodies().contains(&"current tree write".into())
            && !service.snapshot().is_processing
            && service.snapshot().pending == 0
    });
    service.shutdown();
    assert_eq!(
        server.bodies(),
        [
            "initial",
            "unchanged",
            "restored",
            "replaced",
            "current tree write"
        ]
    );
}

#[cfg(unix)]
#[test]
fn real_worker_stops_reading_moved_roots_while_the_configured_path_is_missing() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("_retail_");
    let backup = temp.path().join("_retail_.bak");
    file(&root, "GOOD", "initial");
    let server = Server::new(vec![]);
    let io = io(&temp, &server);
    io.store
        .commit("program-folder", Some(serde_json::json!(root)))
        .unwrap();
    let service = SyncService::start_with_io(io);
    wait("initial upload", || {
        service.snapshot().last_success.is_some()
    });
    std::fs::rename(&root, &backup).unwrap();
    file(&backup, "GOOD", "must never upload moved data");
    wait_with_timeout(
        "moved root unavailable",
        RECONCILE_INTERVAL + Duration::from_secs(10),
        || service.snapshot().error.is_some(),
        || serde_json::to_string(&service.snapshot()).unwrap(),
    );
    assert_eq!(server.bodies(), ["initial"]);
    assert!(service.snapshot().files.is_empty());
    file(&root, "GOOD", "returned");
    wait("configured path returns", || {
        server.bodies().contains(&"returned".into())
    });
    service.shutdown();
    assert_eq!(server.bodies(), ["initial", "returned"]);
}

#[test]
fn real_worker_retries_failed_scans_without_reconfiguration() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("_retail_");
    file(&root, "GOOD", "initial");
    // The scan limit counts all entries. Regular files trigger the same error
    // without Windows directory capabilities blocking concurrent removal.
    for index in 0..1000 {
        std::fs::write(root.join(format!("WTF/Account/EXCESS-{index}")), "").unwrap();
    }
    let server = Server::new(vec![]);
    let mut io = io(&temp, &server);
    io.watcher_setup_fails = true;
    io.store
        .commit("program-folder", Some(serde_json::json!(root)))
        .unwrap();
    let service = SyncService::start_with_io(io.clone());
    wait("scan error", || {
        service
            .snapshot()
            .error
            .is_some_and(|error| error.contains("too many entries"))
    });
    assert_eq!(
        service.snapshot().error.as_deref(),
        Some("WoW account directory contains too many entries. Sync will retry automatically.")
    );
    assert!(server.bodies().is_empty());
    wait_for_worker_passes(&io, 3);
    assert_eq!(io.watcher_setup_attempts.load(Ordering::Acquire), 0);
    // Remove the problem without changing the configured folder or asking for
    // sync. A discarded watcher must not leave a 30-second retry deadline.
    for index in 0..1000 {
        std::fs::remove_file(root.join(format!("WTF/Account/EXCESS-{index}"))).unwrap();
    }
    wait("scan recovered automatically", || {
        service.snapshot().last_success.is_some()
    });
    wait_for_worker_passes(&io, 3);
    service.shutdown();
    assert_eq!(io.watcher_setup_attempts.load(Ordering::Acquire), 1);
    assert_eq!(server.bodies(), ["initial"]);
}

#[test]
fn real_worker_waits_for_setup_without_errors_and_preserves_vault_failures() {
    for (folder_selected, key) in [
        (false, Ok(None)),
        (false, Ok(Some("synthetic-worker-key".into()))),
        (true, Ok(None)),
        (false, Err("Synthetic credential storage is locked".into())),
        (true, Err("Synthetic credential storage is locked".into())),
    ] {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("_retail_");
        file(&root, "SYNTHETIC", "synthetic collector");
        let server = Server::new(vec![]);
        let mut io = io(&temp, &server);
        io.key = key.clone();
        if folder_selected {
            io.store
                .commit("program-folder", Some(serde_json::json!(root)))
                .unwrap();
        }
        let states = io.states.clone();
        let key_reads = io.key_reads.clone();
        let service = SyncService::start_with_io(io);
        // The completely unconfigured snapshot equals Default and is correctly
        // deduplicated. Observe worker passes rather than requiring new events.
        wait("initial setup pass", || {
            key_reads.load(Ordering::Acquire) >= 2
        });
        service.manual().unwrap();
        wait("manual setup pass", || {
            key_reads.load(Ordering::Acquire) >= 4
        });
        let status = service.snapshot();
        assert_eq!(status.has_api_key, matches!(&key, Ok(Some(_))));
        assert_eq!(status.folder.is_some(), folder_selected);
        assert_eq!(status.error, key.clone().err());
        for state in states.lock().unwrap().iter() {
            assert_eq!(state.has_api_key, matches!(&key, Ok(Some(_))));
            assert_eq!(state.error, key.clone().err());
            assert!(!state.is_processing);
            assert_eq!(state.pending, 0);
        }
        assert!(server.bodies().is_empty());
        service.shutdown();
    }
}

#[test]
fn real_worker_discovers_replaces_coalesces_validates_and_persists_across_restart() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("WoW Unicode 雪 with spaces");
    let collector = file(&root, "GOOD", "initial");
    file(&root, "EMPTY", "");
    let oversized = file(&root, "OVERSIZED", "large");
    std::fs::File::create(oversized)
        .unwrap()
        .set_len(crate::collector_fs::MAX_COLLECTOR_BYTES + 1)
        .unwrap();
    let server = Server::new(vec![]);
    let io = io(&temp, &server);
    io.store
        .commit("program-folder", Some(serde_json::json!(root)))
        .unwrap();
    let service = SyncService::start_with_io(io.clone());
    wait("initial upload", || {
        service.snapshot().last_success.is_some()
    });
    assert_eq!(server.bodies(), ["initial"]);
    assert_eq!(service.snapshot().failures.len(), 2);
    let replacement = collector.with_extension("replacement");
    std::fs::write(&replacement, "replacement").unwrap();
    // Windows does not replace an existing destination via rename.
    std::fs::remove_file(&collector).unwrap();
    std::fs::rename(replacement, &collector).unwrap();
    wait("replacement upload", || {
        server.bodies().contains(&"replacement".into())
    });
    for index in 0..5 {
        std::fs::write(&collector, format!("rapid {index}")).unwrap();
        thread::sleep(Duration::from_millis(50));
    }
    wait("settled writes", || {
        server.bodies().contains(&"rapid 4".into())
    });
    assert_eq!(server.bodies().len(), 3, "rapid writes must coalesce");
    file(&root, "NEW", "new account");
    // Shutdown discards an in-flight result (#74), so wait until the worker has
    // committed the upload, not merely until the server received it (#99).
    wait("new account upload persisted", || {
        io.store.get("account-uploads").is_some_and(|value| {
            value
                .as_object()
                .is_some_and(|uploads| uploads.keys().any(|file| file.contains("NEW")))
        })
    });
    service.shutdown();
    let timestamp = io.store.get("last-success").unwrap();
    let restarted = Io {
        store: Arc::new(
            crate::preferences::Preferences::load(temp.path().join("settings.json")).unwrap(),
        ),
        ..io
    };
    let service = SyncService::start_with_io(restarted);
    wait("rehydrated timestamp", || {
        service.snapshot().last_success == timestamp.as_u64()
    });
    let uploads = service.snapshot().uploads;
    assert!(
        uploads.keys().any(|file| file.contains("NEW")),
        "per-account upload times must survive restart: {uploads:?}"
    );
    service.shutdown();
}
#[cfg(windows)]
#[test]
fn real_worker_simplifies_legacy_paths_without_startup_writes() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("WoW Unicode 雪 with spaces");
    file(&root, "SYNTHETIC", "initial");
    let canonical = root.canonicalize().unwrap();
    // Older verbatim joins rebuilt separators; newer ordinary joins retained '/'.
    let collector = canonical
        .join("WTF")
        .join("Account")
        .join("SYNTHETIC")
        .join("SavedVariables")
        .join("WoWthing_Collector.lua");
    let folder = dunce::simplified(&canonical).to_string_lossy().into_owned();
    // Assert strings, since Windows Path equality ignores separator differences.
    let file = format!(r"{folder}\WTF\Account\SYNTHETIC\SavedVariables\WoWthing_Collector.lua");
    assert_eq!(dunce::simplified(&collector).to_str().unwrap(), file);
    let mixed = file.replace(r"\WTF\Account", r"\WTF/Account");
    let forward = file.replace('\\', "/");
    assert!(canonical.to_string_lossy().starts_with(r"\\?\"));
    let server = Server::new(vec![]);
    let mut io = io(&temp, &server);
    let legacy_uploads = serde_json::json!({
        collector.to_string_lossy().into_owned(): 100,
        file.clone(): 110,
        mixed.clone(): 123,
        forward.clone(): 120,
    });
    io.store
        .commit_many([
            ("program-folder", Some(serde_json::json!(canonical))),
            ("account-uploads", Some(legacy_uploads.clone())),
        ])
        .unwrap();
    let original_preferences = std::fs::read(temp.path().join("settings.json")).unwrap();
    io.key = Ok(None); // Observe read migration before a successful upload can persist it.
    let service = SyncService::start_with_io(io.clone());
    wait("legacy path hydration", || {
        service.snapshot().uploads.get(&file) == Some(&123)
    });
    assert_eq!(service.snapshot().folder.as_deref(), Some(folder.as_str()));
    assert_eq!(
        service.snapshot().uploads,
        BTreeMap::from([(file.clone(), 123)])
    );
    assert_eq!(io.store.get("account-uploads"), Some(legacy_uploads));
    assert_eq!(
        io.store.get("program-folder"),
        Some(serde_json::json!(canonical))
    );
    service.shutdown();
    assert_eq!(
        std::fs::read(temp.path().join("settings.json")).unwrap(),
        original_preferences
    );

    io.key = Ok(Some("synthetic-worker-key".into()));
    let service = SyncService::start_with_io(io.clone());
    wait("normalized upload persistence", || {
        io.store
            .get("account-uploads")
            .is_some_and(|value| value[&file].as_u64().is_some_and(|time| time > 123))
    });
    assert_eq!(
        service.snapshot().files.as_slice(),
        std::slice::from_ref(&file)
    );
    assert_eq!(service.snapshot().folder.as_deref(), Some(folder.as_str()));
    assert_eq!(
        service.snapshot().uploads.keys().collect::<Vec<_>>(),
        [&file]
    );
    // Validate original submissions before any spelling change. Construct strings
    // directly: joining onto a verbatim PathBuf would remove these components.
    for base in [folder.as_str(), canonical.to_str().unwrap()] {
        for suffix in [
            r"\WTF\Account\SYNTHETIC\SavedVariables\..\SavedVariables\WoWthing_Collector.lua",
            r"\WTF\Account\SYNTHETIC\..\SYNTHETIC\SavedVariables\WoWthing_Collector.lua",
            r"\WTF\Account\SYNTHETIC\SavedVariables\Other.lua",
        ] {
            assert!(service.enqueue_file(format!("{base}{suffix}")).is_err());
        }
    }
    // Legacy and mixed submit_addon_data callers cannot recreate duplicate keys.
    for (index, spelling) in [
        collector.to_string_lossy().into_owned(),
        mixed,
        forward,
        file.clone(),
    ]
    .into_iter()
    .enumerate()
    {
        service.enqueue_file(spelling).unwrap();
        wait("compatible manual upload", || {
            server.bodies().len() >= index + 2 && !service.snapshot().is_processing
        });
        assert_eq!(
            service.snapshot().files.as_slice(),
            std::slice::from_ref(&file)
        );
        assert_eq!(
            service.snapshot().uploads.keys().collect::<Vec<_>>(),
            [&file]
        );
    }
    service.shutdown();
    assert_eq!(
        service.snapshot().uploads.keys().collect::<Vec<_>>(),
        [&file]
    );
    let persisted = io.store.get("account-uploads").unwrap();
    assert_eq!(
        persisted.as_object().unwrap().keys().collect::<Vec<_>>(),
        [&file]
    );
    assert!(io.states.lock().unwrap().iter().all(|status| {
        status
            .folder
            .iter()
            .chain(status.files.iter())
            .chain(status.uploads.keys())
            .all(|path| !path.starts_with(r"\\?\"))
    }));
}

#[cfg(windows)]
#[test]
fn real_worker_simplifies_unavailable_legacy_folder_without_writing_it() {
    let temp = tempfile::tempdir().unwrap();
    let missing = temp.path().canonicalize().unwrap().join("missing");
    let server = Server::new(vec![]);
    let io = io(&temp, &server);
    io.store
        .commit("program-folder", Some(serde_json::json!(missing)))
        .unwrap();
    let service = SyncService::start_with_io(io.clone());
    let expected = dunce::simplified(&missing).to_string_lossy().into_owned();
    wait("unavailable folder display", || {
        service.snapshot().folder.as_deref() == Some(expected.as_str())
    });
    service.shutdown();
    assert_eq!(
        io.store.get("program-folder"),
        Some(serde_json::json!(missing))
    );
}
#[test]
fn real_worker_keeps_writes_during_upload_and_cancels_folder_changes_and_shutdown() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("first");
    let collector = file(&root, "A", "in flight");
    let server = Server::new(vec![
        (200, Duration::from_millis(500)),
        (200, Duration::ZERO),
        (200, Duration::from_secs(10)),
    ]);
    let service = SyncService::start_with_io(io(&temp, &server));
    configure(&service, &root);
    service.manual().unwrap();
    wait("request in flight", || server.bodies().len() == 1);
    std::fs::write(&collector, "written during upload").unwrap();
    wait("later write uploaded", || server.bodies().len() == 2);
    assert_eq!(server.bodies(), ["in flight", "written during upload"]);
    let prior = service.snapshot().last_success;
    std::fs::write(&collector, "stale folder request").unwrap();
    service.manual().unwrap();
    wait("stalled request", || server.bodies().len() == 3);
    let other = temp.path().join("second");
    file(&other, "B", "new folder");
    let start = Instant::now();
    configure(&service, &other);
    service.manual().unwrap();
    wait("new folder takes over", || {
        server.bodies().len() == 4 && !service.snapshot().is_processing
    });
    assert!(start.elapsed() < Duration::from_secs(2));
    assert!(service
        .snapshot()
        .files
        .iter()
        .all(|path| path.contains("second")));
    assert!(service.snapshot().failures.is_empty());
    assert!(service.snapshot().last_success >= prior);
    service.shutdown();

    let blocked = Server::new(vec![(200, Duration::from_secs(10))]);
    let fresh = tempfile::tempdir().unwrap();
    let blocked_io = io(&fresh, &blocked);
    let service = SyncService::start_with_io(blocked_io.clone());
    configure(&service, &root);
    service.manual().unwrap();
    wait("shutdown during upload", || {
        blocked.bodies().len() == 1 && service.snapshot().is_processing
    });
    let emitted = blocked_io.states.lock().unwrap().len();
    let start = Instant::now();
    service.shutdown();
    assert!(start.elapsed() < Duration::from_secs(2));
    assert!(service.snapshot().last_success.is_none());
    // Shutdown runs on the main thread; an emit here reaches listeners that may need it (#74).
    assert_eq!(blocked_io.states.lock().unwrap().len(), emitted);
}
#[test]
fn real_worker_retries_http_failures_and_reports_bounded_timeouts() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("root");
    file(&root, "A", "retry payload");
    let server = Server::new(vec![
        (503, Duration::ZERO),
        (429, Duration::ZERO),
        (200, Duration::ZERO),
    ]);
    let service = SyncService::start_with_io(io(&temp, &server));
    configure(&service, &root);
    service.manual().unwrap();
    let diagnostics = || {
        format!(
            "worker={}; HTTP={:?}",
            serde_json::to_string(&service.snapshot()).unwrap(),
            server.events.lock().unwrap()
        )
    };
    wait_with_diagnostics(
        "real HTTP retries",
        || {
            let state = service.snapshot();
            state.last_success.is_some() || !state.failures.is_empty()
        },
        diagnostics,
    );
    assert!(
        service.snapshot().last_success.is_some(),
        "HTTP retry sequence failed: {}",
        diagnostics()
    );
    assert_eq!(
        server
            .events
            .lock()
            .unwrap()
            .iter()
            .filter(|event| event.starts_with("request "))
            .cloned()
            .collect::<Vec<_>>(),
        [
            "request 1: HTTP 503",
            "request 2: HTTP 429",
            "request 3: HTTP 200"
        ]
    );
    assert_eq!(
        server.bodies(),
        ["retry payload", "retry payload", "retry payload"]
    );
    service.shutdown();
    let server = Server::new(vec![(200, Duration::from_secs(10)); 3]);
    let fresh = tempfile::tempdir().unwrap();
    let io = Io {
        timeout: Duration::from_millis(100),
        ..io(&fresh, &server)
    };
    let preferences = io.store.clone();
    let service = SyncService::start_with_io(io);
    configure(&service, &root);
    let start = Instant::now();
    service.manual().unwrap();
    let diagnostics = || {
        format!(
            "elapsed={:?}; worker={}; HTTP={:?}",
            start.elapsed(),
            serde_json::to_string(&service.snapshot()).unwrap(),
            server.events.lock().unwrap()
        )
    };
    wait_with_diagnostics(
        "bounded timeout failure",
        || !service.snapshot().failures.is_empty(),
        diagnostics,
    );
    // Three 100ms deadlines plus the real 1s/2s retry backoff must finish
    // before the fixture's first delayed response, allowing scheduler slack.
    assert!(
        start.elapsed() < Duration::from_secs(8),
        "{}",
        diagnostics()
    );
    let state = service.snapshot();
    assert!(!state.is_processing);
    assert_eq!(state.failures.len(), 1);
    assert_eq!(
        state.failures[0].message,
        "Could not reach WoWthing. Try again later."
    );
    // A request can time out before the server receives its body. Exact retry
    // counts are proved by the HTTP sequence above and retry_upload unit tests.
    assert!(server.bodies().len() <= 3, "{}", diagnostics());
    assert_eq!(state.last_success, None);
    assert_eq!(preferences.get("last-success"), None);
    service.shutdown();
}

#[test]
fn real_worker_retries_an_unchanged_file_after_temporary_failure() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("root");
    file(&root, "A", "unchanged payload");
    let server = Server::new(vec![(503, Duration::ZERO); 3]);
    let io = io(&temp, &server);
    let notifications = io.notifications.clone();
    let service = SyncService::start_with_io(io);
    configure(&service, &root);

    wait("temporary failure stays visible during backoff", || {
        !notifications.lock().unwrap().is_empty()
    });
    let state = service.snapshot();
    assert_eq!(state.failures.len(), 1);
    assert_eq!(state.pending, 1);
    assert_eq!(state.last_success, None);
    assert_eq!(server.bodies(), ["unchanged payload"; 3]);

    wait_with_timeout(
        "unchanged file automatically uploads after the 30-second backoff",
        Duration::from_secs(45),
        || service.snapshot().last_success.is_some(),
        || format!("requests: {:?}", server.events.lock().unwrap()),
    );
    let state = service.snapshot();
    assert!(state.failures.is_empty());
    assert_eq!(state.pending, 0);
    assert_eq!(server.bodies(), ["unchanged payload"; 4]);
    assert_eq!(
        *notifications.lock().unwrap(),
        [BatchSummary {
            uploaded: 0,
            failed: 1
        }]
    );
    service.shutdown();
}

#[test]
fn real_worker_clears_removed_upload_failures_and_keeps_healthy_accounts_retryable() {
    for remove_account in [false, true] {
        let temp = tempfile::tempdir().unwrap();
        let root =
            crate::collector_fs::display_path(&temp.path().canonicalize().unwrap()).join("root");
        let failed = crate::collector_fs::display_path(&file(&root, "FAILED", "rejected payload"));
        let server = Server::new(vec![(400, Duration::ZERO)]);
        let mut io = io(&temp, &server);
        io.watcher_setup_fails = true;
        let service = SyncService::start_with_io(io.clone());
        configure(&service, &root);
        wait("HTTP failure", || service.snapshot().failures.len() == 1);
        let failure = service.snapshot().failures[0].clone();
        let healthy = crate::collector_fs::display_path(&file(&root, "HEALTHY", "healthy payload"));
        wait("healthy account uploaded", || {
            service
                .snapshot()
                .uploads
                .contains_key(&healthy.to_string_lossy().into_owned())
        });
        wait_for_worker_passes(&io, 3);
        assert!(service.snapshot().failures == [failure]);
        assert_eq!(server.bodies(), ["rejected payload", "healthy payload"]);

        if remove_account {
            let account = failed.parent().unwrap().parent().unwrap();
            remove_during_scans("remove failed account", || std::fs::remove_dir_all(account));
        } else {
            remove_during_scans("remove failed collector", || std::fs::remove_file(&failed));
        }
        wait("removed upload failure reconciled", || {
            let state = service.snapshot();
            state.failures.is_empty() && state.files == [healthy.to_string_lossy()]
        });
        service.manual().unwrap();
        wait("remaining account manually retried", || {
            server.bodies().len() == 3 && !service.snapshot().is_processing
        });
        assert_eq!(
            server.bodies(),
            ["rejected payload", "healthy payload", "healthy payload"]
        );
        assert!(service.snapshot().failures.is_empty());
        service.shutdown();
    }
}

#[test]
fn real_worker_preserves_upload_failures_on_failed_scan_until_successful_empty_scan() {
    let temp = tempfile::tempdir().unwrap();
    let root = crate::collector_fs::display_path(&temp.path().canonicalize().unwrap()).join("root");
    let failed = crate::collector_fs::display_path(&file(&root, "FAILED", "rejected payload"));
    let server = Server::new(vec![(400, Duration::ZERO)]);
    let mut io = io(&temp, &server);
    io.watcher_setup_fails = true;
    let service = SyncService::start_with_io(io.clone());
    configure(&service, &root);
    wait("HTTP failure", || service.snapshot().failures.len() == 1);
    let failure = service.snapshot().failures[0].clone();
    // An incomplete root scan cannot authoritatively retire any failure.
    for index in 0..1000 {
        std::fs::write(root.join(format!("WTF/Account/EXCESS-{index}")), "").unwrap();
    }
    wait("failed root scan", || {
        service
            .snapshot()
            .error
            .is_some_and(|error| error.contains("too many entries"))
    });
    assert!(service.snapshot().failures == [failure.clone()]);
    // Reopening a root with no account directory fails too, not empty discovery.
    remove_during_scans("remove account directory", || {
        std::fs::remove_dir_all(root.join("WTF/Account"))
    });
    wait_for_worker_passes(&io, 3);
    assert!(service.snapshot().failures == [failure]);
    assert!(service.snapshot().files.is_empty());
    std::fs::create_dir_all(root.join("WTF/Account")).unwrap();
    wait("successful empty scan clears removed failure", || {
        let state = service.snapshot();
        state.failures.is_empty()
            && state
                .error
                .is_some_and(|error| error.starts_with("No readable"))
    });
    assert!(!failed.exists());
    assert_eq!(server.bodies(), ["rejected payload"]);
    service.shutdown();
}

#[test]
fn real_worker_replaces_upload_failures_with_fresh_read_and_scan_errors() {
    let temp = tempfile::tempdir().unwrap();
    let root = crate::collector_fs::display_path(&temp.path().canonicalize().unwrap()).join("root");
    let failed = crate::collector_fs::display_path(&file(&root, "FAILED", "rejected payload"));
    let server = Server::new(vec![(400, Duration::ZERO)]);
    let mut io = io(&temp, &server);
    io.watcher_setup_fails = true;
    let service = SyncService::start_with_io(io.clone());
    configure(&service, &root);
    wait("HTTP failure", || service.snapshot().failures.len() == 1);
    let upload_error = service.snapshot().failures[0].message.clone();
    std::fs::write(&failed, "").unwrap();
    wait("fresh empty-file read failure", || {
        let state = service.snapshot();
        state.files.is_empty()
            && state.failures.len() == 1
            && state.failures[0].message != upload_error
    });
    let read_error = service.snapshot().failures[0].message.clone();
    std::fs::remove_file(&failed).unwrap();
    std::fs::create_dir(&failed).unwrap();
    wait("fresh non-file scan failure", || {
        let state = service.snapshot();
        state.failures.len() == 1 && state.failures[0].message != read_error
    });
    wait_for_worker_passes(&io, 3);
    let state = service.snapshot();
    assert_eq!(state.failures[0].file, failed.to_string_lossy());
    assert!(state.failures[0].message.contains("regular file"));
    assert_eq!(server.bodies(), ["rejected payload"]);
    service.shutdown();
}

#[test]
fn real_worker_notifies_once_per_drained_batch() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("batch");
    for account in ["A", "B", "C"] {
        file(&root, account, account);
    }
    // The second request of the first batch is rejected without retries.
    let server = Server::new(vec![(200, Duration::ZERO), (401, Duration::ZERO)]);
    let io = io(&temp, &server);
    let notifications = io.notifications.clone();
    io.store
        .commit("program-folder", Some(serde_json::json!(root)))
        .unwrap();
    let service = SyncService::start_with_io(io);
    wait("first batch", || !notifications.lock().unwrap().is_empty());
    assert_eq!(server.bodies().len(), 3);
    assert_eq!(
        *notifications.lock().unwrap(),
        [BatchSummary {
            uploaded: 2,
            failed: 1
        }]
    );
    service.manual().unwrap();
    wait("manual batch", || notifications.lock().unwrap().len() == 2);
    assert_eq!(server.bodies().len(), 6);
    assert_eq!(
        notifications.lock().unwrap()[1],
        BatchSummary {
            uploaded: 3,
            failed: 0
        }
    );
    thread::sleep(Duration::from_millis(1500));
    assert_eq!(
        notifications.lock().unwrap().len(),
        2,
        "idle scans must not notify"
    );
    service.shutdown();
}
#[test]
#[ignore = "nightly endurance tier"]
fn real_worker_long_run() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("root");
    let collector = file(&root, "A", "start");
    let server = Server::new(vec![]);
    let service = SyncService::start_with_io(io(&temp, &server));
    configure(&service, &root);
    for index in 0..30 {
        let body = format!("endurance {index}");
        std::fs::write(&collector, &body).unwrap();
        wait("endurance upload", || server.bodies().contains(&body));
    }
    service.shutdown();
    assert_eq!(server.bodies().len(), 30);
}
