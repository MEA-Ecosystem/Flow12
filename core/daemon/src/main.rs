//! Entry point binary `flow12d`.
//!
//! Perintah:
//!   flow12d              daftar workflow
//!   flow12d new <nama>   buat workflow kosong
//!   flow12d run <id>     jalankan satu workflow
//!   flow12d daemon       jalankan jadwal & pantau file sampai dihentikan
//!   flow12d alarm test|off  coba atau matikan alarm di daemon
//!   flow12d mcp          server MCP lewat stdio untuk asisten AI
//!   flow12d var list | set <NAMA> [--secret] | delete <NAMA>   (nilai dari stdin)
//!   flow12d secrets use-file    simpan secret di file 0600 (server tanpa keyring)
//!   flow12d enable|disable <id> aktifkan atau matikan workflow
//!   flow12d import <file>       impor workflow (masuk dalam keadaan nonaktif)
//!   flow12d history [id]        eksekusi terakhir
//!   flow12d approve [<id> ya|tidak]  lihat/jawab persetujuan yang menunggu
//!   flow12d browser ...  browser khusus AI (profil, izin, pasang)
//!   flow12d remote ...   akses MCP jarak jauh (jalankan `flow12d remote help`)

use anyhow::{bail, Context};
use flow12d::executor::{execute, DefaultRunner, Execution, Status};
use flow12d::ipc::{send, Request};
use flow12d::mcp_http::Supervisor;
use flow12d::{cloudflared, daemon, mcp, remote, run_log, transfer};
use flow12d::model::Workflow;
use flow12d::storage::{data_dir, WorkflowStore};
use flow12d::variables::VariableStore;
use std::path::Path;
use uuid::Uuid;

