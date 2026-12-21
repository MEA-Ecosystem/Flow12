//! Node Telegram/Discord (validasi sebelum jaringan) dan pemicu sistem.

use flow12d::model::{Node, NodeKind, NodePosition, SystemEvent, Workflow};
use flow12d::nodes;
use flow12d::variables::VariableStore;

fn vars() -> (tempfile::TempDir, VariableStore) {
    let dir = tempfile::tempdir().unwrap();
    let v = VariableStore::new(dir.path());
    (dir, v)
}

#[test]
fn telegram_menolak_token_yang_bukan_token() {
    let (_d, v) = vars();
    for isi in ["", "tanpa-titik-dua", "123:abc/../x", "123:abc?x=1", "12 3:abc"] {
        v.set("TG", false, isi).unwrap_or(());
        let err = nodes::telegram("TG", "1", "halo", "", &v).unwrap_err();
        assert!(err.contains("bukan bot token") || err.contains("TG"), "{isi}: {err}");
    }
    // Nama variable tidak ada: pesan menyebut namanya, tidak memuat nilai apa pun.
    assert!(nodes::telegram("TIDAK_ADA", "1", "halo", "", &v).unwrap_err().contains("TIDAK_ADA"));
}

#[test]
fn telegram_menolak_chat_id_dan_pesan_kosong_sebelum_kirim() {
    let (_d, v) = vars();
    v.set("TG", false, "123456:ABC-def_ghi").unwrap();
    assert_eq!(nodes::telegram("TG", "  ", "halo", "", &v).unwrap_err(), "chat_id kosong");
    assert_eq!(nodes::telegram("TG", "1", "   ", "", &v).unwrap_err(), "pesan kosong");
}

#[test]
fn discord_hanya_menerima_url_webhook_resmi() {
    let (_d, v) = vars();
    for isi in [
        "https://evil.example.com/api/webhooks/1/abc",
        "http://discord.com/api/webhooks/1/abc",
        "https://discord.com.evil.com/api/webhooks/1/abc",
        "https://discord.com/api/webhooks/1/abc\nX: y",
        "",
    ] {
        v.set("DC", false, isi).unwrap_or(());
        let err = nodes::discord("DC", "halo", "", &v).unwrap_err();
        assert!(err.contains("bukan URL webhook Discord") || err.contains("DC"), "{isi:?}: {err}");
    }
}

#[test]
fn discord_menolak_pesan_kosong() {
    let (_d, v) = vars();
    v.set("DC", false, "https://discord.com/api/webhooks/1/abc").unwrap();
    assert_eq!(nodes::discord("DC", "  ", "", &v).unwrap_err(), "pesan kosong");
}

fn wf(kind: NodeKind) -> Workflow {
    let mut w = Workflow::new_empty("Tes");
    w.nodes.clear();
    w.entry_node = "t".into();
    w.nodes.insert(
        "t".into(),
        Node {
            id: "t".into(),
            label: "t".into(),
            kind,
            next: None,
            position: NodePosition { x: 0.0, y: 0.0 },
            run: Default::default(),
        },
    );
    w
}

#[test]
fn validasi_telegram_discord_dan_pemicu_sistem() {
    let tg = |t: &str, c: &str| wf(NodeKind::Telegram { token_var: t.into(), chat_id: c.into(), text: "x".into() });
    assert!(tg("TG", "1").validate().is_ok());
    assert!(tg("", "1").validate().is_err());
    assert!(tg("TG", " ").validate().is_err());

    let dc = |w: &str| wf(NodeKind::Discord { webhook_var: w.into(), content: "x".into() });
    assert!(dc("DC").validate().is_ok());
    assert!(dc("").validate().is_err());

    let ev = |e, t| wf(NodeKind::TriggerSystemEvent { event: e, threshold: t });
    assert!(ev(SystemEvent::Startup, 0).validate().is_ok());
    assert!(ev(SystemEvent::BatteryLow, 20).validate().is_ok());
    assert!(ev(SystemEvent::BatteryLow, 0).validate().is_err());
    assert!(ev(SystemEvent::BatteryLow, 100).validate().is_err());
}

#[test]
fn node_ini_bisa_dibaca_dari_json() {
    let json = r#"[
      {"type":"TriggerSystemEvent","event":"battery_low"},
      {"type":"Telegram","token_var":"TG","chat_id":"1","text":"x"},
      {"type":"Discord","webhook_var":"DC","content":"x"}
    ]"#;
    let kinds: Vec<NodeKind> = serde_json::from_str(json).unwrap();
    match &kinds[0] {
        NodeKind::TriggerSystemEvent { event, threshold } => {
            assert_eq!((*event, *threshold), (SystemEvent::BatteryLow, 20));
        }
        _ => unreachable!(),
    }
}
