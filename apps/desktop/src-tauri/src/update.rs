//! Pembaruan aplikasi: cek, unduh, lalu pasang setelah user setuju.
//! Daemon memakai file program yang sama dengan aplikasi, jadi dihentikan
//! sebelum memasang (di Windows file yang sedang jalan tidak bisa ditimpa).

use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, State};
use tauri_plugin_updater::{Update, UpdaterExt};

#[derive(Default)]
pub struct Pending(Mutex<Option<(Update, Option<Vec<u8>>)>>);

#[derive(serde::Serialize)]
pub struct Info {
    version: String,
    notes: String,
}

#[tauri::command]
pub async fn update_check(app: AppHandle, pending: State<'_, Pending>) -> Result<Option<Info>, String> {
    let update = app.updater().map_err(|e| e.to_string())?.check().await.map_err(|e| e.to_string())?;
    let info = update.as_ref().map(|u| Info {
        version: u.version.clone(),
        notes: u.body.clone().unwrap_or_default(),
    });
    *pending.0.lock().map_err(|e| e.to_string())? = update.map(|u| (u, None));
    Ok(info)
}

/// Mengunduh dan memverifikasi tanda tangan; belum memasang apa pun.
/// Kemajuan dikirim lewat event `update-progress` (0-100).
#[tauri::command]
pub async fn update_download(app: AppHandle, pending: State<'_, Pending>) -> Result<(), String> {
    let update = pending.0.lock().map_err(|e| e.to_string())?.as_ref().map(|p| p.0.clone());
    let update = update.ok_or("tidak ada pembaruan")?;
    let mut done = 0u64;
    let bytes = update
        .download(
            |chunk, total| {
                done += chunk as u64;
                if let Some(total) = total.filter(|t| *t > 0) {
                    let _ = app.emit("update-progress", done * 100 / total);
                }
            },
            || {},
        )
        .await
        .map_err(|e| e.to_string())?;
    *pending.0.lock().map_err(|e| e.to_string())? = Some((update, Some(bytes)));
    Ok(())
}

/// Menghentikan daemon, memasang, lalu membuka ulang aplikasi.
#[tauri::command]
pub async fn update_install(app: AppHandle, pending: State<'_, Pending>) -> Result<(), String> {
    let ready = pending.0.lock().map_err(|e| e.to_string())?.as_ref().and_then(|(u, b)| Some((u.clone(), b.clone()?)));
    let (update, bytes) = ready.ok_or("pembaruan belum diunduh")?;
    tauri::async_runtime::spawn_blocking(move || {
        if crate::daemon_up() {
            crate::send_stop()?;
            let start = Instant::now();
            while crate::daemon_up() {
                if start.elapsed() > Duration::from_secs(10) {
                    return Err("daemon tidak mau berhenti".to_string());
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        }
        // Di Windows `install` menutup aplikasi sendiri dan installer membukanya lagi.
        if let Err(e) = update.install(bytes) {
            let _ = crate::spawn_daemon();
            return Err(e.to_string());
        }
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())??;
    app.restart()
}