fn main() -> anyhow::Result<()> {
    let root = data_dir()?;

    // Log daemon ditulis ke <data_dir>/daemon.log (BUKAN cuma stderr),
    // karena saat daemon dijalankan di background oleh aplikasi desktop
    // (bukan dari terminal manual), stderr-nya tidak terlihat sama
    // sekali -- stderr tetap ditulis juga untuk mode interaktif
    // (`flow12d daemon` langsung dari terminal). Dibuka dengan append
    // supaya riwayat dari sesi sebelumnya tidak hilang; file ini TIDAK
    // dirotasi/dibatasi ukurannya saat ini -- jika suatu saat ini jadi
    // masalah, lihat crate tracing-appender untuk rotasi harian.
    let log_path = root.join("daemon.log");
    let log_file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log_path);

    let env_filter = || tracing_subscriber::EnvFilter::from_default_env();

    match log_file {
        Ok(file) => {
            tracing_subscriber::fmt()
                .with_env_filter(env_filter())
                .with_writer(std::sync::Mutex::new(file))
                .with_ansi(false) // file teks biasa, tanpa kode warna ANSI
                .init();
        }
        Err(e) => {
            // Tidak bisa menulis file log (mis. masalah permission) --
            // daemon tetap jalan, jatuh kembali ke stderr seperti
            // sebelumnya, supaya kegagalan logging tidak menggagalkan
            // daemon itu sendiri.
            tracing_subscriber::fmt()
                .with_env_filter(env_filter())
                .with_writer(std::io::stderr)
                .init();
            tracing::warn!("gagal membuka {}: {e} -- log ditulis ke stderr saja", log_path.display());
        }
    }
    let store = WorkflowStore::new(&root);
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();

    match args.as_slice() {
        [] => {
            for wf in store.load_all()? {
                let state = if wf.enabled { "aktif   " } else { "nonaktif" };
                println!("{}  {state}  {}", wf.id, wf.name);
            }
        }
        ["new", name] => {
            let mut wf = Workflow::new_empty(*name);
            store.save(&mut wf)?;
            println!("{}", wf.id);
        }
        ["run", id] => {
            let id = Uuid::parse_str(id).context("ID workflow tidak valid")?;
            let runner = DefaultRunner::new(VariableStore::new(&root));
            let run = execute(&store.load(id)?, &runner)?;
            report(&root, &run);
            if run.status == Status::Failed {
                bail!("eksekusi gagal");
            }
        }
        ["daemon"] => {
            println!("flow12d berjalan, tekan Ctrl+C untuk berhenti");
            daemon::serve(&root)?;
        }
        ["alarm", action @ ("test" | "off")] => {
            let request = if *action == "test" {
                Request::TestAlert
            } else {
                Request::Silence
            };
            send(&root, &request).context("daemon tidak aktif")?;
        }
        ["var", rest @ ..] => var_cli(&VariableStore::new(&root), rest)?,
        ["secrets", "use-file"] => {
            VariableStore::new(&root).use_secret_file()?;
            println!("secret disimpan di {} (izin 0600, tidak terenkripsi)", root.join("secrets.json").display());
        }
        ["shadow", id, nodes @ ..] => {
            let id = Uuid::parse_str(id).context("ID workflow tidak valid")?;
            let nodes: Vec<String> = nodes.iter().map(|n| n.to_string()).collect();
            let result = flow12d::shadow::run(&root, &store.load(id)?, &nodes, "", false).map_err(anyhow::Error::msg)?;
            println!("MODE BAYANGAN: tidak ada yang dijalankan sungguhan atau disimpan");
            for step in &result.steps {
                let state = match (step.status, &step.plan) {
                    (Status::Failed, _) => "GAGAL",
                    (_, Some(_)) => "simulasi",
                    _ => "dihitung",
                };
                println!("[{state}] {}", step.label);
                if let Some(plan) = &step.plan {
                    println!("  akan {plan}");
                }
                if step.plan.is_none() && !step.output.is_empty() {
                    println!("  {}", step.output);
                }
            }
            if result.status == Status::Failed {
                bail!("uji bayangan gagal");
            }
        }
        ["resume", id] => {
            let id = Uuid::parse_str(id).context("ID workflow tidak valid")?;
            let run = flow12d::daemon::resume(&root, id).map_err(anyhow::Error::msg)?;
            for step in &run.steps {
                println!("[{}] {}: {}", if step.status == Status::Failed { "GAGAL" } else { "ok" }, step.label, step.output);
            }
            if run.status == Status::Failed {
                bail!("masih gagal");
            }
        }
        ["debug", id, breakpoints @ ..] => {
            let id = Uuid::parse_str(id).context("ID workflow tidak valid")?;
            debug_cli(&root, &store.load(id)?, breakpoints)?;
        }
        [action @ ("enable" | "disable"), id] => {
            let id = Uuid::parse_str(id).context("ID workflow tidak valid")?;
            let mut wf = store.load(id)?;
            wf.enabled = *action == "enable";
            if wf.enabled {
                // Perintah yang diketik user di server = persetujuan.
                wf.pending_review = false;
            }
            store.save(&mut wf)?;
            println!("{}: {}", wf.name, if wf.enabled { "aktif" } else { "nonaktif" });
        }
        ["import", file] => {
            let wf = transfer::import(&store, Path::new(file)).map_err(anyhow::Error::msg)?;
            println!("{}  {} (nonaktif; periksa lalu `flow12d enable <id>`)", wf.id, wf.name);
        }
        ["history"] => history(&root, None)?,
        ["history", id] => history(&root, Some(Uuid::parse_str(id).context("ID workflow tidak valid")?))?,
        ["browser", rest @ ..] => browser_cli(&root, rest)?,
        ["approve"] => {
            for p in flow12d::approval::pending(&root) {
                println!("{}  {}", p.id, p.message);
            }
        }
        ["approve", id, answer @ ("ya" | "tidak")] => {
            flow12d::approval::decide(&root, id.parse()?, *answer == "ya").map_err(anyhow::Error::msg)?;
        }
        ["remote", rest @ ..] => remote_cli(&root, &store, rest)?,
        ["servers", rest @ ..] => servers_cli(&root, rest)?,
        ["mcp"] => mcp::serve(&root, std::io::stdin().lock(), std::io::stdout().lock())?,
        _ => bail!("pemakaian: flow12d [new <nama> | run <id> | shadow <id> [node...] | debug <id> [breakpoint...] | resume <id> | daemon | alarm test|off | var ... | secrets use-file | enable <id> | disable <id> | import <file> | history [id] | servers ... | mcp | remote ...]"),
    }

    Ok(())
}

