//! Ikon tray: status daemon dan menjalankan workflow tanpa membuka jendela.

use flow12d::executor::Status;
use flow12d::ipc::{send, Request, Response};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::image::Image;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Manager};
use uuid::Uuid;

const ID: &str = "utama";

#[derive(Clone, Default, PartialEq)]
struct View {
    up: bool,
    ringing: bool,
    workflows: Vec<(Uuid, String)>,
    running: Vec<Uuid>,
    last: Option<String>,
}

/// Hasil run dari tray, supaya menu bisa menampilkannya.
#[derive(Default)]
struct Runs {
    running: Vec<Uuid>,
    last: Option<String>,
}

type Shared = Arc<Mutex<Runs>>;

fn read(runs: &Shared) -> View {
    let mut workflows: Vec<(Uuid, String)> = crate::list_workflows()
        .unwrap_or_default()
        .into_iter()
        .map(|w| (w.id, w.name))
        .collect();
    workflows.sort_by_key(|(_, name)| name.to_lowercase());
    let runs = runs.lock().unwrap_or_else(|e| e.into_inner());
    View {
        up: crate::daemon_up(),
        ringing: crate::alarm_ringing(),
        workflows,
        running: runs.running.clone(),
        last: runs.last.clone(),
    }
}

fn menu(app: &AppHandle, view: &View) -> tauri::Result<Menu<tauri::Wry>> {
    let item = |id: &str, text: &str, enabled: bool| {
        // "&" dianggap penanda tombol pintas oleh menu.
        MenuItem::with_id(app, id, text.replace('&', "&&"), enabled, None::<&str>)
    };
    let menu = Menu::new(app)?;
    let status = if view.up { "Daemon: aktif" } else { "Daemon: mati" };
    menu.append(&item("status", status, false)?)?;
    let (id, text) = if view.up {
        ("stop", "Hentikan daemon")
    } else {
        ("start", "Mulai daemon")
    };
    menu.append(&item(id, text, true)?)?;
    if view.ringing {
        menu.append(&item("silence", "Matikan alarm", true)?)?;
    }
    menu.append(&PredefinedMenuItem::separator(app)?)?;

    let list = Submenu::new(app, "Jalankan workflow", !view.workflows.is_empty())?;
    for (id, name) in &view.workflows {
        let busy = view.running.contains(id);
        let text = if busy {
            format!("{name} (berjalan…)")
        } else {
            name.clone()
        };
        list.append(&item(&format!("run:{id}"), &text, !busy)?)?;
    }
    menu.append(&list)?;
    if let Some(last) = &view.last {
        menu.append(&item("last", last, false)?)?;
    }
    menu.append(&PredefinedMenuItem::separator(app)?)?;
    menu.append(&item("open", "Buka Flow12", true)?)?;
    menu.append(&item("quit", "Keluar (daemon tetap jalan)", true)?)?;
    Ok(menu)
}

/// Ikon aplikasi dengan titik status di pojok: hijau aktif, merah mati.
fn icon(app: &AppHandle, up: bool) -> Option<Image<'static>> {
    let base = app.default_window_icon()?;
    let (width, height) = (base.width(), base.height());
    let mut pixels = base.rgba().to_vec();
    let radius = i64::from(width) / 4;
    let (cx, cy) = (i64::from(width) - radius, i64::from(height) - radius);
    let color = if up {
        [34, 197, 94, 255]
    } else {
        [239, 68, 68, 255]
    };
    for (i, pixel) in pixels.chunks_exact_mut(4).enumerate() {
        let x = i as i64 % i64::from(width);
        let y = i as i64 / i64::from(width);
        if (x - cx).pow(2) + (y - cy).pow(2) <= radius * radius {
            pixel.copy_from_slice(&color);
        }
    }
    Some(Image::new_owned(pixels, width, height))
}

pub fn set_visible(app: &AppHandle, visible: bool) {
    if let Some(tray) = app.tray_by_id(ID) {
        let _ = tray.set_visible(visible);
    }
}

pub fn show_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

/// Dijalankan lewat daemon, supaya kegagalan ikut memicu peringatan.
fn run(runs: Shared, id: Uuid) {
    runs.lock()
        .unwrap_or_else(|e| e.into_inner())
        .running
        .push(id);
    std::thread::spawn(move || {
        let result = crate::spawn_daemon().and_then(|()| {
            send(&crate::root()?, &Request::RunAlert { id }).map_err(|e| e.to_string())
        });
        let name = crate::store()
            .and_then(|s| s.load(id).map_err(|e| e.to_string()))
            .map_or_else(|_| "Workflow".into(), |w| w.name);
        let outcome = match result {
            Ok(Response::Run { execution }) if execution.status != Status::Failed => "berhasil",
            _ => "gagal",
        };
        let mut runs = runs.lock().unwrap_or_else(|e| e.into_inner());
        runs.running.retain(|other| *other != id);
        runs.last = Some(format!("Terakhir: {name} {outcome}"));
    });
}

pub fn setup(app: &AppHandle) -> tauri::Result<()> {
    let runs = Shared::default();
    let first = read(&runs);
    let shared = runs.clone();
    let mut builder = TrayIconBuilder::with_id(ID)
        .menu(&menu(app, &first)?)
        .tooltip("Flow12")
        .on_menu_event(move |app, event| match event.id().as_ref() {
            "start" => {
                std::thread::spawn(crate::spawn_daemon);
            }
            "stop" => {
                if let Ok(root) = crate::root() {
                    let _ = send(&root, &Request::Stop);
                }
            }
            "silence" => {
                let _ = crate::silence_alarm();
            }
            "open" => show_window(app),
            "quit" => app.exit(0),
            other => {
                if let Some(Ok(id)) = other.strip_prefix("run:").map(Uuid::parse_str) {
                    run(shared.clone(), id);
                }
            }
        });
    if let Some(icon) = icon(app, first.up) {
        builder = builder.icon(icon);
    }
    builder.build(app)?;
    set_visible(app, crate::get_show_tray());

    // Menu hanya dibangun ulang kalau ada yang berubah.
    let app = app.clone();
    std::thread::spawn(move || {
        let mut shown = first;
        loop {
            std::thread::sleep(Duration::from_secs(2));
            let view = read(&runs);
            if view == shown {
                continue;
            }
            let Some(tray) = app.tray_by_id(ID) else {
                return;
            };
            if let Ok(menu) = menu(&app, &view) {
                let _ = tray.set_menu(Some(menu));
            }
            if view.up != shown.up {
                let _ = tray.set_icon(icon(&app, view.up));
            }
            shown = view;
        }
    });
    Ok(())
}
