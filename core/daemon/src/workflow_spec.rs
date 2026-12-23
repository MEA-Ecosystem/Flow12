//! Bentuk workflow yang mudah dibaca dan ditulis AI lewat MCP.
//!
//! File workflow asli memakai UUID untuk tiap node dan menyimpan posisi di
//! kanvas; keduanya hanya menyulitkan AI. Di sini node diacu lewat `key` teks
//! pendek (`n1`, `n2`, ...), sambungan ditulis dengan key itu, dan posisi
//! dibuat otomatis. [`to_spec`] dan [`from_spec`] saling kebalikan, jadi hasil
//! `get_workflow` bisa diubah lalu dikirim kembali lewat `update_workflow`.

use crate::model::{Node, NodeKind, NodePosition, RunOptions, Workflow};
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet, VecDeque};
use uuid::Uuid;

const MAX_NODES: usize = 60;
const MAX_NAME: usize = 100;
const MAX_LABEL: usize = 80;
/// Field (di tingkat node, setelah `kind` diratakan) yang berisi satu ID node,
/// di jenis node mana pun.
const SINGLE_LINKS: [&str; 5] = ["next", "on_true", "on_false", "default", "on_error"];

/// `body` hanya sambungan ke node lain di `ForEach` (jalur isi perulangan).
/// Di `HttpRequest`, `body` adalah teks isi permintaan, jadi tidak boleh
/// diperlakukan sebagai acuan node.
const FOREACH_BODY_LINK: &str = "body";

/// Mengganti setiap acuan node di `fields` lewat `f` (ID ke key, atau sebaliknya).
fn map_links(fields: &mut Map<String, Value>, f: &mut dyn FnMut(&str) -> Result<String, String>) -> Result<(), String> {
    let is_foreach = matches!(fields.get("type").and_then(Value::as_str), Some("ForEach" | "TryCatch" | "While"));
    let names = SINGLE_LINKS.into_iter().chain(is_foreach.then_some(FOREACH_BODY_LINK));
    for name in names {
        if let Some(Value::String(target)) = fields.get(name) {
            let mapped = f(target)?;
            fields.insert(name.into(), Value::String(mapped));
        }
    }
    if let Some(Value::Array(branches)) = fields.get_mut("branches") {
        for branch in branches {
            let Value::String(target) = branch else { return Err("'branches' harus berisi key node".into()) };
            *branch = Value::String(f(target)?);
        }
    }
    if let Some(Value::Array(cases)) = fields.get_mut("cases") {
        for case in cases {
            if let Some(Value::String(target)) = case.get("next") {
                let mapped = f(target)?;
                case["next"] = Value::String(mapped);
            }
        }
    }
    Ok(())
}

/// Urutan node dari titik awal (lebar dulu), node yang tak terjangkau di belakang, beserta kedalamannya.
fn layers(workflow: &Workflow) -> Vec<(String, usize)> {
    let mut order = Vec::new();
    let mut seen = HashSet::new();
    let mut queue = VecDeque::from([(workflow.entry_node.clone(), 0usize)]);
    while let Some((id, depth)) = queue.pop_front() {
        if !seen.insert(id.clone()) {
            continue;
        }
        let Some(node) = workflow.nodes.get(&id) else { continue };
        order.push((id, depth));
        queue.extend(node.referenced_next_ids().into_iter().map(|next| (next, depth + 1)));
    }
    let depth = order.iter().map(|(_, d)| d + 1).max().unwrap_or(0);
    let mut rest: Vec<_> = workflow.nodes.values().filter(|n| !seen.contains(&n.id)).collect();
    rest.sort_by(|a, b| a.label.cmp(&b.label).then(a.id.cmp(&b.id)));
    order.extend(rest.into_iter().map(|n| (n.id.clone(), depth)));
    order
}

