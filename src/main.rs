use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use chrono::Utc;
use serde::{Deserialize, Serialize};
use teloxide::prelude::*;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command as AsyncCommand;
use tokio::sync::Mutex;

// Lokasi fix:
// Binary: $HOME/learningtry1/bot
// Config: $HOME/learningtry1/bot_config.json
// Kerja:  $HOME/learningtry1/learn/<nama>

fn home_dir() -> PathBuf {
    std::env::var("HOME").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from("."))
}
fn base_dir() -> PathBuf { home_dir().join("learningtry1") }
fn config_path() -> PathBuf { base_dir().join("bot_config.json") }
fn learn_dir() -> PathBuf { base_dir().join("learn") }

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Material {
    name: String,
    mentor_url: String,
    fork_url: String,
    mentor_owner: String,
    mentor_repo: String,
    termux_path: String,
    vault_path: String, // per-materi, tanpa Vault Utama
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct BotConfig {
    telegram_token: String,
    allowed_user_id: i64, // whitelist
    github_username: String,
    materials: Vec<Material>,
}

impl BotConfig {
    fn find(&self, name: &str) -> Option<Material> {
        self.materials.iter().find(|m| m.name == name).cloned()
    }
    fn save(&self) -> Result<(), String> {
        let p = config_path();
        if let Some(parent) = p.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        std::fs::write(&p, serde_json::to_string_pretty(self).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
        Ok(())
    }
    fn load() -> Option<Self> {
        let p = config_path();
        let s = std::fs::read_to_string(p).ok()?;
        serde_json::from_str(&s).ok()
    }
}

#[derive(Debug, Clone)]
enum PendingStep {
    WaitVaultPath { mentor_url: String },
    WaitName { mentor_url: String, vault_path: String },
}

#[derive(Debug, Default)]
struct AppState {
    config: Option<BotConfig>,
    pending: HashMap<i64, PendingStep>,
}
type SharedState = Arc<Mutex<AppState>>;

fn expand_path(p: &str) -> String {
    if let Some(rest) = p.strip_prefix("~/") {
        home_dir().join(rest).to_string_lossy().to_string()
    } else if let Some(rest) = p.strip_prefix("$HOME/") {
        home_dir().join(rest).to_string_lossy().to_string()
    } else {
        p.to_string()
    }
}

fn parse_github_url(url: &str) -> Option<(String, String)> {
    let u = url.trim().trim_end_matches('/').trim_end_matches(".git");
    let parts: Vec<&str> = u.split('/').collect();
    if parts.len() < 2 { return None; }
    let repo = parts[parts.len()-1].to_string();
    let owner = parts[parts.len()-2].to_string();
    if owner.is_empty() || repo.is_empty() { return None; }
    Some((owner, repo))
}

async fn run_cmd(cmd: &str, args: &[String], cwd: Option<&str>) -> (bool, String) {
    let mut c = AsyncCommand::new(cmd);
    c.args(args);
    if let Some(d) = cwd { c.current_dir(expand_path(d)); }
    c.stdout(Stdio::piped()).stderr(Stdio::piped());
    match c.output().await {
        Ok(out) => {
            let stdout = String::from_utf8_lossy(&out.stdout).to_string();
            let stderr = String::from_utf8_lossy(&out.stderr).to_string();
            (out.status.success(), format!("{}{}", stdout, stderr).trim().to_string())
        }
        Err(e) => (false, e.to_string()),
    }
}

async fn get_github_username() -> Option<String> {
    let (ok, out) = run_cmd("gh", &["api".into(), "user".into(), "--jq".into(), ".login".into()], None).await;
    if ok && !out.is_empty() { Some(out.trim().to_string()) } else { None }
}

// Fork via gh CLI
async fn do_fork(mentor_url: &str, github_username: &str) -> Result<String, String> {
    let (ok, out) = run_cmd("gh", &["repo".into(), "fork".into(), mentor_url.into(), "--clone=false".into()], None).await;
    if !ok && !out.contains("already") && !out.contains("forked") {
        return Err(format!("Fork gagal: {}", out));
    }
    let (_owner, repo) = parse_github_url(mentor_url).ok_or("Link 【entity-GitHub¦canonical_name=GitHub】 tidak valid")?;
    Ok(format!("https://github.com/{}/{}.git", github_username, repo))
}

async fn do_clone(fork_url: &str, dest: &str) -> Result<String, String> {
    let dest_exp = expand_path(dest);
    if Path::new(&dest_exp).exists() {
        return Err(format!("Folder sudah ada: {}", dest));
    }
    std::fs::create_dir_all(learn_dir()).map_err(|e| e.to_string())?;
    let (ok, out) = run_cmd("git", &["clone".into(), fork_url.into(), dest_exp.clone()], None).await;
    if !ok { return Err(format!("Clone gagal: {}", out)); }
    Ok(format!("Clone berhasil ke {}", dest))
}

// RSYNC - Pilihan B: hanya .md + gambar
async fn do_rsync(src: &str, dst: &str) -> Result<String, String> {
    let src_exp = expand_path(src);
    let dst_exp = expand_path(dst);
    if !Path::new(&src_exp).exists() {
        return Err(format!("Sumber tidak ada: {}", src));
    }
    std::fs::create_dir_all(&dst_exp).map_err(|e| e.to_string())?;
    let src_with_slash = if src_exp.ends_with('/') { src_exp } else { format!("{}/", src_exp) };
    let args: Vec<String> = vec![
        "-av".into(),
        "--include=*/".into(),
        "--include=*.md".into(),
        "--include=assets/".into(), "--include=assets/**".into(),
        "--include=images/".into(), "--include=images/**".into(),
        "--include=img/".into(), "--include=img/**".into(),
        "--include=attachments/".into(), "--include=attachments/**".into(),
        "--include=media/".into(), "--include=media/**".into(),
        "--include=*.png".into(), "--include=*.jpg".into(), "--include=*.jpeg".into(),
        "--include=*.gif".into(), "--include=*.webp".into(), "--include=*.svg".into(),
        "--exclude=*".into(),
        src_with_slash, dst_exp,
    ];
    let (ok, out) = run_cmd("rsync", &args, None).await;
    if !ok { return Err(format!("Rsync gagal: {}", out)); }
    Ok(format!("Rsync selesai.\n{}", out))
}

async fn do_push(mat: &Material, msg: &str) -> Result<String, String> {
    let path = expand_path(&mat.termux_path);
    let (ok, out) = run_cmd("git", &["add".into(), ".".into()], Some(&path)).await;
    if !ok { return Err(format!("git add gagal: {}", out)); }
    let (ok, out) = run_cmd("git", &["commit".into(), "-m".into(), msg.into()], Some(&path)).await;
    if !ok && !out.contains("nothing to commit") {
        return Err(format!("commit gagal: {}", out));
    }
    let (ok_branch, branch) = run_cmd("git", &["rev-parse".into(), "--abbrev-ref".into(), "HEAD".into()], Some(&path)).await;
    let branch = if ok_branch { branch.trim().to_string() } else { "main".to_string() };
    let (ok, out) = run_cmd("git", &["push".into(), "origin".into(), branch.clone()], Some(&path)).await;
    if !ok { return Err(format!("push gagal: {}", out)); }
    Ok(format!("✅ Push berhasil\nRepo: {}\nBranch: {}\nCommit: {}", mat.name, branch, msg))
}

async fn do_pr(mat: &Material, title: &str) -> Result<String, String> {
    let path = expand_path(&mat.termux_path);
    // Selalu branch baru, jangan PR dari main
    let branch = format!("belajar/{}-{}", mat.name, Utc::now().format("%Y%m%d-%H%M%S"));
    let (ok, out) = run_cmd("git", &["checkout".into(), "-b".into(), branch.clone()], Some(&path)).await;
    if !ok { return Err(format!("Bikin branch gagal: {}", out)); }
    let (ok, out) = run_cmd("git", &["push".into(), "-u".into(), "origin".into(), branch.clone()], Some(&path)).await;
    if !ok { return Err(format!("Push branch gagal: {}", out)); }

    let mentor_repo = format!("{}/{}", mat.mentor_owner, mat.mentor_repo);
    let gh_username = get_github_username().await.unwrap_or_else(|| "user".to_string());
    let head = format!("{}:{}", gh_username, branch);

    let (ok, out) = run_cmd("gh", &[
        "pr".into(), "create".into(),
        "--repo".into(), mentor_repo.clone(),
        "--head".into(), head.clone(),
        "--base".into(), "main".into(),
        "--title".into(), title.into(),
        "--body".into(), format!("PR otomatis dari bot learningtry1\nMateri: {}\nBranch: {}", mat.name, branch),
    ], Some(&path)).await;

    if !ok {
        // Coba base master kalau main gagal
        let (ok2, out2) = run_cmd("gh", &[
            "pr".into(), "create".into(),
            "--repo".into(), mentor_repo,
            "--head".into(), head,
            "--base".into(), "master".into(),
            "--title".into(), title.into(),
            "--body".into(), format!("PR otomatis dari bot learningtry1\nMateri: {}", mat.name),
        ], Some(&path)).await;
        if !ok2 { return Err(format!("PR gagal: {} | {}", out, out2)); }
        return Ok(format!("✅ PR berhasil (base master)\nBranch: {}\n{}", branch, out2));
    }
    Ok(format!("✅ PR berhasil dibuat\nBranch: {}\n{}", branch, out))
}

async fn process_new_material(state: &SharedState, name: &str, mentor_url: &str, vault_path: &str, github_username: &str) -> Result<String, String> {
    let (owner, repo) = parse_github_url(mentor_url).ok_or("Link tidak valid")?;
    let fork_url = do_fork(mentor_url, github_username).await?;
    let termux_path = format!("~/learningtry1/learn/{}", name);
    do_clone(&fork_url, &termux_path).await?;
    let rsync_result = do_rsync(&termux_path, vault_path).await
        .unwrap_or_else(|e| format!("Rsync pertama gagal tapi clone berhasil: {}", e));

    let mat = Material {
        name: name.to_string(),
        mentor_url: mentor_url.to_string(),
        fork_url: fork_url.clone(),
        mentor_owner: owner,
        mentor_repo: repo,
        termux_path: termux_path.clone(),
        vault_path: vault_path.to_string(),
    };
    {
        let mut s = state.lock().await;
        let cfg = s.config.as_mut().unwrap();
        cfg.materials.push(mat);
        cfg.save()?;
    }
    Ok(format!("✅ Materi '{}' berhasil!\n\nFork: {}\nTermux: {}\nVault: {}\n\nRsync pertama:\n{}", name, fork_url, termux_path, vault_path, rsync_result))
}

const HELP_TEXT: &str = "🤖 LearningTry1 Bot\n\n/tambah <link> - Daftar materi baru\n/list - Lihat semua materi\n/sync <nama> ke-obsidian - Termux -> Obsidian\n/sync <nama> dari-obsidian - Obsidian -> Termux\n/push <nama> <pesan> - Commit + push ke fork kamu\n/pr <nama> [judul] - Branch baru + PR ke mentor\n/hapus <nama> - Hapus dari daftar bot\n/batal - Batalkan /tambah\n\nAturan:\n- Tanpa Vault Utama, tiap materi punya path Vault sendiri\n- Hanya .md + gambar yang di-rsync\n- Navigasi sync = izin menimpa\n- PR selalu dari branch baru";

async fn handle_message(bot: Bot, msg: Message, state: SharedState) -> ResponseResult<()> {
    let chat_id = msg.chat.id.0;
    let text = msg.text().unwrap_or("").trim().to_string();
    if text.is_empty() { return Ok(()); }

    // Whitelist
    let allowed = { let s = state.lock().await; s.config.as_ref().map(|c| c.allowed_user_id).unwrap_or(0) };
    if chat_id != allowed {
        bot.send_message(msg.chat.id, "⛔ Kamu tidak diizinkan memakai bot ini.").await?;
        return Ok(());
    }

    // Kalau lagi proses /tambah (bukan perintah)
    if !text.starts_with('/') {
        let mut s = state.lock().await;
        if let Some(step) = s.pending.get(&chat_id).cloned() {
            match step {
                PendingStep::WaitVaultPath { mentor_url } => {
                    let vault_path = text.clone();
                    if vault_path.len() < 3 {
                        bot.send_message(msg.chat.id, "Path terlalu pendek. Contoh:\n/storage/emulated/0/Documents/Web3").await?;
                        return Ok(());
                    }
                    s.pending.insert(chat_id, PendingStep::WaitName { mentor_url, vault_path });
                    drop(s);
                    bot.send_message(msg.chat.id, "✅ Path Vault tersimpan.\n\nTerakhir, kasih NAMA PANGGILAN.\nContoh: web3-course").await?;
                    return Ok(());
                }
                PendingStep::WaitName { mentor_url, vault_path } => {
                    let name = text.to_lowercase().replace(' ', "-");
                    if name.is_empty() || name.contains('/') {
                        bot.send_message(msg.chat.id, "Nama tidak valid. Pakai huruf, angka, dan - saja.").await?;
                        return Ok(());
                    }
                    let exists = s.config.as_ref().map(|c| c.find(&name).is_some()).unwrap_or(false);
                    if exists {
                        bot.send_message(msg.chat.id, format!("Nama '{}' sudah dipakai.", name)).await?;
                        return Ok(());
                    }
                    let github_username = s.config.clone().unwrap().github_username.clone();
                    drop(s);
                    bot.send_message(msg.chat.id, format!("⏳ Memproses '{}'...\nFork + Clone + Rsync pertama...", name)).await?;
                    match process_new_material(&state, &name, &mentor_url, &vault_path, &github_username).await {
                        Ok(t) => { bot.send_message(msg.chat.id, t).await?; }
                        Err(e) => { bot.send_message(msg.chat.id, format!("❌ Gagal: {}", e)).await?; }
                    }
                    let mut s2 = state.lock().await;
                    s2.pending.remove(&chat_id);
                    return Ok(());
                }
            }
        }
        bot.send_message(msg.chat.id, "Kirim perintah, contoh:\n/tambah <link>\n/list\n/sync <nama> ke-obsidian").await?;
        return Ok(());
    }

    let mut parts = text.splitn(3, ' ');
    let cmd = parts.next().unwrap_or("").split('@').next().unwrap_or("");
    let arg1 = parts.next().unwrap_or("").trim().to_string();
    let arg_rest = parts.next().unwrap_or("").trim().to_string();

    match cmd {
        "/start" | "/help" => { bot.send_message(msg.chat.id, HELP_TEXT).await?; }
        "/batal" => {
            let mut s = state.lock().await;
            s.pending.remove(&chat_id);
            bot.send_message(msg.chat.id, "✅ Proses /tambah dibatalkan.").await?;
        }
        "/list" => {
            let s = state.lock().await;
            let cfg = s.config.as_ref().unwrap();
            if cfg.materials.is_empty() {
                bot.send_message(msg.chat.id, "Belum ada materi.\n/tambah https://github.com/mentor/repo").await?;
            } else {
                let mut out = String::from("📚 Daftar Materi:\n\n");
                for (i, m) in cfg.materials.iter().enumerate() {
                    out.push_str(&format!("{}. {}\n   Mentor: {}\n   Termux: {}\n   Vault: {}\n\n", i+1, m.name, m.mentor_url, m.termux_path, m.vault_path));
                }
                bot.send_message(msg.chat.id, out).await?;
            }
        }
        "/tambah" => {
            let link = arg1.clone();
            if link.is_empty() || !link.contains("github.com") {
                bot.send_message(msg.chat.id, "Format:\n/tambah https://github.com/mentor/nama-repo").await?;
                return Ok(());
            }
            let mut s = state.lock().await;
            s.pending.insert(chat_id, PendingStep::WaitVaultPath { mentor_url: link });
            drop(s);
            bot.send_message(msg.chat.id, "📝 Materi baru!\n\nKirim PATH VAULT untuk materi ini.\nTidak ada Vault Utama, tiap materi beda path.\n\nContoh:\n/storage/emulated/0/Documents/Web3").await?;
        }
        "/sync" => {
            let name = arg1.clone();
            let arah = arg_rest.clone();
            if name.is_empty() {
                bot.send_message(msg.chat.id, "Format:\n/sync <nama> ke-obsidian\n/sync <nama> dari-obsidian").await?;
                return Ok(());
            }
            let mat_opt = { let s = state.lock().await; s.config.as_ref().unwrap().find(&name) };
            let mat = match mat_opt {
                Some(m) => m,
                None => { bot.send_message(msg.chat.id, format!("Materi '{}' tidak ditemukan. Cek /list", name)).await?; return Ok(()); }
            };
            if arah.is_empty() {
                bot.send_message(msg.chat.id, format!("Mau sync '{}' kemana?\n/sync {} ke-obsidian\n/sync {} dari-obsidian", name, name, name)).await?;
                return Ok(());
            }
            if arah == "ke-obsidian" {
                bot.send_message(msg.chat.id, format!("⏳ Sync Termux -> Obsidian '{}'...", name)).await?;
                match do_rsync(&mat.termux_path, &mat.vault_path).await {
                    Ok(r) => { bot.send_message(msg.chat.id, format!("✅ Sync ke Obsidian berhasil\n{}", r)).await?; }
                    Err(e) => { bot.send_message(msg.chat.id, format!("❌ {}", e)).await?; }
                }
            } else if arah == "dari-obsidian" {
                bot.send_message(msg.chat.id, format!("⏳ Sync Obsidian -> Termux '{}'...\n⚠️ File .md di Termux akan tertimpa.", name)).await?;
                match do_rsync(&mat.vault_path, &mat.termux_path).await {
                    Ok(r) => { bot.send_message(msg.chat.id, format!("✅ Sync dari Obsidian berhasil\n{}", r)).await?; }
                    Err(e) => { bot.send_message(msg.chat.id, format!("❌ {}", e)).await?; }
                }
            } else {
                bot.send_message(msg.chat.id, "Arah harus: ke-obsidian atau dari-obsidian").await?;
            }
        }
        "/push" => {
            let name = arg1.clone();
            let pesan = arg_rest.clone();
            if name.is_empty() || pesan.is_empty() {
                bot.send_message(msg.chat.id, "Format:\n/push <nama> <pesan>\nContoh:\n/push web3-course update chapter 2").await?;
                return Ok(());
            }
            let mat_opt = { let s = state.lock().await; s.config.as_ref().unwrap().find(&name) };
            let mat = match mat_opt {
                Some(m) => m,
                None => { bot.send_message(msg.chat.id, format!("Materi '{}' tidak ditemukan.", name)).await?; return Ok(()); }
            };
            bot.send_message(msg.chat.id, format!("⏳ Push '{}'...", name)).await?;
            match do_push(&mat, &pesan).await {
                Ok(r) => { bot.send_message(msg.chat.id, r).await?; }
                Err(e) => { bot.send_message(msg.chat.id, format!("❌ {}", e)).await?; }
            }
        }
        "/pr" => {
            let name = arg1.clone();
            let judul = if arg_rest.is_empty() { format!("Belajar {}", name) } else { arg_rest.clone() };
            if name.is_empty() {
                bot.send_message(msg.chat.id, "Format:\n/pr <nama>\n/pr <nama> <judul>").await?;
                return Ok(());
            }
            let mat_opt = { let s = state.lock().await; s.config.as_ref().unwrap().find(&name) };
            let mat = match mat_opt {
                Some(m) => m,
                None => { bot.send_message(msg.chat.id, format!("Materi '{}' tidak ditemukan.", name)).await?; return Ok(()); }
            };
            bot.send_message(msg.chat.id, format!("⏳ Membuat branch baru + PR untuk '{}'...", name)).await?;
            match do_pr(&mat, &judul).await {
                Ok(r) => { bot.send_message(msg.chat.id, r).await?; }
                Err(e) => { bot.send_message(msg.chat.id, format!("❌ {}", e)).await?; }
            }
        }
        "/hapus" => {
            let name = arg1.clone();
            if name.is_empty() {
                bot.send_message(msg.chat.id, "Format:\n/hapus <nama>").await?;
                return Ok(());
            }
            let mut s = state.lock().await;
            let cfg = s.config.as_mut().unwrap();
            let before = cfg.materials.len();
            cfg.materials.retain(|m| m.name != name);
            if cfg.materials.len() == before {
                bot.send_message(msg.chat.id, format!("Materi '{}' tidak ditemukan.", name)).await?;
            } else {
                let _ = cfg.save();
                bot.send_message(msg.chat.id, format!("✅ '{}' dihapus dari daftar bot.\nFolder Termux & Vault TIDAK dihapus.", name)).await?;
            }
        }
        _ => { bot.send_message(msg.chat.id, "Perintah tidak dikenal. Ketik /help").await?; }
    }
    Ok(())
}

async fn prompt_input(prompt: &str) -> String {
    println!("{}", prompt);
    let stdin = tokio::io::stdin();
    let mut reader = BufReader::new(stdin);
    let mut line = String::new();
    let _ = reader.read_line(&mut line).await;
    line.trim().to_string()
}

async fn setup_first_time() -> BotConfig {
    println!("=== SETUP PERTAMA - LearningTry1 Bot ===");
    println!("Pastikan sudah: pkg install git gh rsync | gh auth login | termux-setup-storage");
    println!("Config di: {}", config_path().display());
    let token = prompt_input("1. Bot Token Telegram (dari @BotFather):").await;
    let allowed_str = prompt_input("2. Telegram User ID kamu (cek via @userinfobot):").await;
    let allowed: i64 = allowed_str.parse().unwrap_or(0);
    let gh_user = prompt_input("3. GitHub Username kamu:").await;
    let gh_user = if gh_user.is_empty() { get_github_username().await.unwrap_or_else(|| "user".to_string()) } else { gh_user };
    let cfg = BotConfig { telegram_token: token, allowed_user_id: allowed, github_username: gh_user, materials: vec![] };
    let _ = cfg.save();
    println!("✅ Config tersimpan.");
    cfg
}

#[tokio::main]
async fn main() {
    env_logger::init();
    let _ = std::fs::create_dir_all(base_dir());
    let _ = std::fs::create_dir_all(learn_dir());
    let cfg = match BotConfig::load() {
        Some(c) if !c.telegram_token.is_empty() && c.allowed_user_id != 0 => c,
        _ => setup_first_time().await,
    };
    println!("Bot jalan... Allowed ID: {}, GitHub: {}", cfg.allowed_user_id, cfg.github_username);
    let bot = Bot::new(cfg.telegram_token.clone());
    let state = Arc::new(Mutex::new(AppState { config: Some(cfg), pending: HashMap::new() }));
    let handler = Update::filter_message().endpoint(handle_message);
    Dispatcher::builder(bot, handler)
        .dependencies(dptree::deps![state])
        .enable_ctrlc_handler()
        .build()
        .dispatch()
        .await;
}
