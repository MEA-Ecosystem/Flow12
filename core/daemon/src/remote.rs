//! Daftar workflow yang boleh dipakai AI dari jarak jauh (MCP remote).
//!
//! Bawaannya kosong: tidak ada workflow yang boleh. Daftar disimpan di
//! `<data_dir>/remote-access.json`, terpisah dari file workflow, jadi tidak
//! ikut terekspor atau terimpor. Impor selalu membuat ID baru, sehingga
//! workflow kiriman orang lain tidak pernah otomatis masuk daftar ini.

use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use uuid::Uuid;

#[derive(Debug, thiserror::Error)]
pub enum RemoteError {
    #[error("gagal membaca {path}: {source}")]
    Read {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("gagal menulis {path}: {source}")]
    Write {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("isi {path} tidak valid: {source}")]
    Parse {
        path: PathBuf,
        #[source]
        source: serde_json::Error,
    },
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteAccess {
    #[serde(default)]
    workflows: BTreeSet<Uuid>,
}

impl RemoteAccess {
    pub fn allows(&self, id: Uuid) -> bool {
        self.workflows.contains(&id)
    }

    /// `true` kalau sebelumnya belum diizinkan.
    pub fn allow(&mut self, id: Uuid) -> bool {
        self.workflows.insert(id)
    }

    /// `true` kalau sebelumnya diizinkan.
    pub fn deny(&mut self, id: Uuid) -> bool {
        self.workflows.remove(&id)
    }

    pub fn ids(&self) -> impl Iterator<Item = Uuid> + '_ {
        self.workflows.iter().copied()
    }
}

fn path(root: &Path) -> PathBuf {
    root.join("remote-access.json")
}

/// File belum ada berarti daftar kosong. File rusak adalah error; pemanggil
/// yang melayani AI harus menganggapnya sebagai "tidak ada yang boleh".
pub fn load(root: &Path) -> Result<RemoteAccess, RemoteError> {
    let path = path(root);
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(RemoteAccess::default()),
        Err(source) => return Err(RemoteError::Read { path, source }),
    };
    serde_json::from_str(&text).map_err(|source| RemoteError::Parse { path, source })
}

/// Ditulis lewat file sementara lalu diganti, supaya tidak pernah setengah tertulis.
pub fn save(root: &Path, access: &RemoteAccess) -> Result<(), RemoteError> {
    let path = path(root);
    let write_err = |source| RemoteError::Write {
        path: path.clone(),
        source,
    };
    std::fs::create_dir_all(root).map_err(write_err)?;
    let json = serde_json::to_string_pretty(access).map_err(|source| RemoteError::Parse {
        path: path.clone(),
        source,
    })?;
    let tmp = root.join("remote-access.json.tmp");
    std::fs::write(&tmp, json).map_err(write_err)?;
    std::fs::rename(&tmp, &path).map_err(write_err)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bawaannya_kosong_dan_menolak_semua() {
        let tmp = tempfile::tempdir().unwrap();
        let access = load(tmp.path()).unwrap();
        assert!(!access.allows(Uuid::new_v4()));
        assert_eq!(access.ids().count(), 0);
    }

    #[test]
    fn izin_tersimpan_dan_bisa_dicabut() {
        let tmp = tempfile::tempdir().unwrap();
        let id = Uuid::new_v4();

        let mut access = load(tmp.path()).unwrap();
        assert!(access.allow(id));
        assert!(!access.allow(id), "mengizinkan dua kali tidak mengubah apa pun");
        save(tmp.path(), &access).unwrap();

        let mut access = load(tmp.path()).unwrap();
        assert!(access.allows(id));
        assert!(access.deny(id));
        assert!(!access.deny(id));
        save(tmp.path(), &access).unwrap();
        assert!(!load(tmp.path()).unwrap().allows(id));
    }

    #[test]
    fn file_rusak_adalah_error_bukan_daftar_kosong_diam_diam() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(path(tmp.path()), "{ rusak").unwrap();
        assert!(matches!(load(tmp.path()), Err(RemoteError::Parse { .. })));
    }
}
