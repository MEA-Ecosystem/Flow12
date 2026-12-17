//! Bantuan opsional untuk memasang `cloudflared` (alat tunnel Cloudflare),
//! dipakai MCP jarak jauh. Tidak ada yang diunduh sebelum user menyetujui
//! rencananya di UI.
//!
//! Alurnya: [`fetch_plan`] membaca rilis resmi terbaru di GitHub dan
//! menyusun [`InstallPlan`] (file, ukuran, hash SHA256 dari catatan rilis,
//! folder tujuan) untuk ditampilkan ke user. Setelah user setuju,
//! [`install`] mengunduh file itu, mencocokkan ukurannya, lalu memeriksa
//! SHA256 program yang akan dijalankan dan menaruhnya di `<data_dir>/bin/`.
//! (Di catatan rilis, hash Windows dan Linux adalah hash file unduhan,
//! sedangkan hash macOS adalah hash program di dalam arsip .tgz.) Hash yang
//! tidak cocok atau tidak ditemukan membatalkan semuanya. Program yang sudah ada di komputer
//! (PATH atau lokasi pemasangan umum) dikenali dan tidak disentuh.

use serde::Serialize;
use sha2::{Digest, Sha256};
use std::ffi::OsStr;
use std::fs::File;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const RELEASE_API: &str = "https://api.github.com/repos/cloudflare/cloudflared/releases/latest";
/// Satu-satunya awalan alamat unduhan yang diterima dari data rilis.
const DOWNLOAD_PREFIX: &str = "https://github.com/cloudflare/cloudflared/releases/download/";
const ATOM_FEED: &str = "https://github.com/cloudflare/cloudflared/releases.atom";
const SOURCE: &str = "github.com/cloudflare/cloudflared";
/// Batas atas ukuran unduhan; cloudflared sekitar 40 MB.
const MAX_DOWNLOAD: u64 = 200 * 1024 * 1024;
const API_TIMEOUT: Duration = Duration::from_secs(20);
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(600);
const VERSION_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Os {
    Windows,
    Linux,
    MacOs,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Arch {
    X86_64,
    Aarch64,
    Arm,
    X86,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Platform {
    pub os: Os,
    pub arch: Arch,
}

impl Platform {
    /// Sistem tempat program ini berjalan; `None` kalau tidak dikenali.
    pub fn current() -> Option<Platform> {
        let os = match std::env::consts::OS {
            "windows" => Os::Windows,
            "linux" => Os::Linux,
            "macos" => Os::MacOs,
            _ => return None,
        };
        let arch = match std::env::consts::ARCH {
            "x86_64" => Arch::X86_64,
            "aarch64" => Arch::Aarch64,
            "arm" => Arch::Arm,
            "x86" => Arch::X86,
            _ => return None,
        };
        Some(Platform { os, arch })
    }

    /// Nama file di halaman rilis cloudflared untuk sistem ini. Cloudflare
    /// tidak merilis Windows ARM, jadi memakai versi amd64 lewat emulasi.
    pub fn asset_name(self) -> Option<&'static str> {
        use Arch::*;
        use Os::*;
        match (self.os, self.arch) {
            (Windows, X86_64 | Aarch64) => Some("cloudflared-windows-amd64.exe"),
            (Windows, X86) => Some("cloudflared-windows-386.exe"),
            (Linux, X86_64) => Some("cloudflared-linux-amd64"),
            (Linux, Aarch64) => Some("cloudflared-linux-arm64"),
            (Linux, Arm) => Some("cloudflared-linux-arm"),
            (Linux, X86) => Some("cloudflared-linux-386"),
            (MacOs, X86_64) => Some("cloudflared-darwin-amd64.tgz"),
            (MacOs, Aarch64) => Some("cloudflared-darwin-arm64.tgz"),
            _ => None,
        }
    }
}

fn binary_name() -> &'static str {
    if cfg!(windows) {
        "cloudflared.exe"
    } else {
        "cloudflared"
    }
}

/// Lokasi salinan yang dipasang Flow12 sendiri.
pub fn managed_path(root: &Path) -> PathBuf {
    root.join("bin").join(binary_name())
}

/// Rencana pemasangan: semua yang perlu user ketahui sebelum menyetujui.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct InstallPlan {
    pub version: String,
    pub asset: String,
    pub url: String,
    /// Tidak selalu diketahui (jalur cadangan). Kalau ada, harus persis sama.
    pub size: Option<u64>,
    pub sha256: String,
    pub dest: String,
    pub source: String,
}

