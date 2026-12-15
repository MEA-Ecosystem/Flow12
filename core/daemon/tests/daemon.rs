//! Test daemon dan IPC dari sisi UI.

use flow12d::daemon;
use flow12d::executor::Status;
use flow12d::ipc::{send, Request, Response};
use flow12d::live_log::LiveKind;
use flow12d::model::Workflow;
use flow12d::run_log;
use flow12d::storage::WorkflowStore;
use std::time::{Duration, Instant};

#[test]
fn ping_run_dan_stop_lewat_ipc() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().to_path_buf();
    let mut wf = Workflow::new_empty("Tes");
    WorkflowStore::new(&root).save(&mut wf).unwrap();

    assert!(send(&root, &Request::Ping).is_err());
    let dir = root.clone();
    let thread = std::thread::spawn(move || daemon::serve(&dir));
    let mulai = Instant::now();
    while send(&root, &Request::Ping).is_err() {
        assert!(mulai.elapsed() < Duration::from_secs(10), "daemon tidak naik");
        std::thread::sleep(Duration::from_millis(50));
    }

    // Daemon kedua di folder yang sama ditolak.
    assert!(daemon::serve(&root).is_err());

    match send(&root, &Request::Run { id: wf.id }).unwrap() {
        Response::Run { execution } => assert_eq!(execution.status, Status::Success),
        other => panic!("{other:?}"),
    }
    assert_eq!(run_log::recent(&root, wf.id, 5).unwrap().len(), 1);

    // Log real-time: eksekusi tadi terlihat lewat IPC, lalu polling
    // berikutnya dengan `next` tidak mengembalikan peristiwa yang sama.
    let (next, epoch) = match send(&root, &Request::Events { since: 0 }).unwrap() {
        Response::Events { epoch, next, events } => {
            let milik: Vec<_> = events.iter().filter(|e| e.workflow_id == wf.id).collect();
            assert!(matches!(milik.first().unwrap().kind, LiveKind::RunStarted));
            assert!(matches!(
                milik.last().unwrap().kind,
                LiveKind::RunFinished { status: Status::Success }
            ));
            (next, epoch)
        }
        other => panic!("{other:?}"),
    };
    match send(&root, &Request::Events { since: next }).unwrap() {
        Response::Events { epoch: e2, events, .. } => {
            assert_eq!(e2, epoch);
            assert!(events.iter().all(|e| e.workflow_id != wf.id));
        }
        other => panic!("{other:?}"),
    }

    send(&root, &Request::Stop).unwrap();
    thread.join().unwrap().unwrap();
}