/// Server MCP lain. Perintah yang diketik user sendiri tidak dibatasi izin AI.
fn servers_cli(root: &Path, args: &[&str]) -> anyhow::Result<()> {
    use flow12d::mcp_hub as hub;
    let mut all = hub::load(root).map_err(anyhow::Error::msg)?;
    match args {
        [] | ["list"] => {
            for (name, s) in &all.servers {
                println!("{name}  lokal={} jarak-jauh={}  {} {}", s.local, s.remote, s.url.as_deref().unwrap_or(&s.command), s.args.join(" "));
            }
        }
        ["add", name, "--", command, rest @ ..] => {
            if !hub::valid_name(name) {
                bail!("nama: huruf kecil, angka, atau '-', maksimal 20");
            }
            let server = hub::Server { command: command.to_string(), args: rest.iter().map(|a| a.to_string()).collect(), ..Default::default() };
            all.servers.insert(name.to_string(), server);
            hub::save(root, &all).map_err(anyhow::Error::msg)?;
            println!("{name} ditambahkan (mati untuk AI; nyalakan: flow12d servers allow {name} remote)");
        }
        ["remove", name] => {
            all.servers.remove(*name).context("server tidak ada")?;
            flow12d::mcp_oauth::forget(root, name).map_err(anyhow::Error::msg)?;
            hub::save(root, &all).map_err(anyhow::Error::msg)?;
        }
        ["allow", name, who @ ("local" | "remote" | "off")] => {
            let server = all.servers.get_mut(*name).context("server tidak ada")?;
            match *who {
                "local" => server.local = true,
                "remote" => server.remote = true,
                _ => (server.local, server.remote) = (false, false),
            }
            hub::save(root, &all).map_err(anyhow::Error::msg)?;
            println!("{name}: {who}");
        }
        ["login", name] => {
            let url = all.servers.get(*name).and_then(|s| s.url.clone()).context("server URL tidak ada")?;
            flow12d::mcp_oauth::login(root, name, &url, |page| {
                println!("Buka di browser:\n{page}");
                Ok(())
            })
            .map_err(anyhow::Error::msg)?;
            println!("berhasil masuk");
        }
        ["tools", name] => {
            for tool in hub::list(root, name).map_err(anyhow::Error::msg)? {
                let about = tool["description"].as_str().unwrap_or("").lines().next().unwrap_or("");
                println!("{}  {about}", tool["name"].as_str().unwrap_or("?"));
            }
        }
        ["call", name, tool, rest @ ..] if rest.len() <= 1 => {
            let arguments = serde_json::from_str(rest.first().copied().unwrap_or("{}")).context("argumen harus JSON")?;
            let result = hub::invoke(root, name, tool, &arguments).map_err(anyhow::Error::msg)?;
            println!("{}", serde_json::to_string_pretty(&result)?);
        }
        _ => bail!("pemakaian: flow12d servers [list | add <nama> -- <perintah> [argumen...] | remove <nama> | allow <nama> local|remote|off | login <nama> | tools <nama> | call <nama> <tool> ['<json>']]"),
    }
    Ok(())
}

fn var_cli(vars: &VariableStore, args: &[&str]) -> anyhow::Result<()> {
    match args {
        [] | ["list"] => {
            for v in vars.list()? {
                println!("{}  {}", v.name, if v.is_secret { "(secret)" } else { v.value.as_deref().unwrap_or("") });
            }
        }
        ["set", name, flags @ ..] if flags.is_empty() || flags == ["--secret"] => {
            // Nilai dibaca dari stdin supaya tidak masuk riwayat shell atau daftar proses.
            eprintln!("ketik nilai {name} lalu tekan Enter (terlihat di layar; bisa juga disalurkan lewat pipe):");
            let mut line = String::new();
            std::io::stdin().read_line(&mut line)?;
            let value = line.trim_end_matches(['\r', '\n']);
            if value.is_empty() {
                bail!("nilai kosong, tidak disimpan");
            }
            vars.set(name, !flags.is_empty(), value)?;
            println!("{name} disimpan");
        }
        ["delete", name] => {
            vars.delete(name)?;
            println!("{name} dihapus");
        }
        _ => bail!("pemakaian: flow12d var [list | set <NAMA> [--secret] | delete <NAMA>]"),
    }
    Ok(())
}

