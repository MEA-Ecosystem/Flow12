//! Variable global: dipanggil dari workflow manapun lewat `{{var.NAMA}}`.
//!
//! Dua jenis:
//! - **Plaintext**: nilai tersimpan apa adanya di `variables.json` bersama
//!   metadatanya. Boleh dilihat, diubah, dan dihapus lewat UI. Ekspor
//!   workflow hanya membawa teks `{{var.NAMA}}`, bukan nilainya.
//! - **Secret**: hanya metadata (nama) yang tersimpan di `variables.json`.
//!   Nilai aslinya tersimpan di penyimpanan kredensial OS (Keychain di
//!   macOS, Credential Manager di Windows, Secret Service/libsecret di
//!   Linux) lewat crate `keyring`. Hanya bisa diperbarui atau dihapus lewat
//!   UI — tidak pernah dibaca balik untuk ditampilkan.
//!
//! **Mode server** (Unix): kalau `<data_dir>/secrets.json` ada, nilai secret
//! disimpan di file itu (izin 0600), bukan di keyring OS. Dibuat lewat
//! `flow12d secrets use-file`. Nilainya TIDAK terenkripsi: proses apa pun
//! yang berjalan sebagai user yang sama bisa membacanya.
//!
//! `variables.json` sendiri hanya berisi nama dan jenis (`is_secret`),
//! tidak pernah berisi nilai rahasia apa pun — jadi aman dibaca manusia
//! atau AI asisten yang mengakses `variables.json` secara langsung.
//!
//! Catatan arsitektur: ini SENGAJA terpisah dari `auth.rs` (sesi login
//! akun MEA Ecosystem). `auth.rs` menyimpan token sesi aplikasi sendiri
//! (file permission 0600) dan bukan untuk kredensial pihak ketiga milik
//! user (SMTP, API key, dst) — itu urusan modul ini, dengan jaminan lebih
//! kuat (OS keychain) karena memang itu yang diminta untuk data semacam
//! ini.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

const SERVICE_NAME: &str = "flow12";

type Secrets = std::collections::BTreeMap<String, String>;

#[derive(Debug, thiserror::Error)]
pub enum VariableError {
    #[error("nama variable '{0}' tidak valid: hanya boleh huruf, angka, dan garis bawah (_), diawali huruf atau garis bawah")]
    InvalidName(String),

    #[error("variable '{0}' tidak ditemukan")]
    NotFound(String),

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

    #[error("gagal parse JSON di {path}: {source}")]
    Parse {
        path: PathBuf,
        #[source]
        source: serde_json::Error,
    },

    #[error("penyimpanan secret berbasis file hanya didukung di Linux/macOS")]
    FileUnsupported,

    #[error("sudah ada secret di keyring OS; hapus dulu, beralih, lalu isi ulang")]
    SecretsExist,

    #[error("gagal mengakses penyimpanan kredensial OS untuk '{name}': {source}")]
    Keyring {
        name: String,
        #[source]
        source: keyring::Error,
    },
}

impl From<crate::storage::StorageError> for VariableError {
    fn from(e: crate::storage::StorageError) -> Self {
        VariableError::Write {
            path: PathBuf::new(),
            source: std::io::Error::other(e.to_string()),
        }
    }
}

/// Metadata satu variable (tanpa nilai rahasia).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Variable {
    pub name: String,
    pub is_secret: bool,
    /// Hanya terisi untuk variable plaintext. `None` untuk secret —
    /// nilainya ada di OS keychain, bukan di sini.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
}

/// Nama valid: `[A-Za-z_][A-Za-z0-9_]*`, mengikuti konvensi penamaan
/// variable pada umumnya supaya aman dipakai di `{{var.NAMA}}`.
fn validate_name(name: &str) -> Result<(), VariableError> {
    let valid = name.chars().enumerate().all(|(i, c)| {
        if i == 0 {
            c.is_ascii_alphabetic() || c == '_'
        } else {
            c.is_ascii_alphanumeric() || c == '_'
        }
    });
    if name.is_empty() || !valid {
        return Err(VariableError::InvalidName(name.to_string()));
    }
    Ok(())
}