/// Hash dari catatan rilis, yang berbaris `nama-file: <64 hex>`. Nama harus
/// persis sama (`cloudflared-linux-amd64` tidak cocok dengan `...amd64.deb`).
/// Toleran terhadap sisa HTML di sekitarnya (catatan rilis dari feed Atom).
pub fn checksum_for(body: &str, asset: &str) -> Option<String> {
    body.lines().find_map(|line| {
        line.match_indices(asset).find_map(|(at, _)| {
            let before_ok = line[..at].chars().next_back().map_or(true, |c| !is_name_char(c));
            let rest = line[at + asset.len()..].strip_prefix(':')?.trim_start();
            let hash = rest.get(..64)?;
            let after_ok = rest[64..].chars().next().map_or(true, |c| !c.is_ascii_alphanumeric());
            (before_ok && after_ok && hash.bytes().all(|b| b.is_ascii_hexdigit()))
                .then(|| hash.to_ascii_lowercase())
        })
    })
}

fn is_name_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')
}

/// Rilis terbaru dari feed Atom GitHub: (tag, isi catatan rilis tanpa escape HTML).
/// Feed ini tidak kena batas permintaan API, jadi dipakai sebagai cadangan.
pub fn latest_from_atom(atom: &str) -> Option<(String, String)> {
    let entry = atom.split("<entry>").nth(1)?.split("</entry>").next()?;
    let tag: String = entry
        .split("/releases/tag/")
        .nth(1)?
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
        .collect();
    if tag.is_empty() || tag.len() > 40 {
        return None;
    }
    let open = entry.find("<content")?;
    let from = open + entry[open..].find('>')? + 1;
    let to = from + entry[from..].find("</content>")?;
    Some((tag, html_unescape(&entry[from..to])))
}

fn html_unescape(text: &str) -> String {
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&#x27;", "'")
        .replace("&amp;", "&")
}

/// Menyusun rencana dari data rilis GitHub. Menolak alamat unduhan di luar
/// rilis resmi cloudflared dan file tanpa hash di catatan rilis.
pub fn plan_from_release(
    release: &serde_json::Value,
    platform: Platform,
    dest: &Path,
) -> Result<InstallPlan, String> {
    let version = release["tag_name"]
        .as_str()
        .filter(|v| !v.is_empty())
        .ok_or("data rilis tidak memuat nomor versi")?;
    let asset_name = platform.asset_name().ok_or("sistem ini belum didukung")?;
    let asset = release["assets"]
        .as_array()
        .and_then(|all| all.iter().find(|a| a["name"].as_str() == Some(asset_name)))
        .ok_or_else(|| format!("file {asset_name} tidak ada di rilis {version}"))?;
    let url = asset["browser_download_url"]
        .as_str()
        .ok_or("alamat unduhan tidak ada di data rilis")?;
    if !url.starts_with(DOWNLOAD_PREFIX) {
        return Err("alamat unduhan bukan dari rilis resmi cloudflared, dibatalkan".into());
    }
    let size = asset["size"]
        .as_u64()
        .filter(|s| (1..=MAX_DOWNLOAD).contains(s))
        .ok_or("ukuran file di data rilis tidak wajar")?;
    let body = release["body"].as_str().unwrap_or("");
    let sha256 = checksum_for(body, asset_name).ok_or_else(|| {
        format!("hash SHA256 untuk {asset_name} tidak ada di catatan rilis, pemasangan dibatalkan")
    })?;
    Ok(InstallPlan {
        version: version.to_string(),
        asset: asset_name.to_string(),
        url: url.to_string(),
        size: Some(size),
        sha256,
        dest: dest.display().to_string(),
        source: SOURCE.to_string(),
    })
}

/// Rencana dari feed Atom: nama file pasti dan alamatnya dibentuk dari tag
/// rilis, ukurannya ditanyakan lewat `size_of` (boleh tidak diketahui).
pub fn plan_from_atom(
    atom: &str,
    platform: Platform,
    dest: &Path,
    size_of: impl FnOnce(&str) -> Option<u64>,
) -> Result<InstallPlan, String> {
    let (version, notes) = latest_from_atom(atom).ok_or("daftar rilis tidak bisa dibaca")?;
    let asset = platform.asset_name().ok_or("sistem ini belum didukung")?;
    let sha256 = checksum_for(&notes, asset).ok_or_else(|| {
        format!("hash SHA256 untuk {asset} tidak ada di catatan rilis, pemasangan dibatalkan")
    })?;
    let url = format!("{DOWNLOAD_PREFIX}{version}/{asset}");
    let size = size_of(&url).filter(|s| (1..=MAX_DOWNLOAD).contains(s));
    Ok(InstallPlan {
        version,
        asset: asset.to_string(),
        url,
        size,
        sha256,
        dest: dest.display().to_string(),
        source: SOURCE.to_string(),
    })
}

fn agent(timeout: Duration) -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(timeout))
        .build()
        .into()
}

