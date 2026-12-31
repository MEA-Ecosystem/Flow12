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

    // Tombol di notifikasi desktop, lewat `notify-send` tiruan.
    #[cfg(target_os = "linux")]
    for (choice, approve) in [("approve", true), ("reject", false)] {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let fake = dir.path().join("notify-send");
        std::fs::write(&fake, format!("#!/bin/sh\necho {choice}\n")).unwrap();
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::env::set_var("PATH", dir.path());
        assert_eq!(approval::wait(dir.path(), "kirim?", 1).is_ok(), approve);
    }
}