fn variables_file(root: &Path) -> PathBuf {
    root.join("variables.json")
}

/// Representasi di disk: hanya metadata, nilai plaintext ikut di sini,
/// nilai secret TIDAK PERNAH ikut di sini.
#[derive(Debug, Default, Serialize, Deserialize)]
struct VariablesFile {
    #[serde(default)]
    variables: Vec<Variable>,
}

pub struct VariableStore {
    root: PathBuf,
}

impl VariableStore {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// Folder data tempat store ini bekerja. Dipakai runner untuk menemukan
    /// folder `workflows/` yang sama (node SubWorkflow).
    pub(crate) fn root(&self) -> &std::path::Path {
        &self.root
    }

    /// Dipakai UI (Tauri command) & daemon untuk membuka store di lokasi
    /// data default, sama seperti `storage::data_dir()` dipakai modul lain.
    pub fn default_store() -> Result<Self, VariableError> {
        Ok(Self::new(crate::storage::data_dir()?))
    }

    fn read_file(&self) -> Result<VariablesFile, VariableError> {
        let path = variables_file(&self.root);
        if !path.exists() {
            return Ok(VariablesFile::default());
        }
        let content = std::fs::read_to_string(&path).map_err(|source| VariableError::Read {
            path: path.clone(),
            source,
        })?;
        serde_json::from_str(&content).map_err(|source| VariableError::Parse { path, source })
    }

    fn write_file(&self, file: &VariablesFile) -> Result<(), VariableError> {
        std::fs::create_dir_all(&self.root).map_err(|source| VariableError::Write {
            path: self.root.clone(),
            source,
        })?;
        let path = variables_file(&self.root);
        let json = serde_json::to_string_pretty(file).map_err(|source| VariableError::Parse {
            path: path.clone(),
            source,
        })?;
        std::fs::write(&path, json).map_err(|source| VariableError::Write { path, source })
    }

    fn secrets_path(&self) -> PathBuf {
        self.root.join("secrets.json")
    }

    /// Benar kalau secret disimpan di file, bukan keyring OS.
    pub fn uses_secret_file(&self) -> bool {
        cfg!(unix) && self.secrets_path().exists()
    }

    /// Beralih ke penyimpanan file. Ditolak kalau sudah ada secret di keyring,
    /// supaya nilainya tidak mendadak "hilang".
    pub fn use_secret_file(&self) -> Result<(), VariableError> {
        if !cfg!(unix) {
            return Err(VariableError::FileUnsupported);
        }
        if self.uses_secret_file() {
            return Ok(());
        }
        if self.list()?.iter().any(|v| v.is_secret) {
            return Err(VariableError::SecretsExist);
        }
        self.write_secrets(&Secrets::new())
    }

    fn read_secrets(&self) -> Result<Secrets, VariableError> {
        let path = self.secrets_path();
        let content = std::fs::read_to_string(&path).map_err(|source| VariableError::Read {
            path: path.clone(),
            source,
        })?;
        serde_json::from_str(&content).map_err(|source| VariableError::Parse { path, source })
    }

    /// Ditulis ke file sementara berizin 0600 sejak dibuat, lalu di-rename.
    fn write_secrets(&self, secrets: &Secrets) -> Result<(), VariableError> {
        let path = self.secrets_path();
        let tmp = path.with_extension(format!("tmp-{}", uuid::Uuid::new_v4()));
        let write = || -> std::io::Result<()> {
            use std::io::Write;
            std::fs::create_dir_all(&self.root)?;
            let mut options = std::fs::OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
            let mut file = options.open(&tmp)?;
            file.write_all(&serde_json::to_vec_pretty(secrets)?)?;
            file.sync_all()?;
            std::fs::rename(&tmp, &path)
        };
        write().map_err(|source| {
            let _ = std::fs::remove_file(&tmp);
            VariableError::Write { path: path.clone(), source }
        })
    }