fn fetch_release_json() -> Result<serde_json::Value, String> {
    let mut response = agent(API_TIMEOUT)
        .get(RELEASE_API)
        .header("User-Agent", "flow12")
        .header("Accept", "application/vnd.github+json")
        .call()
        .map_err(|e| format!("gagal memeriksa rilis cloudflared: {e}"))?;
    let text = response
        .body_mut()
        .read_to_string()
        .map_err(|e| format!("gagal membaca data rilis: {e}"))?;
    serde_json::from_str(&text).map_err(|e| format!("data rilis tidak valid: {e}"))
}

fn fetch_atom() -> Result<String, String> {
    agent(API_TIMEOUT)
        .get(ATOM_FEED)
        .header("User-Agent", "flow12")
        .call()
        .map_err(|e| format!("gagal membaca daftar rilis: {e}"))?
        .body_mut()
        .read_to_string()
        .map_err(|e| format!("gagal membaca daftar rilis: {e}"))
}

fn remote_size(url: &str) -> Option<u64> {
    let response = agent(API_TIMEOUT).head(url).header("User-Agent", "flow12").call().ok()?;
    response.headers().get("content-length")?.to_str().ok()?.parse().ok()
}

/// Membaca rilis terbaru dari GitHub (butuh internet). API GitHub tanpa login
/// dibatasi per alamat IP (banyak jaringan berbagi IP), jadi kalau gagal
/// dipakai feed Atom rilis sebagai cadangan.
pub fn fetch_plan(root: &Path, platform: Platform) -> Result<InstallPlan, String> {
    let dest = managed_path(root);
    match fetch_release_json() {
        Ok(release) => plan_from_release(&release, platform, &dest),
        Err(api_error) => {
            let atom = fetch_atom()
                .map_err(|e| format!("{api_error}; jalur cadangan juga gagal: {e}"))?;
            plan_from_atom(&atom, platform, &dest, remote_size)
        }
    }
}

fn io_err(what: &str) -> impl Fn(io::Error) -> String + '_ {
    move |e| format!("{what}: {e}")
}

/// Mengunduh, memeriksa, dan menaruh program di `dest`. Terpisah dari
/// jaringan (`reader` bebas) supaya bisa dites. Berkas sementara selalu
/// dibersihkan; `dest` hanya berubah kalau semua pemeriksaan lolos.
pub fn install_from_reader(mut reader: impl Read, plan: &InstallPlan, dest: &Path) -> Result<(), String> {
    let dir = dest.parent().ok_or("folder tujuan tidak valid")?;
    std::fs::create_dir_all(dir).map_err(io_err("gagal membuat folder tujuan"))?;
    let download = dest.with_extension("download");
    let part = dest.with_extension("part");

    let result = (|| -> Result<(), String> {
        let mut file = File::create(&download).map_err(io_err("gagal menulis berkas sementara"))?;
        let (mut total, mut buf) = (0u64, vec![0u8; 64 * 1024]);
        loop {
            let n = reader.read(&mut buf).map_err(|e| format!("unduhan terputus: {e}"))?;
            if n == 0 {
                break;
            }
            total += n as u64;
            if total > plan.size.unwrap_or(MAX_DOWNLOAD) {
                return Err("ukuran unduhan melebihi yang diumumkan rilis, dibatalkan".into());
            }
            file.write_all(&buf[..n]).map_err(io_err("gagal menulis berkas sementara"))?;
        }
        file.flush().map_err(io_err("gagal menulis berkas sementara"))?;
        drop(file);

        if let Some(size) = plan.size.filter(|size| *size != total) {
            return Err(format!("unduhan tidak lengkap ({total} dari {size} byte)"));
        }

        // `part` adalah program yang akan dijalankan; hash dicek pada berkas itu.
        if plan.asset.ends_with(".tgz") {
            extract_binary(&download, &part)?;
        } else {
            std::fs::rename(&download, &part).map_err(io_err("gagal memindahkan berkas"))?;
        }
        if sha256_file(&part)? != plan.sha256 {
            return Err("hash SHA256 tidak cocok dengan catatan rilis, file dibuang".into());
        }
        make_executable(&part)?;
        std::fs::rename(&part, dest).map_err(|e| {
            format!("gagal menaruh cloudflared di {} (kalau sedang berjalan, hentikan dulu): {e}", dest.display())
        })
    })();

    let _ = std::fs::remove_file(&download);
    if result.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    result
}

fn sha256_file(path: &Path) -> Result<String, String> {
    let mut file = File::open(path).map_err(io_err("gagal membaca berkas untuk diperiksa"))?;
    let mut hasher = Sha256::new();
    io::copy(&mut file, &mut hasher).map_err(io_err("gagal membaca berkas untuk diperiksa"))?;
    Ok(format!("{:x}", hasher.finalize()))
}

