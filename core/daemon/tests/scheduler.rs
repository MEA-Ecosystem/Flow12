//! Test pemicu jadwal dan pantau file.

use chrono::{DateTime, Local, TimeZone};
use flow12d::executor::{execute_with, DefaultRunner};
use flow12d::model::{CatchUp, NodeKind, SystemEvent, Workflow};
use flow12d::scheduler::{Scheduler, MAX_CATCH_UP};
use flow12d::variables::VariableStore;
use std::path::Path;

fn workflow(trigger: NodeKind) -> Workflow {
    let mut wf = Workflow::new_empty("Tes");
    wf.nodes.get_mut(&wf.entry_node.clone()).unwrap().kind = trigger;
    wf
}

fn jadwal(cron_expr: &str) -> Workflow {
    workflow(NodeKind::TriggerSchedule {
        cron_expr: cron_expr.into(),
        catch_up: CatchUp::Skip,
    })
}

fn pantau(dir: &Path) -> Workflow {
    workflow(NodeKind::TriggerFileWatch {
        path: dir.display().to_string(),
        pattern: Some("*.txt".into()),
    })
}

fn jam(menit: u32, detik: u32) -> DateTime<Local> {
    Local
        .with_ymd_and_hms(2026, 1, 15, 10, menit, detik)
        .unwrap()
}

#[test]
fn jadwal_memicu_sekali_per_waktu() {
    let vars_tmp = tempfile::tempdir().unwrap();
    let vars = VariableStore::new(vars_tmp.path());
    let wfs = [jadwal("*/5 * * * *")];
    let mut s = Scheduler::default();
    assert!(s.tick(&wfs, jam(1, 0), &vars).is_empty());
    assert!(s.tick(&wfs, jam(4, 59), &vars).is_empty());
    assert_eq!(s.tick(&wfs, jam(5, 1), &vars).len(), 1);
    s.finished(wfs[0].id);
    assert!(s.tick(&wfs, jam(5, 3), &vars).is_empty());
    assert_eq!(s.tick(&wfs, jam(10, 0), &vars).len(), 1);
}

#[test]
fn workflow_yang_masih_berjalan_tidak_dimulai_lagi() {
    let vars_tmp = tempfile::tempdir().unwrap();
    let vars = VariableStore::new(vars_tmp.path());
    let wfs = [jadwal("* * * * *")];
    let mut s = Scheduler::default();
    s.tick(&wfs, jam(0, 30), &vars);
    assert_eq!(s.tick(&wfs, jam(1, 0), &vars).len(), 1);
    assert!(s.tick(&wfs, jam(2, 0), &vars).is_empty());
    s.finished(wfs[0].id);
    assert_eq!(s.tick(&wfs, jam(3, 0), &vars).len(), 1);
}

#[test]
fn nonaktif_dan_cron_rusak_tidak_memicu() {
    let vars_tmp = tempfile::tempdir().unwrap();
    let vars = VariableStore::new(vars_tmp.path());
    let mut mati = jadwal("* * * * *");
    mati.enabled = false;
    let wfs = [mati, jadwal("bukan cron")];
    let mut s = Scheduler::default();
    assert!(s.tick(&wfs, jam(0, 0), &vars).is_empty());
    assert!(s.tick(&wfs, jam(30, 0), &vars).is_empty());
}

#[test]
fn file_baru_memicu_setelah_stabil() {
    let vars_tmp = tempfile::tempdir().unwrap();
    let vars = VariableStore::new(vars_tmp.path());
    let tmp = tempfile::tempdir().unwrap();
    std::fs::write(tmp.path().join("lama.txt"), "x").unwrap();
    let wfs = [pantau(tmp.path())];
    let mut s = Scheduler::default();
    assert!(s.tick(&wfs, jam(0, 0), &vars).is_empty());

    let baru = tmp.path().join("baru.txt");
    std::fs::write(&baru, "isi").unwrap();
    std::fs::write(tmp.path().join("abaikan.jpg"), "isi").unwrap();
    assert!(s.tick(&wfs, jam(0, 2), &vars).is_empty());
    let jobs = s.tick(&wfs, jam(0, 4), &vars);
    assert_eq!(jobs.len(), 1);
    assert_eq!(jobs[0].input, baru.display().to_string());

    let runner = DefaultRunner::new(VariableStore::new(vars_tmp.path()));
    let run = execute_with(&jobs[0].workflow, &runner, &jobs[0].input).unwrap();
    assert_eq!(run.steps[0].output, jobs[0].input);
}

