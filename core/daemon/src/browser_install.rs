//! Mendeteksi browser berbasis Chromium, dan memasangnya kalau user menyetujui.
//! Hanya dipanggil dari CLI/aplikasi; tidak ada alat MCP untuk memasang.

use serde_json::Value;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::process::Command;

const DEB_URL: &str = "https://dl.google.com/linux/direct/google-chrome-stable_current_amd64.deb";
const CFT_URL: &str = "https://googlechromelabs.github.io/chrome-for-testing/last-known-good-versions-with-downloads.json";
pub const MANUAL_URL: &str = "https://www.google.com/chrome/";

fn cft_platform() -> Option<&'static str> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("windows", "x86_64") => Some("win64"),
        ("macos", "aarch64") => Some("mac-arm64"),
        ("macos", "x86_64") => Some("mac-x64"),
        _ => None,
    }
}

fn managed_dir(root: &Path) -> PathBuf {
    root.join("browser").join("chrome-for-testing")
}

fn candidates(root: &Path) -> Vec<PathBuf> {
    let mut list = Vec::new();
    if cfg!(target_os = "windows") {
        for var in ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"] {
            if let Some(base) = std::env::var_os(var).map(PathBuf::from) {
                list.push(base.join(r"Google\Chrome\Application\chrome.exe"));
                list.push(base.join(r"Microsoft\Edge\Application\msedge.exe"));
            }
        }
    } else if cfg!(target_os = "macos") {
        for app in ["Google Chrome", "Chromium", "Microsoft Edge"] {
            list.push(format!("/Applications/{app}.app/Contents/MacOS/{app}").into());
        }
    } else {
        // `chromium-browser` di Ubuntu hanya pembuka versi snap, jadi tidak dicari.
        let path = std::env::var_os("PATH").unwrap_or_default();
        for name in ["google-chrome", "google-chrome-stable", "microsoft-edge", "chromium"] {
            list.extend(std::env::split_paths(&path).map(|dir| dir.join(name)));
        }
    }
    if let Some(platform) = cft_platform() {
        let base = managed_dir(root).join(format!("chrome-{platform}"));
        list.push(if cfg!(target_os = "windows") {
            base.join("chrome.exe")
        } else {
            base.join("Google Chrome for Testing.app/Contents/MacOS/Google Chrome for Testing")
        });
    }
    list
}

pub fn detect(root: &Path) -> Option<PathBuf> {
    // Hanya build debug: dipakai tes.
    if cfg!(debug_assertions) {
        if let Some(path) = std::env::var_os("FLOW12_BROWSER_BIN") {
            return Some(path.into());
        }
    }
    candidates(root).into_iter().find(|path| {
        // Snap tidak bisa menulis profil di folder data Flow12 yang tersembunyi.
        path.is_file() && !path.canonicalize().is_ok_and(|real| real.starts_with("/snap") || real.ends_with("snap"))
    })
}

/// Apa yang akan dipasang, untuk ditampilkan sebelum user menyetujui.
pub struct Plan {
    pub name: String,
    pub url: String,
    pub bytes: Option<u64>,
    pub needs_admin: bool,
}

fn size_of(url: &str) -> Option<u64> {
    ureq::head(url).call().ok()?.headers().get("content-length")?.to_str().ok()?.parse().ok()
}

pub fn plan() -> Result<Plan, String> {
    let manual = format!("pemasangan otomatis belum tersedia di sistem ini; pasang manual dari {MANUAL_URL}");
    if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        if !Path::new("/usr/bin/apt-get").is_file() || !Path::new("/usr/bin/pkexec").is_file() {
            return Err(manual);
        }
        return Ok(Plan { name: "Google Chrome (paket resmi .deb)".into(), url: DEB_URL.into(), bytes: size_of(DEB_URL), needs_admin: true });
    }
    let platform = cft_platform().ok_or(manual)?;
    let text = ureq::get(CFT_URL)
        .call()
        .and_then(|mut r| r.body_mut().read_to_string())
        .map_err(|e| format!("gagal mengambil daftar versi: {e}"))?;
    let info: Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    let stable = &info["channels"]["Stable"];
    let url = stable["downloads"]["chrome"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|d| d["platform"] == platform)
        .and_then(|d| d["url"].as_str())
        .filter(|u| u.starts_with("https://storage.googleapis.com/"))
        .ok_or("tautan unduhan tidak ditemukan")?;
    let version = stable["version"].as_str().unwrap_or("?");
    Ok(Plan { name: format!("Chrome for Testing {version}"), url: url.into(), bytes: size_of(url), needs_admin: false })
}

fn run(command: &mut Command) -> Result<(), String> {
    let status = command.status().map_err(|e| format!("gagal menjalankan pemasang: {e}"))?;
    status.success().then_some(()).ok_or_else(|| format!("pemasangan gagal ({status})"))
}

/// Panggil hanya setelah user menyetujui `plan`.
pub fn install(root: &Path, plan: &Plan) -> Result<PathBuf, String> {
    let dir = root.join("browser").join("unduhan");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let file = dir.join(plan.url.rsplit('/').next().unwrap_or("chrome"));
    let mut response = ureq::get(&plan.url).call().map_err(|e| format!("gagal mengunduh: {e}"))?;
    let mut out = File::create(&file).map_err(|e| e.to_string())?;
    std::io::copy(&mut response.body_mut().as_reader(), &mut out).map_err(|e| format!("unduhan terputus: {e}"))?;
    drop(out);

    let result = if plan.needs_admin {
        run(Command::new("pkexec").args(["apt-get", "install", "-y"]).arg(&file))
    } else {
        let target = managed_dir(root);
        let _ = std::fs::remove_dir_all(&target);
        std::fs::create_dir_all(&target).map_err(|e| e.to_string())?;
        if cfg!(target_os = "macos") {
            // ditto mempertahankan tautan simbolis di dalam bundel .app.
            run(Command::new("/usr/bin/ditto").args(["-x", "-k"]).arg(&file).arg(&target))
        } else {
            File::open(&file)
                .map_err(|e| e.to_string())
                .and_then(|f| zip::ZipArchive::new(f).map_err(|e| e.to_string()))
                .and_then(|mut z| z.extract(&target).map_err(|e| format!("gagal mengekstrak: {e}")))
        }
    };
    let _ = std::fs::remove_file(&file);
    result?;
    detect(root).ok_or("pemasangan selesai tapi browser tidak ditemukan".into())
}