/// Mengambil satu berkas `cloudflared` dari arsip .tgz (macOS). Isinya
/// disalin ke `out`; nama di dalam arsip tidak pernah dipakai sebagai path.
fn extract_binary(archive: &Path, out: &Path) -> Result<(), String> {
    let file = File::open(archive).map_err(io_err("gagal membuka arsip"))?;
    let mut tar = tar::Archive::new(flate2::read::GzDecoder::new(file));
    let entries = tar.entries().map_err(io_err("arsip tidak valid"))?;
    for entry in entries {
        let mut entry = entry.map_err(io_err("arsip tidak valid"))?;
        let wanted = entry.header().entry_type().is_file()
            && entry
                .path()
                .map(|p| p.file_name() == Some(OsStr::new("cloudflared")))
                .unwrap_or(false);
        if wanted {
            let mut target = File::create(out).map_err(io_err("gagal menulis cloudflared"))?;
            io::copy(&mut (&mut entry).take(MAX_DOWNLOAD), &mut target)
                .map_err(io_err("gagal mengekstrak cloudflared"))?;
            return Ok(());
        }
    }
    Err("cloudflared tidak ditemukan di dalam arsip".into())
}

#[cfg(unix)]
fn make_executable(path: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))
        .map_err(io_err("gagal mengatur izin menjalankan"))
}

#[cfg(not(unix))]
fn make_executable(_path: &Path) -> Result<(), String> {
    Ok(())
}

/// Mengunduh versi yang sudah disetujui user. Kalau rilis terbaru sudah
/// berganti sejak persetujuan, gagal supaya user melihat rencana barunya.
pub fn install(root: &Path, platform: Platform, approved_version: &str) -> Result<PathBuf, String> {
    let plan = fetch_plan(root, platform)?;
    if plan.version != approved_version {
        return Err(format!(
            "rilis terbaru berubah dari {approved_version} menjadi {}, periksa ulang dan setujui lagi",
            plan.version
        ));
    }
    let response = agent(DOWNLOAD_TIMEOUT)
        .get(&plan.url)
        .header("User-Agent", "flow12")
        .call()
        .map_err(|e| format!("gagal mengunduh cloudflared: {e}"))?;
    let reader = response.into_body().into_reader().take(MAX_DOWNLOAD + 1);
    let dest = managed_path(root);
    install_from_reader(reader, &plan, &dest)?;
    Ok(dest)
}

/// Menghapus salinan yang dipasang Flow12. Program dari luar tidak disentuh.
pub fn remove(root: &Path) -> Result<(), String> {
    match std::fs::remove_file(managed_path(root)) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("gagal menghapus cloudflared (kalau sedang berjalan, hentikan dulu): {e}")),
    }
}

pub struct Located {
    pub path: PathBuf,
    pub managed: bool,
}

/// Salinan Flow12 diutamakan, lalu PATH dan lokasi pemasangan umum (aplikasi
/// GUI di macOS tidak mewarisi PATH terminal, jadi Homebrew perlu dicari sendiri).
pub fn locate(root: &Path) -> Option<Located> {
    locate_in(root, &search_dirs())
}

fn locate_in(root: &Path, dirs: &[PathBuf]) -> Option<Located> {
    let managed = managed_path(root);
    if managed.is_file() {
        return Some(Located { path: managed, managed: true });
    }
    dirs.iter()
        .map(|dir| dir.join(binary_name()))
        .find(|path| path.is_file())
        .map(|path| Located { path, managed: false })
}

