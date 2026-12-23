//! Implementasi node JSON/CSV Query: ekstrak satu nilai dari data
//! terstruktur tanpa perlu menulis expression JS/Python.

use crate::executor::render;
use crate::variables::VariableStore;
use serde_json::Value;

/// Bahasa jalur yang dipakai node Query.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QueryFormat {
    Json,
    Csv,
}

/// Mengambil satu nilai dari `prev` (JSON atau CSV) memakai `path`.
///
/// Untuk JSON: jalur dipisah titik, contoh `data.items.0.name`
/// (angka berarti index array). Hasil non-string diserialisasi ke JSON.
///
/// Untuk CSV: jalur berbentuk `baris.kolom`, baris dan kolom dimulai dari 0,
/// baris 0 dianggap header dan dilewati secara otomatis kecuali `path`
/// memakai nama kolom, contoh `1.nama_kolom` atau `1.2`. Baris pertama
/// (index data, bukan termasuk header) adalah 0.
pub fn query(
    format: QueryFormat,
    path: &str,
    prev: &str,
    vars: &VariableStore,
) -> Result<String, String> {
    query_path(format, &render(path, prev, vars)?, prev)
}

/// Query dengan path yang template-nya sudah diisi.
pub(crate) fn query_path(format: QueryFormat, path: &str, prev: &str) -> Result<String, String> {
    match format {
        QueryFormat::Json => query_json(path, prev),
        QueryFormat::Csv => query_csv(path, prev),
    }
}

fn query_json(path: &str, prev: &str) -> Result<String, String> {
    let root: Value = serde_json::from_str(prev).map_err(|e| format!("JSON tidak valid: {e}"))?;
    let mut current = &root;
    if !path.trim().is_empty() {
        for segment in path.split('.') {
            current = match (current, segment.parse::<usize>()) {
                (Value::Array(arr), Ok(i)) => arr
                    .get(i)
                    .ok_or_else(|| format!("index '{i}' di luar jangkauan array"))?,
                (Value::Object(_), _) => current
                    .get(segment)
                    .ok_or_else(|| format!("field '{segment}' tidak ditemukan"))?,
                _ => return Err(format!("tidak bisa mengakses '{segment}' di jalur '{path}'")),
            };
        }
    }
    Ok(match current {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    })
}

/// Parser CSV sederhana: mendukung field dikutip (`"..."`) dengan escape `""`,
/// tapi tidak mendukung newline di dalam field dikutip.
fn parse_csv(text: &str) -> Vec<Vec<String>> {
    text.lines()
        .filter(|line| !line.is_empty())
        .map(parse_csv_line)
        .collect()
}

fn parse_csv_line(line: &str) -> Vec<String> {
    let mut fields = Vec::new();
    let mut field = String::new();
    let mut in_quotes = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if in_quotes && chars.peek() == Some(&'"') => {
                field.push('"');
                chars.next();
            }
            '"' => in_quotes = !in_quotes,
            ',' if !in_quotes => {
                fields.push(std::mem::take(&mut field));
            }
            c => field.push(c),
        }
    }
    fields.push(field);
    fields
}

fn query_csv(path: &str, prev: &str) -> Result<String, String> {
    let rows = parse_csv(prev);
    if rows.is_empty() {
        return Err("CSV kosong".to_string());
    }
    let header = &rows[0];

    let mut parts = path.splitn(2, '.');
    let row_part = parts
        .next()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "jalur CSV harus berbentuk 'baris.kolom', contoh '0.nama'".to_string())?;
    let col_part = parts
        .next()
        .ok_or_else(|| "jalur CSV harus berbentuk 'baris.kolom', contoh '0.nama'".to_string())?;

    let row_index: usize = row_part
        .parse()
        .map_err(|_| format!("index baris '{row_part}' harus berupa angka"))?;
    let row = rows
        .get(row_index + 1) // +1 karena baris 0 di `rows` adalah header
        .ok_or_else(|| format!("baris data index {row_index} di luar jangkauan"))?;

    let col_index = match col_part.parse::<usize>() {
        Ok(i) => i,
        Err(_) => header
            .iter()
            .position(|h| h == col_part)
            .ok_or_else(|| format!("kolom '{col_part}' tidak ditemukan di header"))?,
    };

    row.get(col_index)
        .cloned()
        .ok_or_else(|| format!("kolom index {col_index} di luar jangkauan baris {row_index}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_field_sederhana() {
        let out = query_json("name", r#"{"name":"Budi","age":20}"#).unwrap();
        assert_eq!(out, "Budi");
    }

    #[test]
    fn json_array_dan_nested() {
        let data = r#"{"items":[{"name":"A"},{"name":"B"}]}"#;
        assert_eq!(query_json("items.1.name", data).unwrap(), "B");
    }

    #[test]
    fn json_path_kosong_mengembalikan_semua() {
        let out = query_json("", r#"{"a":1}"#).unwrap();
        assert_eq!(out, r#"{"a":1}"#);
    }

    #[test]
    fn json_field_tidak_ada_jadi_error() {
        assert!(query_json("missing", r#"{"a":1}"#).is_err());
    }

    #[test]
    fn csv_kolom_nama() {
        let csv = "nama,umur\nBudi,20\nSiti,25";
        assert_eq!(query_csv("1.nama", csv).unwrap(), "Siti");
    }

    #[test]
    fn csv_kolom_index() {
        let csv = "nama,umur\nBudi,20\nSiti,25";
        assert_eq!(query_csv("0.1", csv).unwrap(), "20");
    }

    #[test]
    fn csv_field_dikutip_dengan_koma() {
        let csv = "nama,kota\n\"Budi, S.\",Jakarta";
        assert_eq!(query_csv("0.nama", csv).unwrap(), "Budi, S.");
    }

    #[test]
    fn csv_baris_di_luar_jangkauan() {
        let csv = "nama,umur\nBudi,20";
        assert!(query_csv("5.nama", csv).is_err());
    }
}