/// Debug aman di terminal: satu perintah per baris.
fn debug_cli(root: &Path, workflow: &flow12d::model::Workflow, wanted: &[&str]) -> anyhow::Result<()> {
    let mut breakpoints = Vec::new();
    for w in wanted {
        let node = workflow
            .nodes
            .values()
            .find(|n| n.id == *w || n.label.eq_ignore_ascii_case(w))
            .with_context(|| format!("node '{w}' tidak ditemukan"))?;
        breakpoints.push(node.id.clone());
    }
    let (session, mut state) =
        flow12d::debug::Session::start(root, workflow, breakpoints.clone(), false, false).map_err(anyhow::Error::msg)?;
    println!("DEBUG (tanpa efek nyata). Enter=satu node, c=sampai breakpoint, i <teks>=ganti input, q=berhenti");
    let mut shown = 0;
    let mut input = None;
    loop {
        for step in &state.steps[shown..] {
            println!("  [{}] {}", if step.status == Status::Failed { "GAGAL" } else { "ok" }, step.label);
            match &step.plan {
                Some(plan) => println!("    akan {plan}"),
                None => println!("    {}", step.output),
            }
        }
        shown = state.steps.len();
        if !state.paused {
            break;
        }
        println!("berhenti sebelum: {}\n  input: {}", state.label.as_deref().unwrap_or(""), state.input);
        let mut line = String::new();
        if std::io::stdin().read_line(&mut line)? == 0 || line.trim() == "q" {
            return Ok(());
        }
        let line = line.trim_end();
        if let Some(text) = line.strip_prefix("i ") {
            input = Some(text.to_string());
            println!("input diganti; tekan Enter untuk lanjut");
            continue;
        }
        state = session.advance(line == "c", input.take(), breakpoints.clone()).map_err(anyhow::Error::msg)?;
    }
    if state.status == Status::Failed {
        bail!("debug selesai dengan node gagal");
    }
    Ok(())
}

fn history(root: &Path, id: Option<Uuid>) -> anyhow::Result<()> {
    let runs = match id {
        Some(id) => run_log::recent(root, id, 10)?,
        None => run_log::recent_matching(root, 10, |_| true)?,
    };
    if runs.is_empty() {
        println!("belum ada eksekusi");
    }
    for run in runs {
        let time = run.started_at.with_timezone(&chrono::Local).format("%F %T");
        println!("{time}  {:?}  workflow {}", run.status, run.workflow_id);
    }
    Ok(())
}

fn report(root: &Path, run: &Execution) {
    for step in &run.steps {
        println!("[{:?}] {}: {}", step.status, step.label, step.output);
    }
    daemon::record(root, run);
}

const BROWSER_USAGE: &str = "pemakaian: flow12d browser [list | status | install [--yes] | add <nama> | remove <nama> | login <nama> | close <nama> | allow <nama> <local|remote> <on|off>]";

fn browser_cli(root: &std::path::Path, args: &[&str]) -> anyhow::Result<()> {
    use flow12d::{browser, browser_install, mcp::Access};
    let err = anyhow::Error::msg;
    match args {
        [] | ["list"] => {
            for (name, p) in browser::load(root).map_err(err)?.profiles {
                let open = browser::running_port(root, &name).is_some();
                let on = |v| if v { "on" } else { "off" };
                println!("{name}  local={} remote={}{}", on(p.local), on(p.remote), if open { "  (terbuka)" } else { "" });
            }
        }
        ["status"] => match browser_install::detect(root) {
            Some(path) => println!("browser: {}", path.display()),
            None => println!("browser belum terpasang; jalankan `flow12d browser install`"),
        },
        ["install", flags @ ..] if flags.is_empty() || flags == ["--yes"] => {
            if let (Some(path), true) = (browser_install::detect(root), flags.is_empty()) {
                println!("sudah terpasang: {}\n(pakai --yes untuk tetap memasang/memperbarui)", path.display());
                return Ok(());
            }
            let plan = browser_install::plan().map_err(err)?;
            let size = plan.bytes.map_or("tidak diketahui".to_string(), |b| format!("{} MB", b / 1_000_000));
            println!("Pasang: {}\nSumber: {}\nUnduhan: {size}\nButuh password admin: {}", plan.name, plan.url, if plan.needs_admin { "ya" } else { "tidak" });
            if flags.is_empty() {
                print!("Lanjutkan? [y/N] ");
                std::io::Write::flush(&mut std::io::stdout())?;
                let mut answer = String::new();
                std::io::stdin().read_line(&mut answer)?;
                if !answer.trim().eq_ignore_ascii_case("y") {
                    println!("dibatalkan");
                    return Ok(());
                }
            }
            println!("mengunduh...");
            println!("terpasang: {}", browser_install::install(root, &plan).map_err(err)?.display());
        }
        ["add", name] => browser::add(root, name).map_err(err)?,
        ["remove", name] => browser::remove(root, name).map_err(err)?,
        ["login", name] => {
            browser::launch(root, name).map_err(err)?;
            println!("browser terbuka; login di jendela itu, lalu tutup atau biarkan");
        }
        ["close", name] => browser::close(root, name).map_err(err)?,
        ["allow", name, who @ ("local" | "remote"), state @ ("on" | "off")] => {
            let access = if *who == "local" { Access::Local } else { Access::Remote };
            browser::allow(root, name, access, *state == "on").map_err(err)?;
        }
        _ => bail!(BROWSER_USAGE),
    }
    Ok(())
}

