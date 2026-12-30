use flow12d::approval;
use std::time::Duration;

#[test]
fn disetujui_lanjut_ditolak_gagal() {
    for approve in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        let waiter = std::thread::spawn({
            let root = root.clone();
            move || approval::wait(&root, "kirim?", 1)
        });
        let id = loop {
            if let Some(p) = approval::pending(&root).first() {
                break p.id;
            }
            std::thread::sleep(Duration::from_millis(50));
        };
        approval::decide(&root, id, approve).unwrap();
        assert_eq!(waiter.join().unwrap().is_ok(), approve);
        assert!(approval::pending(&root).is_empty());
        assert!(approval::decide(&root, id, true).is_err());
    }
}
