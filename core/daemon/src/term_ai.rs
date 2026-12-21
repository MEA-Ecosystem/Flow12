//! Pengaturan terminal untuk AI (`<data_dir>/terminal-ai.json`).
//!
//! Sama seperti izin workflow untuk AI: pilihannya ada di tangan user, diatur
//! dari aplikasi, dan bawaannya mati. Tidak ada persetujuan per perintah;
//! aplikasi AI (mis. dialog konektor) sudah meminta izin user sebelum memanggil
//! alat, dan persetujuan lewat jendela Flow12 tidak bisa bekerja untuk AI web
//! yang tidak lewat komputer ini.
//!
//! - `local`: AI di komputer ini (stdio) boleh memakai terminal.
//! - `remote`: AI jarak jauh (HTTP) boleh memakai terminal. Tetap butuh MCP
//!   jarak jauh yang dinyalakan lebih dulu di `remote.rs`.
//! - `restrict_dirs` + `dirs`: AI hanya bekerja di dalam folder-folder ini.
//!
//! Batas folder menjaga folder kerja AI (tempat terminal dibuka dan ke mana
//! `cd`-nya boleh pergi), bukan sandbox: perintah yang menyebut path lain
//! secara langsung (mis. `rm /etc/x`) tidak dicegah.

use crate::mcp::Access;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

const FILE: &str = "terminal-ai.json";

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TerminalAi {
    /// AI di komputer ini (stdio).
    #[serde(default)]
    pub local: bool,
    /// AI jarak jauh (HTTP lewat tunnel).
    #[serde(default)]
    pub remote: bool,
    /// Batasi AI ke `dirs`. Mati = semua folder.
    #[serde(default)]
    pub restrict_dirs: bool,
    #[serde(default)]
    pub dirs: Vec<String>,
}

impl TerminalAi {
    pub fn allows(&self, access: Access) -> bool {
        match access {
            Access::Local => self.local,
            Access::Remote => self.remote,
        }
    }

    /// Folder yang membatasi AI, dalam bentuk kanonik. `None` = tidak dibatasi
    /// (batas mati, atau `/` termasuk di daftar). `Some(kosong)` = dibatasi tapi
    /// belum ada folder yang valid, jadi tidak ada yang boleh.
    pub fn limits(&self) -> Option<Vec<PathBuf>> {
        if !self.restrict_dirs {
            return None;
        }
        let dirs: Vec<PathBuf> = self.dirs.iter().filter_map(|d| std::fs::canonicalize(d).ok()).filter(|p| p.is_dir()).collect();
        if dirs.iter().any(|d| d.parent().is_none()) {
            return None;
        }
        Some(dirs)
    }

    /// Apakah `dir` ada di dalam folder yang diizinkan (selalu benar kalau tidak dibatasi).
    pub fn dir_allowed(&self, dir: &Path) -> bool {
        match self.limits() {
            None => true,
            Some(dirs) => std::fs::canonicalize(dir).is_ok_and(|d| dirs.iter().any(|allowed| d.starts_with(allowed))),
        }
    }
}

fn path(root: &Path) -> PathBuf {
    root.join(FILE)
}

