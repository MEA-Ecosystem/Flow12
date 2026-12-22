//! Menentukan workflow mana yang harus jalan: jadwal cron dan pantau file.
//!
//! Modul ini tidak menjalankan apa pun dan tidak membaca jam sendiri, supaya
//! bisa dites. Loop daemon memanggil [`Scheduler::tick`] berkala, menjalankan
//! [`Job`] yang dikembalikan, lalu melapor lewat [`Scheduler::finished`].

use crate::model::{CatchUp, NodeKind, SystemEvent, Workflow};
use crate::nodes;
use crate::variables::VariableStore;
use chrono::{DateTime, Duration, Local};
use croner::Cron;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::str::FromStr;
use std::time::SystemTime;
use uuid::Uuid;

/// Satu eksekusi yang harus dimulai.
pub struct Job {
    pub workflow: Workflow,
    /// Input node trigger: kosong untuk jadwal, daftar path yang berubah
    /// (satu per baris) untuk pantau file.
    pub input: String,
}

/// Batas jumlah jadwal terlewat yang disusulkan pada mode "jalankan semua".
pub const MAX_CATCH_UP: usize = 10;
/// Jadwal yang lebih lama dari ini tidak disusulkan.
const LOOKBACK_DAYS: i64 = 32;
/// Jeda antar `tick` lebih dari ini berarti komputer sempat tidur.
const SLEEP_GAP_SECS: i64 = 90;
/// Jadwal yang baru saja lewat saat daemon menyala masih dianggap tepat waktu.
const GRACE_SECS: i64 = 60;

/// Titik terakhir sebuah jadwal sudah ditangani. Disimpan ke disk oleh daemon.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Mark {
    pub cron: String,
    pub at: DateTime<Local>,
}

pub type Marks = BTreeMap<Uuid, Mark>;

/// Ringkasan jadwal terlewat yang akan disusulkan, untuk notifikasi.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Missed {
    pub name: String,
    pub missed: usize,
    pub runs: usize,
}

type Snapshot = BTreeMap<String, (Option<SystemTime>, u64)>;

#[derive(Default)]
struct State {
    /// Konfigurasi trigger; kalau diubah user, state dimulai dari nol.
    config: String,
    /// `awake_since` saat jadwal terlewat terakhir dilaporkan.
    reported: Option<DateTime<Local>>,
    seen: Option<Snapshot>,
    pending: Option<Snapshot>,
    warned: bool,
    /// TriggerSystemEvent baterai: sudah rendah (tidak memicu lagi sampai pulih).
    low: bool,
    battery_checked: Option<DateTime<Local>>,
}

#[derive(Default)]
pub struct Scheduler {
    states: HashMap<Uuid, State>,
    running: HashSet<Uuid>,
    /// Workflow Startup yang sudah jalan sejak daemon ini dimulai.
    startup_fired: HashSet<Uuid>,
    marks: Marks,
    marks_changed: bool,
    last_tick: Option<DateTime<Local>>,
    /// Sejak kapan daemon mengamati jam tanpa terputus (mati atau tidur).
    awake_since: Option<DateTime<Local>>,
    missed: Vec<Missed>,
}

impl Scheduler {
    /// Scheduler dengan catatan jadwal dari sesi sebelumnya.
    pub fn with_marks(marks: Marks) -> Self {
        Self {
            marks,
            ..Self::default()
        }
    }

    /// Catatan jadwal kalau berubah sejak pemanggilan terakhir.
    pub fn take_changed_marks(&mut self) -> Option<&Marks> {
        std::mem::take(&mut self.marks_changed).then_some(&self.marks)
    }

    pub fn take_missed(&mut self) -> Vec<Missed> {
        std::mem::take(&mut self.missed)
    }