#[test]
fn file_dihapus_memicu_dan_tulisan_workflow_sendiri_tidak() {
    let vars_tmp = tempfile::tempdir().unwrap();
    let vars = VariableStore::new(vars_tmp.path());
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("a.txt");
    std::fs::write(&file, "x").unwrap();
    let wfs = [pantau(tmp.path())];
    let mut s = Scheduler::default();
    s.tick(&wfs, jam(0, 0), &vars);

    std::fs::remove_file(&file).unwrap();
    s.tick(&wfs, jam(0, 2), &vars);
    assert_eq!(s.tick(&wfs, jam(0, 4), &vars).len(), 1);

    std::fs::write(tmp.path().join("hasil.txt"), "dari workflow").unwrap();
    s.finished(wfs[0].id);
    for detik in [6, 8, 10] {
        assert!(s.tick(&wfs, jam(0, detik), &vars).is_empty());
    }
}

#[test]
fn pratinjau_jadwal_berikutnya() {
    let waktu = flow12d::scheduler::next_runs("*/15 * * * *", jam(1, 0), 3).unwrap();
    assert_eq!(waktu, vec![jam(15, 0), jam(30, 0), jam(45, 0)]);
    assert!(flow12d::scheduler::next_runs("09 1-5", jam(1, 0), 3).is_err());
}

#[test]
fn startup_memicu_sekali_per_daemon() {
    let wf = workflow(NodeKind::TriggerSystemEvent { event: SystemEvent::Startup, threshold: 20 });
    let dir = tempfile::tempdir().unwrap();
    let vars = VariableStore::new(dir.path());
    let mut scheduler = Scheduler::default();
    let jobs = scheduler.tick(std::slice::from_ref(&wf), jam(0, 0), &vars);
    assert_eq!(jobs.len(), 1);
    scheduler.finished(wf.id);
    // Tick berikutnya (juga setelah workflow diubah) tidak memicu lagi.
    assert!(scheduler.tick(std::slice::from_ref(&wf), jam(1, 0), &vars).is_empty());
    let mut diubah = wf.clone();
    diubah.name = "Nama lain".into();
    assert!(scheduler.tick(std::slice::from_ref(&diubah), jam(2, 0), &vars).is_empty());
}

fn susulan(catch_up: CatchUp) -> Workflow {
    workflow(NodeKind::TriggerSchedule {
        cron_expr: "0 * * * *".into(),
        catch_up,
    })
}

fn pukul(jam: u32, menit: u32) -> DateTime<Local> {
    Local.with_ymd_and_hms(2026, 1, 15, jam, menit, 0).unwrap()
}

/// Daemon mati setelah pukul 03.00, menyala lagi pukul `nyala`; kembalikan
/// jumlah eksekusi susulan.
fn hidup_lagi(catch_up: CatchUp, nyala: DateTime<Local>) -> usize {
    let tmp = tempfile::tempdir().unwrap();
    let vars = VariableStore::new(tmp.path());
    let wfs = [susulan(catch_up)];
    let mut lama = Scheduler::default();
    assert!(lama.tick(&wfs, pukul(3, 0), &vars).is_empty());
    let marks = lama.take_changed_marks().unwrap().clone();

    let mut baru = Scheduler::with_marks(marks);
    let mut jumlah = 0;
    for detik in 0..30 {
        let now = nyala + chrono::Duration::seconds(detik * 2);
        for _ in baru.tick(&wfs, now, &vars) {
            jumlah += 1;
            baru.finished(wfs[0].id);
        }
    }
    jumlah
}

#[test]
fn susulan_mengikuti_pilihan_workflow() {
    // Terlewat: 04.00, 05.00, 06.00.
    assert_eq!(hidup_lagi(CatchUp::Skip, pukul(6, 30)), 0);
    assert_eq!(hidup_lagi(CatchUp::Once, pukul(6, 30)), 1);
    assert_eq!(hidup_lagi(CatchUp::All, pukul(6, 30)), 3);
}

#[test]
fn susulan_semua_dibatasi() {
    assert_eq!(hidup_lagi(CatchUp::All, pukul(23, 30)), MAX_CATCH_UP);
}

#[test]
fn bangun_dari_tidur_juga_mengikuti_pilihan() {
    let tmp = tempfile::tempdir().unwrap();
    let vars = VariableStore::new(tmp.path());
    for (catch_up, harapan) in [(CatchUp::Skip, 0), (CatchUp::Once, 1)] {
        let wfs = [susulan(catch_up)];
        let mut s = Scheduler::default();
        s.tick(&wfs, pukul(3, 0), &vars);
        assert_eq!(s.tick(&wfs, pukul(7, 30), &vars).len(), harapan);
        assert_eq!(s.take_missed().len(), harapan);
    }
}