/// Pengaturan saat ini. File tidak ada, rusak, atau tidak terbaca = semua mati.
pub fn load(root: &Path) -> TerminalAi {
    std::fs::read_to_string(path(root))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

/// Menyimpan pengaturan. Folder dirapikan dulu (bentuk kanonik, tanpa duplikat)
/// dan harus berupa folder yang ada. Mengembalikan yang tersimpan.
pub fn save(root: &Path, settings: &TerminalAi) -> Result<TerminalAi, String> {
    let mut dirs: Vec<String> = Vec::new();
    for raw in &settings.dirs {
        let canonical = std::fs::canonicalize(raw).map_err(|_| format!("folder '{raw}' tidak ditemukan"))?;
        if !canonical.is_dir() {
            return Err(format!("'{raw}' bukan folder"));
        }
        let text = canonical.display().to_string();
        if !dirs.contains(&text) {
            dirs.push(text);
        }
    }
    let clean = TerminalAi { dirs, ..settings.clone() };
    let text = serde_json::to_string_pretty(&clean).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(root).map_err(|e| e.to_string())?;
    let target = path(root);
    let tmp = target.with_extension("json.tmp");
    std::fs::write(&tmp, text).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, &target).map_err(|e| e.to_string())?;
    Ok(clean)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bawaan_semua_mati_dan_file_rusak_tetap_mati() {
        let tmp = tempfile::tempdir().unwrap();
        assert_eq!(load(tmp.path()), TerminalAi::default());
        assert!(!load(tmp.path()).allows(Access::Local) && !load(tmp.path()).allows(Access::Remote));
        std::fs::write(tmp.path().join(FILE), "{ rusak").unwrap();
        assert_eq!(load(tmp.path()), TerminalAi::default());
    }

    #[test]
    fn lokal_dan_jarak_jauh_dipilih_terpisah() {
        let tmp = tempfile::tempdir().unwrap();
        save(tmp.path(), &TerminalAi { local: true, ..Default::default() }).unwrap();
        let s = load(tmp.path());
        assert!(s.allows(Access::Local) && !s.allows(Access::Remote));
        save(tmp.path(), &TerminalAi { remote: true, ..Default::default() }).unwrap();
        let s = load(tmp.path());
        assert!(!s.allows(Access::Local) && s.allows(Access::Remote));
    }

    #[test]
    fn folder_dirapikan_dan_yang_tidak_ada_ditolak() {
        let tmp = tempfile::tempdir().unwrap();
        let a = tmp.path().join("a");
        std::fs::create_dir(&a).unwrap();
        let file = tmp.path().join("berkas.txt");
        std::fs::write(&file, "x").unwrap();
        let dotted = format!("{}/./", a.display());
        let saved = save(tmp.path(), &TerminalAi { restrict_dirs: true, dirs: vec![dotted, a.display().to_string()], ..Default::default() }).unwrap();
        assert_eq!(saved.dirs.len(), 1, "duplikat digabung: {:?}", saved.dirs);
        assert!(save(tmp.path(), &TerminalAi { dirs: vec!["/folder/ngawur".into()], ..Default::default() }).is_err());
        assert!(save(tmp.path(), &TerminalAi { dirs: vec![file.display().to_string()], ..Default::default() }).is_err());
        // Yang gagal tidak mengubah file yang sudah tersimpan.
        assert_eq!(load(tmp.path()).dirs, saved.dirs);
    }

    #[test]
    fn batas_folder_mencakup_subfolder_tapi_bukan_folder_sebelah_atau_induknya() {
        let tmp = tempfile::tempdir().unwrap();
        let ok = tmp.path().join("proyek");
        let sub = ok.join("src");
        let sibling = tmp.path().join("proyek-lain");
        for d in [&sub, &sibling] {
            std::fs::create_dir_all(d).unwrap();
        }
        let s = save(tmp.path(), &TerminalAi { restrict_dirs: true, dirs: vec![ok.display().to_string()], ..Default::default() }).unwrap();
        assert!(s.dir_allowed(&ok) && s.dir_allowed(&sub));
        assert!(!s.dir_allowed(&sibling), "nama berawalan sama bukan subfolder");
        assert!(!s.dir_allowed(tmp.path()), "induknya tidak termasuk");
        assert!(!s.dir_allowed(Path::new("/folder/ngawur")));
        // Batas mati = semua boleh; dibatasi tanpa folder = tidak ada yang boleh.
        assert!(TerminalAi::default().dir_allowed(Path::new("/")));
        let empty = TerminalAi { restrict_dirs: true, ..Default::default() };
        assert_eq!(empty.limits(), Some(Vec::new()));
        assert!(!empty.dir_allowed(&ok));
    }

    #[test]
    fn root_di_daftar_berarti_tidak_dibatasi() {
        let s = TerminalAi { restrict_dirs: true, dirs: vec!["/".into()], ..Default::default() };
        assert_eq!(s.limits(), None);
    }
}