const REMOTE_USAGE: &str = "pemakaian: flow12d remote [list | status | enable | disable | token [new] | port <n> | host <host|none> | mode <try|normal> | provider <cloudflare|tailscale> | tunnel-token [none] | named <on|off> | tunnel <on|off> | cloudflared [install] | serve | allow <id> | deny <id>]";

/// Pengaturan akses MCP jarak jauh. Perubahan berlaku dalam beberapa detik
/// di daemon yang sedang berjalan (daemon membaca ulang berkas ini tiap putaran).
/// Nama perintah untuk saran di layar; diisi wrapper `flow12` di server.
fn cli() -> String {
    std::env::var("FLOW12_CLI").unwrap_or_else(|_| "flow12d".into())
}

fn remote_cli(root: &Path, store: &WorkflowStore, args: &[&str]) -> anyhow::Result<()> {
    let mut access = remote::load(root)?;
    match args {
        [] | ["list"] => {
            for id in access.ids() {
                let name = store.load(id).map_or_else(|_| "(tidak ditemukan)".into(), |wf| wf.name);
                println!("{id}  {name}");
            }
            if access.ids().next().is_none() {
                println!("belum ada workflow yang diizinkan untuk akses jarak jauh");
            }
        }
        ["status"] => {
            if access.mode() == remote::Mode::Try {
                println!("quick tunnel:     {}", if access.tunnel() { "dinyalakan".to_string() } else { format!("mati (`{} remote tunnel on`)", cli()) });
            }
            println!("akses jarak jauh: {}", if access.enabled() { "aktif" } else { "mati" });
            println!("port lokal:       {} (hanya 127.0.0.1)", access.port());
            match access.mode() {
                remote::Mode::Try => println!("mode:             try (quick tunnel cloudflared, alamat berganti)"),
                remote::Mode::Normal => {
                    println!("mode:             normal ({:?}, alamat tetap)", access.provider());
                    println!(
                        "tunnel bernama:   {}, token tunnel {}",
                        if access.named_tunnel() { "dinyalakan" } else { "mati" },
                        if access.tunnel_token().is_some() { "ada".to_string() } else { format!("belum diisi (`{} remote tunnel-token`)", cli()) },
                    );
                }
            }
            match access.connector_url() {
                Some(url) => println!("URL konektor:     {url}"),
                None => println!("URL konektor:     belum ada (quick tunnel: `{0} remote tunnel on`; alamat sendiri: `{0} remote host <host-publik>`)", cli()),
            }
            println!("token:            {}", if access.token().is_some() { format!("ada (`{} remote token`)", cli()) } else { "belum dibuat".to_string() });
            println!("workflow diizinkan: {}", access.ids().count());
        }
        ["enable"] => {
            access.set_enabled(true);
            access.ensure_token();
            remote::save(root, &access)?;
            println!("akses jarak jauh dinyalakan; daemon menyalakan server di 127.0.0.1:{} dalam beberapa detik", access.port());
            println!("(tanpa daemon: jalankan `{} remote serve`)", cli());
            if access.public_host().is_none() {
                println!("langkah berikutnya: `{0} remote tunnel on`, atau pasang tunnel sendiri lalu `{0} remote host <host-publik>`", cli());
            }
        }
        ["disable"] => {
            access.set_enabled(false);
            remote::save(root, &access)?;
            println!("akses jarak jauh dimatikan");
        }
        ["token"] => {
            let had = access.token().is_some();
            let token = access.ensure_token().to_string();
            if !had {
                remote::save(root, &access)?;
            }
            println!("{token}");
        }
        ["token", "new"] => {
            let token = access.new_token().to_string();
            remote::save(root, &access)?;
            println!("{token}");
            eprintln!("catatan: token lama tidak berlaku lagi; hapus lalu tambah ulang konektor di sisi AI");
        }
        ["port", port] => {
            access.set_port(port.parse().context("port harus berupa angka")?).map_err(anyhow::Error::msg)?;
            remote::save(root, &access)?;
            println!("port lokal: {}", access.port());
        }
        ["host", host] => {
            access.set_public_host((*host != "none").then_some(*host)).map_err(anyhow::Error::msg)?;
            remote::save(root, &access)?;
            match access.connector_url() {
                Some(url) => println!("URL konektor: {url}"),
                None => println!("host publik dihapus"),
            }
        }
        ["mode", mode] => {
            let mode = match *mode {
                "try" => remote::Mode::Try,
                "normal" => remote::Mode::Normal,
                _ => bail!("mode harus try atau normal"),
            };
            access.set_mode(mode);
            remote::save(root, &access)?;
            println!("mode: {mode:?}");
        }
        ["provider", provider] => {
            let provider = match *provider {
                "cloudflare" => remote::Provider::Cloudflare,
                "tailscale" => remote::Provider::Tailscale,
                _ => bail!("provider harus cloudflare atau tailscale"),
            };
            access.set_provider(provider);
            remote::save(root, &access)?;
            println!("provider: {provider:?}");
        }
        ["tunnel-token"] => {
            // Dibaca dari stdin, bukan argumen, supaya token tidak masuk riwayat shell atau daftar proses.
            eprintln!("tempel token tunnel dari dashboard Cloudflare lalu tekan Enter:");
            let mut line = String::new();
            std::io::stdin().read_line(&mut line)?;
            access.set_tunnel_token(Some(&line)).map_err(anyhow::Error::msg)?;
            remote::save(root, &access)?;
            println!("token tunnel disimpan");
        }
        ["tunnel-token", "none"] => {
            access.set_tunnel_token(None).map_err(anyhow::Error::msg)?;
            remote::save(root, &access)?;
            println!("token tunnel dihapus");
        }
        ["named", state @ ("on" | "off")] => {
            access.set_named_tunnel(*state == "on");
            remote::save(root, &access)?;
            println!("tunnel bernama: {}", if *state == "on" { "dinyalakan" } else { "dimatikan" });
            if *state == "on" {
                println!("(berjalan kalau mode normal + Cloudflare, token tunnel dan host publik sudah diisi, dan daemon menyala)");
            }
        }
        ["tunnel", state @ ("on" | "off")] => {
            let on = *state == "on";
            if on && cloudflared::locate(root).is_none() {
                bail!("cloudflared belum ada; jalankan `{} remote cloudflared install`", cli());
            }
            access.set_tunnel(on);
            remote::save(root, &access)?;
            println!("quick tunnel: {}", if on { "dinyalakan" } else { "dimatikan" });
            if on {
                println!("(berjalan kalau akses jarak jauh aktif, mode try, dan daemon menyala; lihat `{} remote status`)", cli());
            }
        }
        ["cloudflared"] => match cloudflared::locate(root) {
            Some(found) => println!("cloudflared: {}", found.path.display()),
            None => println!("cloudflared belum ada (`{} remote cloudflared install`)", cli()),
        },
        ["cloudflared", "install"] => {
            let platform = cloudflared::Platform::current().context("platform ini belum didukung; pasang cloudflared sendiri")?;
            let plan = cloudflared::fetch_plan(root, platform).map_err(anyhow::Error::msg)?;
            println!("mengunduh cloudflared {} dari {}", plan.version, plan.url);
            let dest = cloudflared::install(root, platform, &plan.version).map_err(anyhow::Error::msg)?;
            println!("terpasang: {}", dest.display());
        }
        ["serve"] => {
            println!("server MCP jarak jauh berjalan di latar depan, tekan Ctrl+C untuk berhenti");
            println!("(hanya melayani kalau `{} remote enable` sudah dijalankan)", cli());
            let mut supervisor = Supervisor::new(root);
            loop {
                supervisor.tick();
                std::thread::sleep(std::time::Duration::from_secs(2));
            }
        }
        [action @ ("allow" | "deny"), id] => {
            let id = Uuid::parse_str(id).context("ID workflow tidak valid")?;
            if *action == "allow" {
                let wf = store.load(id)?;
                access.allow(id);
                println!("diizinkan: {}", wf.name);
                if !wf.enabled {
                    eprintln!("catatan: workflow ini nonaktif; aktifkan dulu di Flow12 supaya AI bisa menjalankannya");
                }
            } else {
                access.deny(id);
                println!("dicabut: {id}");
            }
            remote::save(root, &access)?;
        }
        _ => bail!(REMOTE_USAGE),
    }
    Ok(())
}
