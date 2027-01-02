//! `flow12d` — daemon background Flow12.
//!
//! Lihat `docs/architecture.md` di root repo untuk gambaran besar
//! bagaimana crate ini (sebagai proses independen) berkomunikasi
//! dengan UI (`apps/desktop`) lewat IPC lokal.

pub mod alert;
pub mod approval;
pub mod archive;
pub mod auth;
pub mod browser;
pub mod browser_install;
pub mod clipboard;
pub mod cloudflared;
pub mod daemon;
pub mod debug;
pub mod executor;
pub mod http;
pub mod integrations;
pub mod ipc;
pub mod live_log;
pub mod mcp;
pub mod mcp_hub;
pub mod mcp_oauth;
pub mod mcp_terminal;
pub mod mcp_http;
pub mod model;
pub mod nodes;
pub mod notify;
pub mod python;
pub mod query;
pub mod remote;
pub mod run_log;
pub mod scheduler;
pub mod resume;
pub mod script;
pub mod shadow;
pub mod storage;
pub mod system;
pub mod term;
pub mod screen_ai;
pub mod term_ai;
pub mod transfer;
pub mod tailscale;
pub mod tunnel;
pub mod variables;
pub mod webhook;
pub mod workflow_spec;