fn search_dirs() -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).collect())
        .unwrap_or_default();
    if cfg!(target_os = "macos") {
        dirs.extend(["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from));
    } else if cfg!(target_os = "linux") {
        dirs.extend(["/usr/local/bin", "/usr/bin"].map(PathBuf::from));
    } else if cfg!(windows) {
        for var in ["ProgramFiles", "ProgramFiles(x86)"] {
            if let Some(base) = std::env::var_os(var) {
                dirs.push(PathBuf::from(base).join("cloudflared"));
            }
        }
    }
    dirs
}

/// Mencegah jendela konsol berkedip saat program dijalankan dari aplikasi GUI (Windows).
pub fn hide_window(command: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    #[cfg(not(windows))]
    let _ = command;
}

/// `cloudflared version 2026.8.3 (built ...)` menjadi `2026.8.3`.
pub fn parse_version(output: &str) -> Option<String> {
    output
        .split_whitespace()
        .skip_while(|word| *word != "version")
        .nth(1)
        .map(str::to_string)
}

fn version_of(path: &Path) -> Option<String> {
    let mut command = Command::new(path);
    command.arg("--version").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    hide_window(&mut command);
    let mut child = command.spawn().ok()?;
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if started.elapsed() < VERSION_TIMEOUT => std::thread::sleep(Duration::from_millis(30)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
    let mut output = String::new();
    child.stdout.take()?.read_to_string(&mut output).ok()?;
    parse_version(&output)
}

/// Keadaan cloudflared di komputer ini, untuk UI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Status {
    /// Ada file rilis untuk sistem ini (kalau tidak, pemasangan otomatis tidak tersedia).
    pub supported: bool,
    pub installed: bool,
    /// `true` kalau dipasang oleh Flow12 (boleh dihapus dari UI).
    pub managed: bool,
    pub path: Option<String>,
    pub version: Option<String>,
    pub install_dir: String,
}

pub fn status(root: &Path) -> Status {
    let located = locate(root);
    Status {
        supported: Platform::current().and_then(Platform::asset_name).is_some(),
        installed: located.is_some(),
        managed: located.as_ref().is_some_and(|l| l.managed),
        version: located.as_ref().and_then(|l| version_of(&l.path)),
        path: located.map(|l| l.path.display().to_string()),
        install_dir: managed_path(root).parent().map(|p| p.display().to_string()).unwrap_or_default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::io::Cursor;

    const HASH_A: &str = "8f1d6f87b8756dbf37064b16e2c8251b69d816305e4f4373e1b80efb28d13b83";
    const HASH_B: &str = "a0f271b8ffb464cc58a8e8f81915049aabd399cc66a2a8c70cc4348bc8f44c8f";

    fn linux() -> Platform {
        Platform { os: Os::Linux, arch: Arch::X86_64 }
    }

    fn release(body: &str) -> serde_json::Value {
        let base = "https://github.com/cloudflare/cloudflared/releases/download/2026.8.3";
        json!({
            "tag_name": "2026.8.3",
            "body": body,
            "assets": [
                {"name": "cloudflared-linux-amd64.deb", "size": 10, "browser_download_url": format!("{base}/cloudflared-linux-amd64.deb")},
                {"name": "cloudflared-linux-amd64", "size": 10, "browser_download_url": format!("{base}/cloudflared-linux-amd64")},
                {"name": "cloudflared-windows-amd64.exe", "size": 20, "browser_download_url": format!("{base}/cloudflared-windows-amd64.exe")},
            ]
        })
    }

    fn body() -> String {
        format!(
            "SHA256 Checksums:\r\n\r\ncloudflared-linux-amd64.deb: {HASH_A}\r\ncloudflared-linux-amd64: {HASH_B}\r\ncloudflared-windows-amd64.exe:\t{HASH_A}\r\n"
        )
    }

    fn plan_for(data: &[u8], asset: &str) -> InstallPlan {
        InstallPlan {
            version: "1".into(),
            asset: asset.into(),
            url: format!("{DOWNLOAD_PREFIX}1/{asset}"),
            size: Some(data.len() as u64),
            sha256: format!("{:x}", Sha256::digest(data)),
            dest: String::new(),
            source: SOURCE.into(),
        }
    }

    #[test]
    fn file_rilis_dipilih_sesuai_sistem_dan_arsitektur() {
        let p = |os, arch| Platform { os, arch }.asset_name();
        assert_eq!(p(Os::Windows, Arch::X86_64), Some("cloudflared-windows-amd64.exe"));
        assert_eq!(p(Os::Windows, Arch::Aarch64), Some("cloudflared-windows-amd64.exe"));
        assert_eq!(p(Os::Windows, Arch::X86), Some("cloudflared-windows-386.exe"));
        assert_eq!(p(Os::Linux, Arch::X86_64), Some("cloudflared-linux-amd64"));
        assert_eq!(p(Os::Linux, Arch::Aarch64), Some("cloudflared-linux-arm64"));
        assert_eq!(p(Os::Linux, Arch::Arm), Some("cloudflared-linux-arm"));
        assert_eq!(p(Os::MacOs, Arch::X86_64), Some("cloudflared-darwin-amd64.tgz"));
        assert_eq!(p(Os::MacOs, Arch::Aarch64), Some("cloudflared-darwin-arm64.tgz"));
        assert_eq!(p(Os::MacOs, Arch::Arm), None);
    }

    #[test]
    fn hash_dicari_dengan_nama_persis_dan_format_ketat() {
        let body = body();
        assert_eq!(checksum_for(&body, "cloudflared-linux-amd64").as_deref(), Some(HASH_B));
        assert_eq!(checksum_for(&body, "cloudflared-linux-amd64.deb").as_deref(), Some(HASH_A));
        assert_eq!(checksum_for(&body, "cloudflared-windows-amd64.exe").as_deref(), Some(HASH_A));
        assert_eq!(checksum_for(&body, "cloudflared-linux-arm64"), None);
        assert_eq!(checksum_for("cloudflared-linux-amd64: bukan-hash", "cloudflared-linux-amd64"), None);
        assert_eq!(checksum_for(&format!("cloudflared-linux-amd64: {}", &HASH_B[..60]), "cloudflared-linux-amd64"), None);
        let upper = format!("- cloudflared-linux-amd64: {}", HASH_B.to_uppercase());
        assert_eq!(checksum_for(&upper, "cloudflared-linux-amd64").as_deref(), Some(HASH_B));
    }

    #[test]
    fn rencana_disusun_dari_data_rilis() {
        let plan = plan_from_release(&release(&body()), linux(), Path::new("/data/bin/cloudflared")).unwrap();
        assert_eq!(plan.version, "2026.8.3");
        assert_eq!(plan.asset, "cloudflared-linux-amd64");
        assert_eq!(plan.sha256, HASH_B);
        assert_eq!(plan.size, Some(10));
        assert!(plan.url.ends_with("/cloudflared-linux-amd64"));
        assert_eq!(plan.source, "github.com/cloudflare/cloudflared");
    }

    #[test]
    fn rencana_ditolak_tanpa_hash_tanpa_file_atau_dari_alamat_asing() {
        let dest = Path::new("/x");
        let err = plan_from_release(&release("tanpa hash"), linux(), dest).unwrap_err();
        assert!(err.contains("hash SHA256"), "{err}");

        let mac = Platform { os: Os::MacOs, arch: Arch::Aarch64 };
        let err = plan_from_release(&release(&body()), mac, dest).unwrap_err();
        assert!(err.contains("tidak ada di rilis"), "{err}");

        let mut evil = release(&body());
        evil["assets"][1]["browser_download_url"] = json!("https://evil.example.com/cloudflared-linux-amd64");
        let err = plan_from_release(&evil, linux(), dest).unwrap_err();
        assert!(err.contains("bukan dari rilis resmi"), "{err}");

        let mut huge = release(&body());
        huge["assets"][1]["size"] = json!(MAX_DOWNLOAD + 1);
        assert!(plan_from_release(&huge, linux(), dest).is_err());
    }

    #[test]
    fn berkas_polos_dipasang_dan_bisa_dijalankan() {
        let tmp = tempfile::tempdir().unwrap();
        let dest = tmp.path().join("bin").join("cloudflared");
        let data = b"#!/bin/sh\necho 'cloudflared version 1.2.3 (built x)'\n";
        install_from_reader(Cursor::new(&data[..]), &plan_for(data, "cloudflared-linux-amd64"), &dest).unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), data);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&dest).unwrap().permissions().mode() & 0o777, 0o755);
            assert_eq!(version_of(&dest).as_deref(), Some("1.2.3"));
        }
        let left: Vec<_> = std::fs::read_dir(dest.parent().unwrap()).unwrap().collect();
        assert_eq!(left.len(), 1, "tidak boleh ada berkas sementara yang tertinggal");
    }

    #[test]
    fn hash_salah_membatalkan_dan_tidak_menyentuh_berkas_lama() {
        let tmp = tempfile::tempdir().unwrap();
        let dest = tmp.path().join("cloudflared");
        std::fs::write(&dest, "versi lama").unwrap();
        let data = b"isi baru";
        let mut plan = plan_for(data, "cloudflared-linux-amd64");
        plan.sha256 = HASH_A.into();
        let err = install_from_reader(Cursor::new(&data[..]), &plan, &dest).unwrap_err();
        assert!(err.contains("SHA256"), "{err}");
        assert_eq!(std::fs::read_to_string(&dest).unwrap(), "versi lama");
        assert_eq!(std::fs::read_dir(tmp.path()).unwrap().count(), 1);
    }

    #[test]
    fn ukuran_tidak_sesuai_ditolak() {
        let tmp = tempfile::tempdir().unwrap();
        let dest = tmp.path().join("cloudflared");
        let data = b"0123456789";

        let mut short = plan_for(data, "cloudflared-linux-amd64");
        short.size = short.size.map(|s| s + 5);
        let err = install_from_reader(Cursor::new(&data[..]), &short, &dest).unwrap_err();
        assert!(err.contains("tidak lengkap"), "{err}");

        let mut long = plan_for(data, "cloudflared-linux-amd64");
        long.size = long.size.map(|s| s - 5);
        let err = install_from_reader(Cursor::new(&data[..]), &long, &dest).unwrap_err();
        assert!(err.contains("melebihi"), "{err}");
        assert!(!dest.exists());
        assert_eq!(std::fs::read_dir(tmp.path()).unwrap().count(), 0);
    }

    /// Bentuk feed Atom GitHub: catatan rilis ber-escape HTML, hash ada di
    /// atribut salinan dan di blok kode, kadang beberapa baris dirapatkan `<br>`.
    fn atom() -> String {
        let notes = format!(
            "<h3>SHA256 Checksums:</h3>\n<div class=\"snippet\" data-snippet-clipboard-copy-content=\"cloudflared-amd64.pkg: {HASH_A}\ncloudflared-linux-amd64: {HASH_B}\ncloudflared-windows-amd64.exe: {HASH_A}\n\"><pre class=\"notranslate\"><code>cloudflared-amd64.pkg: {HASH_A}\ncloudflared-linux-amd64: {HASH_B}<br>cloudflared-windows-amd64.exe: {HASH_A}\n</code></pre></div>"
        );
        let escaped = notes.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;");
        format!(
            "<feed><entry><id>x</id><link rel=\"alternate\" href=\"https://github.com/cloudflare/cloudflared/releases/tag/2026.12.1\"/><title>2026.12.1</title><content type=\"html\">{escaped}</content></entry><entry><link href=\"https://github.com/cloudflare/cloudflared/releases/tag/2026.8.3\"/><content type=\"html\">tua</content></entry></feed>"
        )
    }

    #[test]
    fn hash_ditemukan_di_dalam_html_termasuk_baris_pertama_dan_yang_dirapatkan() {
        let (tag, notes) = latest_from_atom(&atom()).unwrap();
        assert_eq!(tag, "2026.12.1");
        for (asset, want) in [
            ("cloudflared-amd64.pkg", HASH_A),
            ("cloudflared-linux-amd64", HASH_B),
            ("cloudflared-windows-amd64.exe", HASH_A),
        ] {
            assert_eq!(checksum_for(&notes, asset).as_deref(), Some(want), "{asset}");
        }
        assert_eq!(checksum_for(&notes, "cloudflared-darwin-arm64.tgz"), None);
        assert!(checksum_for("xcloudflared-linux-amd64: ".to_string().as_str(), "cloudflared-linux-amd64").is_none());
        let glued = format!("xcloudflared-linux-amd64: {HASH_B}");
        assert_eq!(checksum_for(&glued, "cloudflared-linux-amd64"), None, "awalan nama lain tidak boleh cocok");
    }

    #[test]
    fn feed_rusak_atau_tag_aneh_ditolak() {
        assert!(latest_from_atom("bukan feed").is_none());
        assert!(latest_from_atom("<entry><link href=\"x/releases/tag/\"/></entry>").is_none());
        assert!(latest_from_atom("<entry><link href=\"x/releases/tag/1.0\"/></entry>").is_none(), "tanpa isi catatan");
    }

    #[test]
    fn rencana_cadangan_dari_feed_dengan_atau_tanpa_ukuran() {
        let dest = Path::new("/data/bin/cloudflared");
        let plan = plan_from_atom(&atom(), linux(), dest, |url| {
            assert_eq!(url, "https://github.com/cloudflare/cloudflared/releases/download/2026.12.1/cloudflared-linux-amd64");
            Some(1234)
        })
        .unwrap();
        assert_eq!((plan.version.as_str(), plan.sha256.as_str(), plan.size), ("2026.12.1", HASH_B, Some(1234)));
        assert!(plan.url.starts_with(DOWNLOAD_PREFIX));

        let unknown = plan_from_atom(&atom(), linux(), dest, |_| None).unwrap();
        assert_eq!(unknown.size, None);
        let absurd = plan_from_atom(&atom(), linux(), dest, |_| Some(MAX_DOWNLOAD + 1)).unwrap();
        assert_eq!(absurd.size, None, "ukuran tidak wajar dianggap tidak diketahui");

        let mac = Platform { os: Os::MacOs, arch: Arch::Aarch64 };
        let err = plan_from_atom(&atom(), mac, dest, |_| None).unwrap_err();
        assert!(err.contains("hash SHA256"), "{err}");
    }

    #[test]
    fn ukuran_tidak_diketahui_tetap_dicek_hash_dan_batas() {
        let tmp = tempfile::tempdir().unwrap();
        let dest = tmp.path().join("cloudflared");
        let data = b"tanpa ukuran";
        let mut plan = plan_for(data, "cloudflared-linux-amd64");
        plan.size = None;
        install_from_reader(Cursor::new(&data[..]), &plan, &dest).unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), data);

        plan.sha256 = HASH_A.into();
        assert!(install_from_reader(Cursor::new(&data[..]), &plan, &dest).is_err());
    }

    fn tgz(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut builder = tar::Builder::new(Vec::new());
        for (name, data) in entries {
            // Nama ditulis mentah: pembuat arsip menolak "..", padahal itu yang diuji.
            let mut header = tar::Header::new_old();
            header.as_old_mut().name[..name.len()].copy_from_slice(name.as_bytes());
            header.set_size(data.len() as u64);
            header.set_mode(0o644);
            header.set_cksum();
            builder.append(&header, *data).unwrap();
        }
        let tar_bytes = builder.into_inner().unwrap();
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        gz.write_all(&tar_bytes).unwrap();
        gz.finish().unwrap()
    }

    #[test]
    fn arsip_macos_diekstrak_dan_yang_dicek_adalah_programnya() {
        let tmp = tempfile::tempdir().unwrap();
        let dest = tmp.path().join("bin").join("cloudflared");
        let archive = tgz(&[("README", b"abaikan"), ("../../escape", b"jahat"), ("cloudflared", b"BINER")]);
        // Seperti rilis asli: hash macOS adalah hash program, bukan hash .tgz.
        let mut plan = plan_for(&archive, "cloudflared-darwin-arm64.tgz");
        plan.sha256 = format!("{:x}", Sha256::digest(b"BINER"));
        install_from_reader(Cursor::new(&archive[..]), &plan, &dest).unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), b"BINER");
        assert!(!tmp.path().join("escape").exists());
        assert_eq!(std::fs::read_dir(dest.parent().unwrap()).unwrap().count(), 1);
    }

    #[test]
    fn arsip_dengan_program_berhash_salah_ditolak() {
        let tmp = tempfile::tempdir().unwrap();
        let dest = tmp.path().join("cloudflared");
        let archive = tgz(&[("cloudflared", b"BINER")]);
        // plan_for memberi hash arsipnya, bukan hash program: harus ditolak.
        let plan = plan_for(&archive, "cloudflared-darwin-arm64.tgz");
        let err = install_from_reader(Cursor::new(&archive[..]), &plan, &dest).unwrap_err();
        assert!(err.contains("SHA256"), "{err}");
        assert!(!dest.exists());
        assert_eq!(std::fs::read_dir(tmp.path()).unwrap().count(), 0);
    }

    #[test]
    fn arsip_tanpa_cloudflared_ditolak_dan_bersih() {
        let tmp = tempfile::tempdir().unwrap();
        let dest = tmp.path().join("cloudflared");
        let archive = tgz(&[("lain", b"x")]);
        let plan = plan_for(&archive, "cloudflared-darwin-amd64.tgz");
        let err = install_from_reader(Cursor::new(&archive[..]), &plan, &dest).unwrap_err();
        assert!(err.contains("tidak ditemukan"), "{err}");
        assert_eq!(std::fs::read_dir(tmp.path()).unwrap().count(), 0);
    }

    #[test]
    fn salinan_flow12_diutamakan_lalu_path() {
        let root = tempfile::tempdir().unwrap();
        let sys = tempfile::tempdir().unwrap();
        let dirs = vec![sys.path().to_path_buf()];
        assert!(locate_in(root.path(), &dirs).is_none());

        std::fs::write(sys.path().join(binary_name()), "x").unwrap();
        let found = locate_in(root.path(), &dirs).unwrap();
        assert!(!found.managed && found.path.starts_with(sys.path()));

        let managed = managed_path(root.path());
        std::fs::create_dir_all(managed.parent().unwrap()).unwrap();
        std::fs::write(&managed, "x").unwrap();
        let found = locate_in(root.path(), &dirs).unwrap();
        assert!(found.managed && found.path == managed);
    }

    #[test]
    fn hapus_hanya_salinan_flow12_dan_aman_kalau_tidak_ada() {
        let root = tempfile::tempdir().unwrap();
        remove(root.path()).unwrap();
        let managed = managed_path(root.path());
        std::fs::create_dir_all(managed.parent().unwrap()).unwrap();
        std::fs::write(&managed, "x").unwrap();
        remove(root.path()).unwrap();
        assert!(!managed.exists());
    }

    #[test]
    fn versi_dibaca_dari_keluaran_program() {
        assert_eq!(parse_version("cloudflared version 2026.8.3 (built 2026-08-20-1234 UTC)\n").as_deref(), Some("2026.8.3"));
        assert_eq!(parse_version("halo dunia"), None);
        assert_eq!(parse_version(""), None);
    }

    /// Uji sungguhan ke GitHub (butuh internet): `cargo test -p flow12d cloudflared -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn live_rencana_dan_pemasangan_sungguhan() {
        let root = tempfile::tempdir().unwrap();
        let platform = Platform::current().expect("sistem tidak dikenali");
        let plan = fetch_plan(root.path(), platform).unwrap();
        println!("{plan:#?}");
        let path = install(root.path(), platform, &plan.version).unwrap();
        let status = status(root.path());
        println!("{status:#?}");
        assert!(status.installed && status.managed);
        assert_eq!(status.path.as_deref(), Some(path.display().to_string().as_str()));
        assert!(status.version.is_some(), "program hasil unduhan harus bisa menjawab --version");
    }
}
