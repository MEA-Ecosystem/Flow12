//! Node Transform berbahasa Python. Butuh Python 3 (tersedia di runner CI).

use flow12d::model::{NodeKind, ScriptLanguage};
use flow12d::python::transform;

#[test]
fn hasil_string_apa_adanya_nilai_lain_jadi_json() {
    assert_eq!(transform("prev.strip().upper()", " halo ✓ ").unwrap(), "HALO ✓");
    assert_eq!(transform("len(json)", "[1, 2, 3]").unwrap(), "3");
}

#[test]
fn boleh_beberapa_baris_dan_print_tidak_ikut_jadi_hasil() {
    let code = "print('debug')\nbaris = prev.split(',')\n'|'.join(baris)";
    assert_eq!(transform(code, "a,b").unwrap(), "a|b");
}

#[test]
fn isi_prev_tidak_pernah_dijalankan() {
    let prev = "__import__('os')._exit(3)";
    assert_eq!(transform("prev", prev).unwrap(), prev);
}

#[test]
fn error_dan_hasil_kosong_ditolak() {
    assert!(transform("1 / 0", "").unwrap_err().contains("ZeroDivisionError"));
    assert!(transform("x = 1", "").is_err());
    assert!(transform("None", "").is_err());
}

#[test]
fn file_lama_tanpa_language_tetap_javascript() {
    let kind: NodeKind = serde_json::from_str(r#"{"type":"Transform","expression":"prev"}"#).unwrap();
    assert!(matches!(
        kind,
        NodeKind::Transform {
            language: ScriptLanguage::Javascript,
            ..
        }
    ));
}