    fn put_secret(&self, name: &str, value: &str) -> Result<(), VariableError> {
        if self.uses_secret_file() {
            let mut secrets = self.read_secrets()?;
            secrets.insert(name.to_string(), value.to_string());
            return self.write_secrets(&secrets);
        }
        Self::keyring_entry(name)?
            .set_password(value)
            .map_err(|source| VariableError::Keyring { name: name.to_string(), source })
    }

    fn get_secret(&self, name: &str) -> Result<String, VariableError> {
        if self.uses_secret_file() {
            return self
                .read_secrets()?
                .remove(name)
                .ok_or_else(|| VariableError::NotFound(name.to_string()));
        }
        Self::keyring_entry(name)?
            .get_password()
            .map_err(|source| VariableError::Keyring { name: name.to_string(), source })
    }

    /// Nilai yang memang sudah tidak ada dianggap berhasil dihapus.
    fn remove_secret(&self, name: &str) -> Result<(), VariableError> {
        if self.uses_secret_file() {
            let mut secrets = self.read_secrets()?;
            secrets.remove(name);
            return self.write_secrets(&secrets);
        }
        match Self::keyring_entry(name)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(source) => Err(VariableError::Keyring { name: name.to_string(), source }),
        }
    }

    fn keyring_entry(name: &str) -> Result<keyring::Entry, VariableError> {
        keyring::Entry::new(SERVICE_NAME, name).map_err(|source| VariableError::Keyring {
            name: name.to_string(),
            source,
        })
    }

    /// Daftar seluruh variable (metadata saja; nilai secret tidak pernah
    /// ikut, sesuai field `Variable::value` yang `None` untuk secret).
    pub fn list(&self) -> Result<Vec<Variable>, VariableError> {
        let mut vars = self.read_file()?.variables;
        vars.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(vars)
    }

    /// Membuat atau memperbarui satu variable.
    ///
    /// - Plaintext: `value` disimpan langsung di `variables.json`.
    /// - Secret: `value` disimpan ke OS keychain; `variables.json` hanya
    ///   mencatat nama dan `is_secret: true`.
    ///
    /// Mengganti jenis variable (plaintext -> secret atau sebaliknya)
    /// otomatis membersihkan sisa data di tempat lama.
    pub fn set(&self, name: &str, is_secret: bool, value: &str) -> Result<(), VariableError> {
        validate_name(name)?;
        let mut file = self.read_file()?;

        if is_secret {
            self.put_secret(name, value)?;
        }

        match file.variables.iter_mut().find(|v| v.name == name) {
            Some(existing) => {
                // Berganti dari secret -> plaintext: hapus sisa di keychain lama.
                if existing.is_secret && !is_secret {
                    let _ = self.remove_secret(name);
                }
                existing.is_secret = is_secret;
                existing.value = (!is_secret).then(|| value.to_string());
            }
            None => file.variables.push(Variable {
                name: name.to_string(),
                is_secret,
                value: (!is_secret).then(|| value.to_string()),
            }),
        }

        self.write_file(&file)
    }

    /// Menghapus satu variable, termasuk nilainya di keychain kalau secret.
    pub fn delete(&self, name: &str) -> Result<(), VariableError> {
        let mut file = self.read_file()?;
        let index = file
            .variables
            .iter()
            .position(|v| v.name == name)
            .ok_or_else(|| VariableError::NotFound(name.to_string()))?;
        let removed = file.variables.remove(index);

        if removed.is_secret {
            self.remove_secret(name)?;
        }

        self.write_file(&file)
    }

    /// Mengganti setiap nilai secret di `text` dengan `•••`. Dipakai untuk
    /// semua yang dicatat atau ditampilkan (riwayat, log langsung,
    /// peringatan, MCP). Secret yang tidak bisa dibaca dilewati.
    pub fn redact(&self, text: &str) -> String {
        redact_values(text, &self.secret_values())
    }

    /// Nilai semua secret yang terbaca. Diambil sekali lalu dipakai berkali-kali
    /// dengan [`redact_values`], supaya banyak teks disensor tanpa membuka
    /// penyimpanan kredensial OS berulang kali.
    pub fn secret_values(&self) -> Vec<String> {
        self.list()
            .unwrap_or_default()
            .iter()
            .filter(|v| v.is_secret)
            .filter_map(|v| self.resolve(&v.name).ok())
            .collect()
    }

    /// Mengambil nilai asli satu variable untuk dipakai saat eksekusi
    /// node (resolusi `{{var.NAMA}}`). Ini satu-satunya jalan nilai
    /// secret terbaca — dipanggil daemon saat menjalankan node, tidak
    /// pernah dikirim balik ke UI.
    pub fn resolve(&self, name: &str) -> Result<String, VariableError> {
        let file = self.read_file()?;
        let var = file
            .variables
            .iter()
            .find(|v| v.name == name)
            .ok_or_else(|| VariableError::NotFound(name.to_string()))?;

        if var.is_secret {
            self.get_secret(name)
        } else {
            Ok(var.value.clone().unwrap_or_default())
        }
    }
}

