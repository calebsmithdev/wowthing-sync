//! Compile-time-only native webview smoke. This builder never initializes preferences,
//! credentials, autostart, notifications, real updater or the upload service.
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use tauri::Emitter;

/// Progress line for scripts/native-smoke.mjs: a timeout names the last phase reached.
fn phase(name: &str) {
    println!("FIXTURE_PHASE {name}");
}
static IPC_READY: AtomicBool = AtomicBool::new(false);
fn ipc_ready() {
    if !IPC_READY.swap(true, Ordering::AcqRel) {
        phase("ipc-ready");
    }
}

#[derive(Default)]
struct Fixture {
    saved: AtomicUsize,
    synced: AtomicBool,
    folder_saved: AtomicBool,
    updater_checks: AtomicUsize,
    opener_calls: AtomicUsize,
    log_folder_calls: AtomicUsize,
}
fn status(fixture: &Fixture) -> Value {
    let synced = fixture.synced.load(Ordering::Acquire);
    let folder_saved = fixture.folder_saved.load(Ordering::Acquire);
    json!({"folder":if folder_saved { Some("/fixture/_retail_") } else { None }, "hasApiKey":fixture.saved.load(Ordering::Acquire) > 0, "apiKeyStoredLocally":false,
        "files":if folder_saved { json!(["/fixture/collector.lua"]) } else { json!([]) }, "isProcessing":false,
        "lastSuccess":if synced { Some(1791244800u64) } else { None }, "error":null, "pending":0, "failures":[], "warning":null,
        "uploads":if synced { json!({"/fixture/collector.lua": 1791244800u64}) } else { json!({}) }})
}
#[tauri::command]
fn get_sync_status(fixture: tauri::State<'_, Fixture>) -> Value {
    ipc_ready();
    status(&fixture)
}
#[tauri::command]
fn get_settings(fixture: tauri::State<'_, Fixture>) -> Value {
    ipc_ready();
    json!({"folder":if fixture.folder_saved.load(Ordering::Acquire) { Some("/fixture/_retail_") } else { None },
        "hasApiKey":fixture.saved.load(Ordering::Acquire) > 0, "autoStart":false, "autoStartError":null, "notificationsEnabled":false, "notificationPermission":"unknown"})
}
#[tauri::command]
fn save_api_key(
    app: tauri::AppHandle,
    key: String,
    fixture: tauri::State<'_, Fixture>,
) -> Result<Value, String> {
    if key != "smoke-fixture-key" {
        return Err("Only the synthetic smoke fixture is accepted".into());
    }
    fixture.saved.fetch_add(1, Ordering::AcqRel);
    app.emit("sync-status", status(&fixture))
        .map_err(|e| e.to_string())?;
    Ok(json!({"hasKey":true,"error":null}))
}
#[tauri::command]
fn save_sync_folder(
    app: tauri::AppHandle,
    folder: String,
    fixture: tauri::State<'_, Fixture>,
) -> Result<Value, String> {
    if folder != "/fixture/_retail_" {
        return Err("Only the synthetic smoke folder is accepted".into());
    }
    fixture.folder_saved.store(true, Ordering::Release);
    app.emit("sync-status", status(&fixture))
        .map_err(|e| e.to_string())?;
    Ok(get_settings(fixture))
}
#[tauri::command]
fn sync_now(app: tauri::AppHandle, fixture: tauri::State<'_, Fixture>) -> Result<(), String> {
    fixture.synced.store(true, Ordering::Release);
    app.emit("sync-status", status(&fixture))
        .map_err(|e| e.to_string())
}
#[tauri::command]
fn smoke_report(app: tauri::AppHandle, fixture: tauri::State<'_, Fixture>, errors: Vec<String>) {
    let passed = errors.is_empty()
        && fixture.opener_calls.load(Ordering::Acquire) == 4
        && fixture.log_folder_calls.load(Ordering::Acquire) == 2
        && fixture.saved.load(Ordering::Acquire) == 1
        && fixture.folder_saved.load(Ordering::Acquire)
        && fixture.updater_checks.load(Ordering::Acquire) >= 2
        && fixture.synced.load(Ordering::Acquire);
    println!(
        "NATIVE_SMOKE {} {}",
        if passed { "PASS" } else { "FAIL" },
        json!({"errors":errors,"saved":fixture.saved.load(Ordering::Acquire),"synced":fixture.synced.load(Ordering::Acquire),
            "openerCalls":fixture.opener_calls.load(Ordering::Acquire), "logFolderCalls":fixture.log_folder_calls.load(Ordering::Acquire), "setup":fixture.folder_saved.load(Ordering::Acquire), "updaterChecks":fixture.updater_checks.load(Ordering::Acquire)})
    );
    app.exit(if passed { 0 } else { 1 });
}
// This plugin substitutes only in the isolated builder: never invokes an OS browser.
mod opener {
    #[tauri::command]
    pub(super) fn open_url(
        url: String,
        fixture: tauri::State<'_, super::Fixture>,
    ) -> Result<(), String> {
        let attempt = fixture.opener_calls.load(super::Ordering::Acquire);
        let expected = match attempt {
            0 | 1 => "https://wowthing.org/user/Failcookie",
            2 | 3 => "https://wowthing.org",
            _ => return Err("Unexpected opener attempt".into()),
        };
        if url != expected {
            return Err(format!("Expected {expected}, got {url}"));
        }
        fixture.opener_calls.fetch_add(1, super::Ordering::AcqRel);
        if attempt.is_multiple_of(2) {
            Err("Synthetic browser unavailable".into())
        } else {
            Ok(())
        }
    }
}
/// Never opens a file manager: the first attempt fails so the UI's retry path runs.
#[tauri::command]
fn open_log_folder(fixture: tauri::State<'_, Fixture>) -> Result<(), String> {
    match fixture.log_folder_calls.fetch_add(1, Ordering::AcqRel) {
        0 => Err("Could not open the logs folder.".into()),
        1 => Ok(()),
        _ => Err("Unexpected log folder attempt".into()),
    }
}
mod updater {
    #[tauri::command]
    pub(super) fn check(
        fixture: tauri::State<'_, super::Fixture>,
    ) -> Result<Option<serde_json::Value>, String> {
        // Startup is offline; a subsequent manual check succeeds without network.
        if fixture.updater_checks.fetch_add(1, super::Ordering::AcqRel) == 0 {
            return Err("Synthetic offline update service".into());
        }
        Ok(None)
    }
}
fn page_load_phase(event: tauri::webview::PageLoadEvent) -> &'static str {
    match event {
        tauri::webview::PageLoadEvent::Started => "page-load-started",
        tauri::webview::PageLoadEvent::Finished => "page-load-finished",
    }
}
pub fn run() {
    let mut context = tauri::generate_context!();
    // Rebuild the configured main window to install automation before any application JS.
    let mut window = context.config_mut().app.windows.remove(0);
    window.visible = true;
    tauri::Builder::default()
        .manage(Fixture::default())
        .plugin(
            tauri::plugin::Builder::<tauri::Wry, serde_json::Value>::new("updater")
                .invoke_handler(tauri::generate_handler![updater::check])
                .build(),
        )
        .plugin(
            tauri::plugin::Builder::<tauri::Wry, serde_json::Value>::new("opener")
                .invoke_handler(tauri::generate_handler![opener::open_url])
                .build(),
        )
        .setup(move |app| {
            tauri::WebviewWindowBuilder::from_config(app, &window)?
                .initialization_script(
                    include_str!("../../tests/e2e/native-smoke.js")
                        .replace("__SMOKE_VERSION__", env!("CARGO_PKG_VERSION")),
                )
                .build()?;
            phase("window-created");
            Ok(())
        })
        .on_page_load(|_, payload| phase(page_load_phase(payload.event())))
        .invoke_handler(tauri::generate_handler![
            get_sync_status,
            open_log_folder,
            get_settings,
            save_api_key,
            save_sync_folder,
            sync_now,
            smoke_report
        ])
        .run(context)
        .expect("Native smoke webview failed");
}