pub fn to_spec(workflow: &Workflow) -> Value {
    let order = layers(workflow);
    let keys: HashMap<&str, String> =
        order.iter().enumerate().map(|(i, (id, _))| (id.as_str(), format!("n{}", i + 1))).collect();
    let to_key = |id: &str| keys.get(id).cloned().ok_or_else(|| format!("acuan ke node yang tidak ada: {id}"));

    let nodes: Vec<Value> = order
        .iter()
        .filter_map(|(id, _)| workflow.nodes.get(id))
        .map(|node| {
            let mut flat = Map::new();
            flat.insert("key".into(), json!(keys[node.id.as_str()]));
            flat.insert("label".into(), json!(node.label));
            if let Ok(Value::Object(kind)) = serde_json::to_value(&node.kind) {
                flat.extend(kind);
            }
            if let Some(next) = &node.next {
                flat.insert("next".into(), json!(next));
            }
            if node.run.retries > 0 {
                flat.insert("retries".into(), json!(node.run.retries));
            }
            if let Some(secs) = node.run.timeout_secs {
                flat.insert("timeout_secs".into(), json!(secs));
            }
            // Acuan yang menggantung (file rusak) dibiarkan apa adanya daripada menggagalkan pembacaan.
            let _ = map_links(&mut flat, &mut |id| Ok(to_key(id).unwrap_or_else(|_| id.to_string())));
            flat.retain(|_, v| !v.is_null());
            Value::Object(flat)
        })
        .collect();

    json!({
        "id": workflow.id,
        "name": workflow.name,
        "enabled": workflow.enabled,
        "pending_review": workflow.pending_review,
        "entry": keys.get(workflow.entry_node.as_str()),
        "nodes": nodes,
    })
}

/// `catch_up: "skip"` adalah bawaan sehingga tidak ikut ditulis ulang.
fn is_default_catch_up(back: &serde_json::Map<String, Value>, field: &str) -> bool {
    field == "catch_up" && back.get("type").and_then(Value::as_str) == Some("TriggerSchedule")
}

fn is_trigger(kind: &NodeKind) -> bool {
    matches!(kind, NodeKind::TriggerManual | NodeKind::TriggerSchedule { .. } | NodeKind::TriggerFileWatch { .. } | NodeKind::TriggerWebhook { .. } | NodeKind::TriggerSystemEvent { .. })
}