/// Nilai yang lebih pendek dari ini tidak disensor, supaya output tidak
/// rusak gara-gara secret seperti "1" cocok di mana-mana.
const MIN_REDACT_CHARS: usize = 4;

pub fn redact_values(text: &str, secrets: &[String]) -> String {
    let mut forms: Vec<String> = Vec::new();
    for secret in secrets {
        if secret.chars().count() < MIN_REDACT_CHARS {
            continue;
        }
        forms.push(secret.clone());
        // Bentuk yang sudah di-escape, mis. di dalam respons JSON.
        if let Ok(quoted) = serde_json::to_string(secret) {
            forms.push(quoted[1..quoted.len() - 1].to_string());
        }
    }
    // Yang terpanjang dulu, supaya tidak tersisa potongan secret lain.
    forms.sort_by_key(|f| std::cmp::Reverse(f.len()));
    forms
        .iter()
        .fold(text.to_string(), |out, form| out.replace(form, "•••"))
}

#[cfg(test)]
mod tests {
    use super::*;

    // Lingkungan CI/sandbox sering tidak punya backend keyring OS (tidak
    // ada D-Bus/Secret Service, dsb). Tes yang menyentuh keyring dilewati
    // dengan aman kalau begitu, bukan dianggap gagal.
    fn keyring_tersedia() -> bool {
        keyring::Entry::new(SERVICE_NAME, "flow12-test-probe")
            .and_then(|e| match e.set_password("x") {
                Ok(()) => {
                    let _ = e.delete_credential();
                    Ok(())
                }
                Err(e) => Err(e),
            })
            .is_ok()
    }

    #[cfg(unix)]
    #[test]
    fn mode_file_menyimpan_secret_tanpa_keyring() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let store = VariableStore::new(tmp.path());
        store.use_secret_file().unwrap();
        store.set("TOKEN", true, "rahasia-123").unwrap();

        let path = tmp.path().join("secrets.json");
        assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        assert!(!std::fs::read_to_string(variables_file(tmp.path())).unwrap().contains("rahasia-123"));
        assert_eq!(store.resolve("TOKEN").unwrap(), "rahasia-123");
        assert_eq!(store.redact("x rahasia-123"), "x •••");