    /// Workflow yang masih berjalan tidak dimulai lagi.
    ///
    /// `vars` dipakai untuk mengisi `{{var.NAMA}}` di path/pola trigger
    /// File Watch — berguna kalau banyak workflow memantau folder dasar
    /// yang sama lewat satu variable (mis. `{{var.BASE_FOLDER}}/masuk`)
    /// alih-alih mengetik ulang path itu di tiap workflow. Trigger gagal
    /// (dilaporkan lewat `warn_once`, bukan panik) kalau nama variable
    /// yang dipakai salah ketik atau tidak terdaftar.
    pub fn tick(&mut self, workflows: &[Workflow], now: DateTime<Local>, vars: &VariableStore) -> Vec<Job> {
        let mut jobs = Vec::new();
        let aktif: HashSet<Uuid> = workflows.iter().filter(|w| w.enabled).map(|w| w.id).collect();
        self.states.retain(|id, _| aktif.contains(id));
        let before = self.marks.len();
        self.marks.retain(|id, _| aktif.contains(id));
        self.marks_changed |= before != self.marks.len();

        let slept = self
            .last_tick
            .is_none_or(|last| (now - last).num_seconds() > SLEEP_GAP_SECS);
        if slept {
            self.awake_since = Some(now);
        }
        self.last_tick = Some(now);
        let awake_since = self.awake_since.unwrap_or(now);

        for workflow in workflows.iter().filter(|w| w.enabled) {
            let Some(entry) = workflow.nodes.get(&workflow.entry_node) else {
                continue;
            };
            let config = serde_json::to_string(&entry.kind).unwrap_or_default();
            let state = self.states.entry(workflow.id).or_default();
            if state.config != config {
                *state = State {
                    config,
                    ..State::default()
                };
            }
            if self.running.contains(&workflow.id) {
                continue;
            }

            let input = match &entry.kind {
                NodeKind::TriggerSchedule { cron_expr, catch_up } => {
                    let cron = match Cron::from_str(cron_expr) {
                        Ok(cron) => cron,
                        Err(e) => {
                            warn_once(state, format!("ekspresi cron '{cron_expr}' tidak valid: {e}"));
                            continue;
                        }
                    };
                    let mark = self.marks.entry(workflow.id).or_insert_with(|| {
                        self.marks_changed = true;
                        Mark { cron: cron_expr.clone(), at: now }
                    });
                    if mark.cron != *cron_expr {
                        *mark = Mark { cron: cron_expr.clone(), at: now };
                        self.marks_changed = true;
                    }
                    let due = check_schedule(&cron, *catch_up, mark, now, awake_since);
                    self.marks_changed |= due.changed;
                    if due.missed > 0 && state.reported != Some(awake_since) {
                        state.reported = Some(awake_since);
                        self.missed.push(Missed {
                            name: workflow.name.clone(),
                            missed: due.missed,
                            runs: if *catch_up == CatchUp::All { due.missed.min(MAX_CATCH_UP) } else { 1 },
                        });
                    }
                    due.run.then(String::new)
                }
                NodeKind::TriggerFileWatch { path, pattern } => {
                    check_files(state, path, pattern.as_deref(), vars)
                }
                NodeKind::TriggerWebhook { path, .. } => crate::webhook::take(path),
                NodeKind::TriggerSystemEvent { event, threshold } => match event {
                    SystemEvent::Startup => self.startup_fired.insert(workflow.id).then(String::new),
                    SystemEvent::BatteryLow => check_battery(state, *threshold, now),
                },
                _ => None,
            };
            if let Some(input) = input {
                self.running.insert(workflow.id);
                jobs.push(Job {
                    workflow: workflow.clone(),
                    input,
                });
            }
        }
        jobs
    }

    /// Menandai eksekusi selesai. Isi folder dipotret ulang, sehingga file
    /// yang ditulis workflow sendiri tidak memicunya lagi tanpa henti.
    pub fn finished(&mut self, id: Uuid) {
        self.running.remove(&id);
        if let Some(state) = self.states.get_mut(&id) {
            state.seen = None;
            state.pending = None;
        }
    }
}

/// Beberapa waktu jalan berikutnya dari sebuah ekspresi cron, atau pesan
/// kesalahan kalau ekspresinya tidak valid. Dipakai UI untuk pratinjau.
pub fn next_runs(expr: &str, from: DateTime<Local>, count: usize) -> Result<Vec<DateTime<Local>>, String> {
    let cron = Cron::from_str(expr).map_err(|e| e.to_string())?;
    Ok(cron.iter_after(from).take(count).collect())
}

/// Baterai dicek paling sering tiap 30 detik. Memicu sekali saat turun ke
/// `threshold` atau lebih rendah tanpa listrik, lalu menunggu sampai pulih.
fn check_battery(state: &mut State, threshold: u8, now: DateTime<Local>) -> Option<String> {
    if state.battery_checked.is_some_and(|t| (now - t).num_seconds() < 30) {
        return None;
    }
    state.battery_checked = Some(now);
    let reading = crate::system::battery();
    if reading.is_none() {
        warn_once(state, "perangkat ini tidak punya baterai yang bisa dibaca".to_string());
    }
    battery_transition(state, reading, threshold)
}

fn battery_transition(state: &mut State, reading: Option<(u8, bool)>, threshold: u8) -> Option<String> {
    let (percent, plugged) = reading?;
    if plugged || percent > threshold {
        state.low = false;
        return None;
    }
    if state.low {
        return None;
    }
    state.low = true;
    Some(percent.to_string())
}