/// Membangun workflow dari bentuk sederhana. `base`: workflow yang diganti isinya
/// (ID, waktu dibuat, dan nama lama dipertahankan). Mengembalikan juga peringatan
/// (mis. field yang tidak dikenal dan diabaikan). Hasilnya belum disimpan dan
/// belum diberi tanda menunggu persetujuan; itu urusan `WorkflowStore::save_for_ai`.
pub fn from_spec(spec: &Value, base: Option<&Workflow>) -> Result<(Workflow, Vec<String>), String> {
    let name = match spec["name"].as_str().map(str::trim).filter(|n| !n.is_empty()) {
        Some(name) if name.chars().count() <= MAX_NAME => Some(name.to_string()),
        Some(_) => return Err(format!("'name' maksimal {MAX_NAME} karakter")),
        None if base.is_some() => None,
        None => return Err("'name' wajib diisi".into()),
    };
    let list = spec["nodes"].as_array().ok_or("'nodes' harus berupa daftar node")?;
    if list.is_empty() || list.len() > MAX_NODES {
        return Err(format!("jumlah node harus 1 sampai {MAX_NODES}"));
    }

    // Key -> ID baru.
    let mut ids: HashMap<String, String> = HashMap::new();
    for (i, node) in list.iter().enumerate() {
        let key = node["key"].as_str().map(str::trim).filter(|k| !k.is_empty() && k.len() <= 40);
        let key = key.ok_or_else(|| format!("node ke-{} tidak punya 'key' (teks pendek, unik)", i + 1))?;
        if ids.insert(key.to_string(), Uuid::new_v4().to_string()).is_some() {
            return Err(format!("key '{key}' dipakai lebih dari satu node"));
        }
    }

    let mut warnings = Vec::new();
    let mut nodes: HashMap<String, Node> = HashMap::new();
    for node in list {
        let key = node["key"].as_str().unwrap_or_default().trim().to_string();
        let mut flat = node.as_object().cloned().ok_or_else(|| format!("node '{key}' harus berupa objek"))?;
        map_links(&mut flat, &mut |target| {
            ids.get(target)
                .cloned()
                .ok_or_else(|| format!("node '{key}' menyambung ke '{target}' yang tidak ada"))
        })?;

        let label = flat.remove("label").and_then(|v| v.as_str().map(|s| s.trim().to_string())).filter(|s| !s.is_empty());
        let label = label.unwrap_or_else(|| key.clone());
        if label.chars().count() > MAX_LABEL {
            return Err(format!("label node '{key}' maksimal {MAX_LABEL} karakter"));
        }
        let next = match flat.remove("next") {
            Some(Value::String(id)) => Some(id),
            _ => None,
        };
        let retries = match flat.remove("retries") {
            None | Some(Value::Null) => 0,
            Some(v) => v.as_u64().filter(|n| *n <= 10).ok_or_else(|| format!("'retries' node '{key}' harus 0 sampai 10"))? as u8,
        };
        let timeout_secs = match flat.remove("timeout_secs") {
            None | Some(Value::Null) => None,
            Some(v) => Some(v.as_u64().ok_or_else(|| format!("'timeout_secs' node '{key}' harus angka detik"))?),
        };
        flat.remove("key");
        if flat.get("type").and_then(Value::as_str).is_none() {
            return Err(format!("node '{key}' tidak punya 'type'"));
        }

        let input_fields: Vec<String> = flat.keys().cloned().collect();
        let kind: NodeKind = serde_json::from_value(Value::Object(flat))
            .map_err(|e| format!("node '{key}' tidak valid: {e} (lihat get_node_help untuk isian jenis node ini)"))?;
        if let Ok(Value::Object(back)) = serde_json::to_value(&kind) {
            for field in input_fields.iter().filter(|f| !back.contains_key(*f) && *f != "language" && !is_default_catch_up(&back, f)) {
                warnings.push(format!("node '{key}': isian '{field}' tidak dikenal untuk jenis ini dan diabaikan"));
            }
        }

        let id = ids[&key].clone();
        nodes.insert(
            id.clone(),
            Node { id, label, kind, next, position: NodePosition { x: 0.0, y: 0.0 }, run: RunOptions { timeout_secs, retries } },
        );
    }

    let entry_key = spec["entry"].as_str().or_else(|| list[0]["key"].as_str()).unwrap_or_default();
    let entry = ids.get(entry_key).cloned().ok_or_else(|| format!("'entry' menunjuk key '{entry_key}' yang tidak ada"))?;
    if !is_trigger(&nodes[&entry].kind) {
        return Err("node awal (entry) harus trigger: TriggerManual, TriggerSchedule, TriggerFileWatch, TriggerWebhook, atau TriggerSystemEvent".into());
    }
    if nodes.values().filter(|n| is_trigger(&n.kind)).count() != 1 {
        return Err("workflow harus punya tepat satu node trigger".into());
    }

    let mut workflow = match base {
        Some(base) => base.clone(),
        None => Workflow::new_empty("sementara"),
    };
    if let Some(name) = name {
        workflow.name = name;
    }
    workflow.nodes = nodes;
    workflow.entry_node = entry;
    workflow.validate().map_err(|e| e.to_string())?;

    // Tata letak otomatis: satu kolom per kedalaman.
    let mut rows: HashMap<usize, f64> = HashMap::new();
    for (id, depth) in layers(&workflow) {
        let row = rows.entry(depth).or_insert(0.0);
        if let Some(node) = workflow.nodes.get_mut(&id) {
            node.position = NodePosition { x: 60.0 + depth as f64 * 280.0, y: 80.0 + *row * 150.0 };
        }
        *row += 1.0;
    }
    Ok((workflow, warnings))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Value {
        json!({
            "name": "Bersih-bersih",
            "nodes": [
                { "key": "t", "label": "Mulai", "type": "TriggerManual", "next": "c" },
                { "key": "c", "label": "Cek", "type": "Condition", "expression": "prev.length > 0", "on_true": "s", "on_false": "d" },
                { "key": "s", "label": "Hapus", "type": "RunShellCommand", "command": "rm", "args": ["-v", "{{prev.output}}"], "retries": 2, "timeout_secs": 30 },
                { "key": "d", "label": "Tunggu", "type": "Delay", "seconds": 5 }
            ]
        })
    }

    #[test]
    fn sub_workflow_dibaca_dan_ditulis_dengan_workflow_id_apa_adanya() {
        let anak = Uuid::new_v4();
        let spec = json!({
            "name": "Induk",
            "nodes": [
                { "key": "t", "type": "TriggerManual", "next": "s" },
                { "key": "s", "label": "Bersihkan", "type": "SubWorkflow", "workflow_id": anak.to_string() }
            ]
        });
        let (workflow, warnings) = from_spec(&spec, None).unwrap();
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(workflow.sub_workflow_ids(), vec![anak]);

        // `workflow_id` adalah ID workflow lain, bukan key node: tidak boleh ikut diganti.
        let back = to_spec(&workflow);
        let sub = back["nodes"].as_array().unwrap().iter().find(|n| n["type"] == "SubWorkflow").unwrap();
        assert_eq!(sub["workflow_id"], anak.to_string());
    }

    #[test]
    fn sub_workflow_dengan_id_ngawur_ditolak_dengan_pesan_jelas() {
        let spec = json!({
            "name": "Induk",
            "nodes": [
                { "key": "t", "type": "TriggerManual", "next": "s" },
                { "key": "s", "type": "SubWorkflow", "workflow_id": "bukan-uuid" }
            ]
        });
        let err = from_spec(&spec, None).unwrap_err();
        assert!(err.contains("node 's' tidak valid"), "{err}");
    }

    #[test]
    fn spec_menjadi_workflow_valid_dengan_posisi_otomatis_dan_kembali_lagi() {
        let (workflow, warnings) = from_spec(&sample(), None).unwrap();
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!((workflow.name.as_str(), workflow.nodes.len()), ("Bersih-bersih", 4));
        let cek = workflow.nodes.values().find(|n| n.label == "Cek").unwrap();
        assert!(matches!(&cek.kind, NodeKind::Condition { on_true: Some(_), on_false: Some(_), .. }));
        let hapus = workflow.nodes.values().find(|n| n.label == "Hapus").unwrap();
        assert_eq!((hapus.run.retries, hapus.run.timeout_secs), (2, Some(30)));
        let xs: HashSet<i64> = workflow.nodes.values().map(|n| n.position.x as i64).collect();
        assert!(xs.len() >= 3, "tiap kedalaman punya kolom sendiri");

        // Bolak-balik: bentuk sederhana dari hasilnya bisa dikirim lagi tanpa perubahan arti.
        let spec = to_spec(&workflow);
        assert_eq!(spec["entry"], "n1");
        assert_eq!(spec["nodes"][0]["type"], "TriggerManual");
        assert_eq!(spec["nodes"][0]["next"], "n2");
        let (again, warnings) = from_spec(&spec, Some(&workflow)).unwrap();
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!((again.id, again.nodes.len()), (workflow.id, 4));
        assert_eq!(to_spec(&again)["nodes"], spec["nodes"]);
    }

    #[test]
    fn kesalahan_umum_dijelaskan() {
        let broken = |f: &dyn Fn(&mut Value)| {
            let mut spec = sample();
            f(&mut spec);
            from_spec(&spec, None).err().unwrap()
        };
        assert!(broken(&|s| s["nodes"][0]["next"] = json!("x")).contains("menyambung ke 'x' yang tidak ada"));
        assert!(broken(&|s| s["nodes"][1]["key"] = json!("t")).contains("lebih dari satu"));
        assert!(broken(&|s| { s["nodes"][2].as_object_mut().unwrap().remove("command"); }).contains("node 's' tidak valid"));
        assert!(broken(&|s| s["nodes"][3]["type"] = json!("TidakAda")).contains("node 'd' tidak valid"));
        assert!(broken(&|s| s["entry"] = json!("s")).contains("harus trigger"));
        assert!(broken(&|s| s["nodes"][3] = json!({"key":"d","type":"TriggerManual"})).contains("tepat satu node trigger"));
        assert!(broken(&|s| s["nodes"][2]["next"] = json!("t")).contains("alur berputar"));
        assert!(broken(&|s| s["nodes"][2]["retries"] = json!(99)).contains("0 sampai 10"));
        assert!(broken(&|s| { s.as_object_mut().unwrap().remove("name"); }).contains("'name' wajib"));
        assert!(from_spec(&json!({"name":"x","nodes":[]}), None).is_err());
    }

    #[test]
    fn alur_berputar_ditolak_dan_isian_tak_dikenal_jadi_peringatan() {
        let mut spec = sample();
        spec["nodes"][3]["next"] = json!("c");
        assert!(from_spec(&spec, None).is_err(), "Delay -> Condition -> Delay berputar");

        let mut spec = sample();
        spec["nodes"][2]["perintah"] = json!("salah ketik");
        let (_, warnings) = from_spec(&spec, None).unwrap();
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].contains("'perintah'"));
    }

    #[test]
    fn switch_dan_paralel_acuannya_ikut_diterjemahkan() {
        let spec = json!({
            "name": "Cabang",
            "nodes": [
                { "key": "t", "type": "TriggerManual", "next": "sw" },
                { "key": "sw", "type": "Switch", "expression": "prev", "cases": [{"value": "a", "next": "x"}], "default": "y" },
                { "key": "x", "type": "Delay", "seconds": 1 },
                { "key": "y", "type": "Parallel", "branches": ["p1", "p2"] },
                { "key": "p1", "type": "Delay", "seconds": 1 },
                { "key": "p2", "type": "Delay", "seconds": 2 }
            ]
        });
        let (workflow, warnings) = from_spec(&spec, None).unwrap();
        assert!(warnings.is_empty(), "{warnings:?}");
        let out = to_spec(&workflow);
        let nodes = out["nodes"].as_array().unwrap();
        let sw = nodes.iter().find(|n| n["type"] == "Switch").unwrap();
        assert!(sw["cases"][0]["next"].as_str().unwrap().starts_with('n'));
        assert!(sw["default"].as_str().unwrap().starts_with('n'));
        let par = nodes.iter().find(|n| n["type"] == "Parallel").unwrap();
        assert_eq!(par["branches"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn body_httprequest_adalah_teks_bukan_acuan_node() {
        let spec = json!({
            "name": "Kirim pesan",
            "nodes": [
                { "key": "t", "type": "TriggerManual", "next": "h" },
                {
                    "key": "h", "type": "HttpRequest", "method": "POST",
                    "url": "https://contoh.com/x",
                    "headers": { "Content-Type": "application/json" },
                    "body": "{\"chat_id\": \"1\", \"text\": \"halo {{prev.output}}\"}"
                }
            ]
        });
        let (workflow, warnings) = from_spec(&spec, None).unwrap();
        assert!(warnings.is_empty(), "{warnings:?}");

        // Bolak-balik: isi `body` tidak boleh berubah.
        let out = to_spec(&workflow);
        let http = out["nodes"].as_array().unwrap().iter().find(|n| n["type"] == "HttpRequest").unwrap();
        assert_eq!(http["body"], spec["nodes"][1]["body"]);
        let (again, warnings) = from_spec(&out, Some(&workflow)).unwrap();
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(to_spec(&again)["nodes"], out["nodes"]);
    }

    #[test]
    fn body_httprequest_yang_mirip_key_node_tidak_diterjemahkan() {
        // Teks body yang kebetulan sama dengan key node tidak boleh diganti jadi ID/key lain.
        let spec = json!({
            "name": "Mirip key",
            "nodes": [
                { "key": "t", "type": "TriggerManual", "next": "h" },
                { "key": "h", "type": "HttpRequest", "method": "POST", "url": "https://contoh.com/x", "body": "t" }
            ]
        });
        let (workflow, _) = from_spec(&spec, None).unwrap();
        let out = to_spec(&workflow);
        let http = out["nodes"].as_array().unwrap().iter().find(|n| n["type"] == "HttpRequest").unwrap();
        assert_eq!(http["body"], "t");
    }

    #[test]
    fn body_foreach_tetap_sambungan_node() {
        let spec = json!({
            "name": "Ulang",
            "nodes": [
                { "key": "t", "type": "TriggerManual", "next": "f" },
                { "key": "f", "type": "ForEach", "body": "isi" },
                { "key": "isi", "type": "Delay", "seconds": 1 }
            ]
        });
        let (workflow, warnings) = from_spec(&spec, None).unwrap();
        assert!(warnings.is_empty(), "{warnings:?}");
        let out = to_spec(&workflow);
        let nodes = out["nodes"].as_array().unwrap();
        let each = nodes.iter().find(|n| n["type"] == "ForEach").unwrap();
        let isi = each["body"].as_str().unwrap();
        assert!(isi.starts_with('n'), "body ForEach harus jadi key node: {isi}");
        assert!(nodes.iter().any(|n| n["key"] == isi && n["type"] == "Delay"));

        // Acuan ke node yang tidak ada tetap ditolak.
        let mut rusak = spec.clone();
        rusak["nodes"][1]["body"] = json!("tidak-ada");
        assert!(from_spec(&rusak, None).unwrap_err().contains("menyambung ke 'tidak-ada' yang tidak ada"));
    }
}