        store.set("TOKEN", false, "biasa").unwrap();
        assert!(!std::fs::read_to_string(&path).unwrap().contains("rahasia-123"));
        store.set("TOKEN", true, "rahasia-456").unwrap();
        store.delete("TOKEN").unwrap();
        assert!(!std::fs::read_to_string(&path).unwrap().contains("rahasia-456"));
    }

    #[test]
    fn nilai_secret_disensor() {
        let secrets = vec!["abc123".to_string(), "abc123-panjang".to_string(), "xy".to_string()];
        assert_eq!(
            redact_values("/botabc123-panjang/x abc123 xy", &secrets),
            "/bot•••/x ••• xy"
        );
    }

    #[test]
    fn nama_valid_dan_tidak_valid() {
        assert!(validate_name("GITHUB_PAT").is_ok());
        assert!(validate_name("_private9").is_ok());
        assert!(validate_name("9invalid").is_err());
        assert!(validate_name("ada spasi").is_err());
        assert!(validate_name("").is_err());
        assert!(validate_name("ada-strip").is_err());
    }

    #[test]
    fn plaintext_tersimpan_apa_adanya_di_file() {
        let tmp = tempfile::tempdir().unwrap();
        let store = VariableStore::new(tmp.path());

        store.set("TELEGRAM_CHAT_ID", false, "12345").unwrap();

        let raw = std::fs::read_to_string(variables_file(tmp.path())).unwrap();
        assert!(raw.contains("12345"), "nilai plaintext harus kebaca langsung di file");

        let list = store.list().unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].name, "TELEGRAM_CHAT_ID");
        assert!(!list[0].is_secret);
        assert_eq!(list[0].value.as_deref(), Some("12345"));

        assert_eq!(store.resolve("TELEGRAM_CHAT_ID").unwrap(), "12345");
    }

    #[test]
    fn nama_tidak_valid_ditolak() {
        let tmp = tempfile::tempdir().unwrap();
        let store = VariableStore::new(tmp.path());
        assert!(matches!(
            store.set("9bad", false, "x"),
            Err(VariableError::InvalidName(_))
        ));
    }

    #[test]
    fn resolve_variable_tidak_ada_mengembalikan_not_found() {
        let tmp = tempfile::tempdir().unwrap();
        let store = VariableStore::new(tmp.path());
        assert!(matches!(
            store.resolve("TIDAK_ADA"),
            Err(VariableError::NotFound(_))
        ));
    }

    #[test]
    fn delete_variable_tidak_ada_mengembalikan_not_found() {
        let tmp = tempfile::tempdir().unwrap();
        let store = VariableStore::new(tmp.path());
        assert!(matches!(
            store.delete("TIDAK_ADA"),
            Err(VariableError::NotFound(_))
        ));
    }

    #[test]
    fn plaintext_bisa_dihapus() {
        let tmp = tempfile::tempdir().unwrap();
        let store = VariableStore::new(tmp.path());
        store.set("X", false, "1").unwrap();
        store.delete("X").unwrap();
        assert!(store.list().unwrap().is_empty());
    }

    #[test]
    fn secret_tidak_pernah_tersimpan_plaintext_di_file() {
        if !keyring_tersedia() {
            eprintln!("lewati: tidak ada backend keyring OS di lingkungan ini");
            return;
        }
        let tmp = tempfile::tempdir().unwrap();
        let store = VariableStore::new(tmp.path());

        store.set("GITHUB_PAT", true, "rahasia-banget-123").unwrap();

        let raw = std::fs::read_to_string(variables_file(tmp.path())).unwrap();
        assert!(
            !raw.contains("rahasia-banget-123"),
            "nilai secret TIDAK BOLEH ada di file variables.json"
        );

        let list = store.list().unwrap();
        assert_eq!(list.len(), 1);
        assert!(list[0].is_secret);
        assert_eq!(list[0].value, None, "metadata secret tidak boleh bawa nilai");

        assert_eq!(store.resolve("GITHUB_PAT").unwrap(), "rahasia-banget-123");

        store.delete("GITHUB_PAT").unwrap();
    }

    #[test]
    fn ganti_plaintext_ke_secret_dan_sebaliknya() {
        if !keyring_tersedia() {
            eprintln!("lewati: tidak ada backend keyring OS di lingkungan ini");
            return;
        }
        let tmp = tempfile::tempdir().unwrap();
        let store = VariableStore::new(tmp.path());

        store.set("TOKEN", false, "awal-plaintext").unwrap();
        store.set("TOKEN", true, "sekarang-secret").unwrap();

        let raw = std::fs::read_to_string(variables_file(tmp.path())).unwrap();
        assert!(!raw.contains("sekarang-secret"));
        assert_eq!(store.resolve("TOKEN").unwrap(), "sekarang-secret");

        store.set("TOKEN", false, "balik-plaintext").unwrap();
        assert_eq!(store.resolve("TOKEN").unwrap(), "balik-plaintext");

        store.delete("TOKEN").unwrap();
    }
}
