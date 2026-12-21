//! Zip dan ekstrak zip untuk node Archive. Ekstraksi menolak jalur keluar
//! folder tujuan (zip-slip), melewati symlink, dan dibatasi jumlah entri
//! serta total ukuran supaya zip bomb tidak menghabiskan disk.

use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

const MAX_ENTRIES: usize = 10_000;
const MAX_TOTAL_BYTES: u64 = 2 * 1024 * 1024 * 1024;

fn err(context: &str, e: impl std::fmt::Display) -> String {
    format!("{context}: {e}")
}

/// Mengompres file atau folder (rekursif) ke `dest`. Output = path zip.
pub fn zip_path(source: &Path, dest: &Path) -> Result<String, String> {
    let meta = fs::symlink_metadata(source).map_err(|e| err(&format!("tidak bisa membaca {}", source.display()), e))?;
    if meta.file_type().is_symlink() {
        return Err("sumber berupa symlink; pakai path aslinya".to_string());
    }
    if let Some(parent) = dest.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent).map_err(|e| err("gagal membuat folder tujuan", e))?;
    }
    if meta.is_dir() {
        let src = fs::canonicalize(source).map_err(|e| err("path sumber", e))?;
        let out_parent = dest.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or_else(|| Path::new("."));
        let out = fs::canonicalize(out_parent).map_err(|e| err("path tujuan", e))?;
        if out.starts_with(&src) {
            return Err("file zip tidak boleh disimpan di dalam folder yang dikompres".to_string());
        }
    }

    let file = File::create(dest).map_err(|e| err(&format!("gagal membuat {}", dest.display()), e))?;
    let mut writer = ZipWriter::new(file);
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    let mut state = (0usize, 0u64);
    if meta.is_dir() {
        add_dir(&mut writer, source, source, options, &mut state)?;
    } else {
        let name = source.file_name().and_then(|n| n.to_str()).ok_or("nama file tidak valid")?;
        add_file(&mut writer, source, name, options, &mut state)?;
    }
    writer.finish().map_err(|e| err("gagal menutup zip", e))?;
    Ok(dest.display().to_string())
}

fn bump(state: &mut (usize, u64), size: u64) -> Result<(), String> {
    state.0 += 1;
    state.1 = state.1.saturating_add(size);
    if state.0 > MAX_ENTRIES {
        return Err(format!("terlalu banyak file (maks. {MAX_ENTRIES})"));
    }
    if state.1 > MAX_TOTAL_BYTES {
        return Err("total ukuran melebihi 2 GiB".to_string());
    }
    Ok(())
}

fn add_file(
    writer: &mut ZipWriter<File>,
    path: &Path,
    name: &str,
    options: SimpleFileOptions,
    state: &mut (usize, u64),
) -> Result<(), String> {
    let size = fs::metadata(path).map_err(|e| err("metadata", e))?.len();
    bump(state, size)?;
    writer
        .start_file(name, options.large_file(size >= u64::from(u32::MAX)))
        .map_err(|e| err("gagal menulis zip", e))?;
    let mut input = File::open(path).map_err(|e| err(&format!("gagal membuka {}", path.display()), e))?;
    io::copy(&mut input, writer).map_err(|e| err("gagal menyalin isi", e))?;
    Ok(())
}

fn add_dir(
    writer: &mut ZipWriter<File>,
    root: &Path,
    dir: &Path,
    options: SimpleFileOptions,
    state: &mut (usize, u64),
) -> Result<(), String> {
    let mut entries: Vec<_> = fs::read_dir(dir)
        .map_err(|e| err(&format!("gagal membaca {}", dir.display()), e))?
        .filter_map(Result::ok)
        .collect();
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let path = entry.path();
        let kind = entry.file_type().map_err(|e| err("jenis file", e))?;
        if kind.is_symlink() {
            continue;
        }
        let rel = path.strip_prefix(root).map_err(|e| err("path relatif", e))?;
        let name = rel.components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/");
        if kind.is_dir() {
            bump(state, 0)?;
            writer.add_directory(format!("{name}/"), options).map_err(|e| err("gagal menulis zip", e))?;
            add_dir(writer, root, &path, options, state)?;
        } else if kind.is_file() {
            add_file(writer, &path, &name, options, state)?;
        }
    }
    Ok(())
}

/// Mengekstrak ke `dest_dir`. Output = path folder tujuan.
pub fn unzip_to(source: &Path, dest_dir: &Path) -> Result<String, String> {
    let file = File::open(source).map_err(|e| err(&format!("gagal membuka {}", source.display()), e))?;
    let mut archive = ZipArchive::new(file).map_err(|e| err("bukan file zip yang valid", e))?;
    if archive.len() > MAX_ENTRIES {
        return Err(format!("terlalu banyak entri ({}; maks. {MAX_ENTRIES})", archive.len()));
    }
    fs::create_dir_all(dest_dir).map_err(|e| err("gagal membuat folder tujuan", e))?;

    let mut written = 0u64;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(|e| err("entri rusak", e))?;
        let Some(rel) = entry.enclosed_name() else {
            return Err(format!("entri '{}' mencoba keluar dari folder tujuan; ekstraksi dibatalkan", entry.name()));
        };
        if entry.unix_mode().is_some_and(|m| m & 0o170000 == 0o120000) {
            continue; // symlink
        }
        let out: PathBuf = dest_dir.join(rel);
        if entry.is_dir() {
            fs::create_dir_all(&out).map_err(|e| err("gagal membuat folder", e))?;
            continue;
        }
        if let Some(parent) = out.parent() {
            fs::create_dir_all(parent).map_err(|e| err("gagal membuat folder", e))?;
        }
        let mut target = File::create(&out).map_err(|e| err(&format!("gagal menulis {}", out.display()), e))?;
        let remaining = MAX_TOTAL_BYTES - written;
        let copied = io::copy(&mut (&mut entry as &mut dyn Read).take(remaining + 1), &mut target)
            .map_err(|e| err("gagal mengekstrak", e))?;
        written += copied;
        if written > MAX_TOTAL_BYTES {
            return Err("hasil ekstraksi melebihi 2 GiB; dibatalkan".to_string());
        }
    }
    Ok(dest_dir.display().to_string())
}