struct Due {
    run: bool,
    changed: bool,
    /// Jadwal terlewat yang akan disusulkan (0 kalau dilewati).
    missed: usize,
}

/// Memutuskan apakah jadwal perlu jalan, dan memajukan `mark`.
///
/// "Terlewat" = waktunya jatuh saat daemon tidak mengamati (mati atau tidur).
/// Jadwal yang jatuh selagi daemon hidup, termasuk saat workflow masih
/// berjalan, digabung menjadi satu eksekusi.
fn check_schedule(
    cron: &Cron,
    catch_up: CatchUp,
    mark: &mut Mark,
    now: DateTime<Local>,
    awake_since: DateTime<Local>,
) -> Due {
    let mut due = Due { run: false, changed: false, missed: 0 };
    let cutoff = awake_since - Duration::seconds(GRACE_SECS);

    if mark.at < cutoff {
        let start = mark.at.max(cutoff - Duration::days(LOOKBACK_DAYS));
        let mut total = 0;
        // Satu lebih banyak dari batas: elemen tertua jadi titik mulai.
        let mut latest = VecDeque::with_capacity(MAX_CATCH_UP + 2);
        if catch_up != CatchUp::Skip {
            for time in cron.iter_after(start).take_while(|t| *t <= cutoff) {
                total += 1;
                latest.push_back(time);
                if latest.len() > MAX_CATCH_UP + 1 {
                    latest.pop_front();
                }
            }
        }
        due.changed = true;
        if total == 0 {
            mark.at = cutoff;
        } else {
            due.run = true;
            due.missed = total;
            if catch_up == CatchUp::All {
                if latest.len() > MAX_CATCH_UP {
                    latest.pop_front();
                }
                // Maju satu jadwal per eksekusi, jadi sisanya tetap tersimpan.
                mark.at = latest[0];
            } else {
                mark.at = cutoff;
            }
            return due;
        }
    }

    if cron.iter_after(mark.at).next().is_some_and(|t| t <= now) {
        mark.at = now;
        due.run = true;
        due.changed = true;
    }
    due
}

/// Baru memicu setelah isi folder sama pada dua `tick` berturut-turut,
/// supaya file yang masih disalin tidak diproses setengah jadi.
fn check_files(state: &mut State, path: &str, pattern: Option<&str>, vars: &VariableStore) -> Option<String> {
    let current = match snapshot(path, pattern, vars) {
        Ok(current) => current,
        Err(e) => {
            warn_once(state, vars.redact(&e));
            return None;
        }
    };
    state.warned = false;

    let Some(seen) = &state.seen else {
        state.seen = Some(current);
        return None;
    };
    if *seen == current {
        state.pending = None;
        return None;
    }
    if state.pending.as_ref() != Some(&current) {
        state.pending = Some(current);
        return None;
    }

    let changed: BTreeSet<&String> = seen
        .keys()
        .chain(current.keys())
        .filter(|file| seen.get(*file) != current.get(*file))
        .collect();
    let input = changed.into_iter().cloned().collect::<Vec<_>>().join("\n");
    state.seen = Some(current);
    state.pending = None;
    Some(input)
}

fn snapshot(path: &str, pattern: Option<&str>, vars: &VariableStore) -> Result<Snapshot, String> {
    Ok(nodes::list_files(path, pattern, "", vars)?
        .lines()
        .filter_map(|file| {
            let meta = std::fs::metadata(file).ok()?;
            Some((file.to_string(), (meta.modified().ok(), meta.len())))
        })
        .collect())
}

fn warn_once(state: &mut State, message: String) {
    if !state.warned {
        eprintln!("peringatan: {message}");
        state.warned = true;
    }
}

#[cfg(test)]
mod battery_tests {
    use super::*;

    #[test]
    fn baterai_memicu_sekali_sampai_pulih() {
        let mut state = State::default();
        assert_eq!(battery_transition(&mut state, Some((50, false)), 20), None);
        assert_eq!(battery_transition(&mut state, Some((19, false)), 20).as_deref(), Some("19"));
        assert_eq!(battery_transition(&mut state, Some((15, false)), 20), None);
        // Dicas: reset, lalu turun lagi boleh memicu lagi.
        assert_eq!(battery_transition(&mut state, Some((16, true)), 20), None);
        assert_eq!(battery_transition(&mut state, Some((18, false)), 20).as_deref(), Some("18"));
        // Tanpa baterai: tidak memicu.
        assert_eq!(battery_transition(&mut state, None, 20), None);
    }
}
