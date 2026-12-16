#![cfg_attr(windows, windows_subsystem = "windows")]

use axum::{
    body::{Body, Bytes},
    extract::{DefaultBodyLimit, Request, State},
    http::{header, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
use chrono::{DateTime, Local, Utc};
use futures_util::StreamExt;
use md5::compute as md5_digest;
#[cfg(windows)]
use portable_pty::{native_pty_system, Child as PtyChild, CommandBuilder, PtySize};
use qrcodegen::{QrCode, QrCodeEcc};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
#[cfg(windows)]
use std::collections::HashSet;
#[cfg(windows)]
use std::io::Write as StdWrite;
#[cfg(windows)]
use std::io::{Seek, SeekFrom};
#[cfg(windows)]
use std::sync::Mutex as StdMutex;
use std::{
    collections::{HashMap, VecDeque},
    fs,
    io::Read,
    net::SocketAddr,
    path::{Component, Path, PathBuf},
    process::{Command as StdCommand, Stdio},
    sync::Arc,
    time::{Duration, SystemTime},
};
use sysinfo::{Disks, Pid, ProcessesToUpdate, System};
#[cfg(windows)]
use tokio::sync::mpsc;
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream, UdpSocket},
    process::{Child, ChildStdin, Command},
    sync::{oneshot, Mutex, Semaphore},
    task::JoinSet,
};
use tower_http::services::ServeDir;
use zip::{write::SimpleFileOptions, CompressionMethod, ZipArchive, ZipWriter};

const APP_VERSION: &str = "0.11.16";
const MCJARS_API: &str = "https://mcjars.app/api/v2/builds";

const MAX_LOGS: usize = 5_000;
const MAX_SERVER_JAR_BYTES: usize = 256 * 1024 * 1024;
const MAX_SERVER_EXPORT_BYTES: u64 = 32 * 1024 * 1024 * 1024;
const MAX_SERVER_EXPORT_UNCOMPRESSED: u64 = 64 * 1024 * 1024 * 1024;
const MAX_SERVER_EXPORT_ENTRIES: usize = 250_000;
const STOP_TIMEOUT: Duration = Duration::from_secs(30);
const PACK_DOWNLOAD_CONCURRENCY: usize = 4;
const PACK_INSTALL_TIMEOUT: Duration = Duration::from_secs(900);

/// Id do Minecraft no CurseForge.
const CF_GAME_ID: &str = "432";

/// Classes usadas pelo catálogo do CurseForge.
const CF_CLASS_MODS: &str = "6";
const CF_CLASS_PLUGINS: &str = "5";
const CF_CLASS_MODPACKS: &str = "4471";

/// API oficial do CurseForge. Exige uma chave de API no cabeçalho `x-api-key`.
const CF_OFFICIAL_BASE: &str = "https://api.curseforge.com/v1";

/// Proxy público que expõe o mesmo contrato da API v1 do CurseForge, sem exigir chave.
const CF_PROXY_BASE: &str = "https://api.curse.tools/v1/cf";

type ApiErr = (StatusCode, Json<Value>);
type ApiResult = Result<Json<View>, ApiErr>;

fn err(code: StatusCode, msg: impl Into<String>) -> ApiErr {
    (code, Json(json!({ "error": msg.into() })))
}

// ───────────────────────── Configuração ─────────────────────────

#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
struct E4allConfig {
    minecraft_dir: String,
    use_broker: bool,
    broker_url: String,
    relay_host: String,
    relay_port: u32,
    restore_dedicated_commands: bool,
    use_whitelist: bool,
    host_enabled: bool,
    prevent_pause_while_hosting: bool,
    dialtone_host_enabled: bool,
    dialtone_player_enabled: bool,
    dialtone_relay_map: String,
    dialtone_sanitize_ticket: bool,
    reconnect_max_attempts: u32,
    reconnect_base_delay_seconds: u32,
    keepalive_interval_seconds: u32,
    login_ready_timeout_ms: u32,
    relay_connect_timeout_ms: u32,
    offline_mode: bool,
    hide_domain_in_chat: bool,
    voice_p2p_enabled: bool,
    use_e4all: bool,
}

fn default_e4all_fields() -> E4allConfig {
    E4allConfig {
        minecraft_dir: default_minecraft_dir(),
        use_broker: true,
        broker_url: "https://broker.e4mc.link/getBestRelay".into(),
        relay_host: "test.e4mc.link".into(),
        relay_port: 25575,
        restore_dedicated_commands: true,
        use_whitelist: false,
        host_enabled: true,
        prevent_pause_while_hosting: true,
        dialtone_host_enabled: true,
        dialtone_player_enabled: true,
        dialtone_relay_map: "https://natives.e4mc.link/relaymap.json".into(),
        dialtone_sanitize_ticket: true,
        reconnect_max_attempts: 5,
        reconnect_base_delay_seconds: 2,
        keepalive_interval_seconds: 15,
        login_ready_timeout_ms: 15000,
        relay_connect_timeout_ms: 15000,
        offline_mode: false,
        hide_domain_in_chat: false,
        voice_p2p_enabled: true,
        use_e4all: true,
    }
}

impl Default for E4allConfig {
    fn default() -> Self {
        default_e4all_fields()
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(default)]
struct TerrariaWorldConfig {
    name: String,
    size: String,
    difficulty: String,
    seed: String,
    world_path: String,
    max_players: u16,
    port: u16,
    password: String,
    motd: String,
    upnp: bool,
    secure: bool,
}

impl Default for TerrariaWorldConfig {
    fn default() -> Self {
        Self {
            name: "ShadowPainel".into(),
            size: "small".into(),
            difficulty: "classic".into(),
            seed: String::new(),
            world_path: "Worlds/ShadowPainel.wld".into(),
            max_players: 8,
            port: 7777,
            password: String::new(),
            motd: String::new(),
            upnp: false,
            secure: true,
        }
    }
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
struct Config {
    server_name: String,
    #[serde(default = "default_server_kind")]
    kind: String,
    version: String,
    loader: String,
    #[serde(default)]
    base_loader: String,
    server_dir: String,
    memory_limit_gb: u64,
    java_path: String,
    #[serde(default = "default_true")]
    auto_backup: bool,
    curseforge_api_key: String,
    e4all: E4allConfig,
    terraria_world: TerrariaWorldConfig,
}

fn default_true() -> bool {
    true
}

fn default_server_kind() -> String {
    "minecraft".into()
}

impl Default for Config {
    fn default() -> Self {
        let java_path = std::env::var("JAVA_HOME")
            .map(|p| format!("{p}/bin/java"))
            .unwrap_or_else(|_| "java".into());
        Self {
            server_name: "Sobrevivência principal".into(),
            kind: "minecraft".into(),
            version: "1.21.1".into(),
            loader: "vanilla".into(),
            base_loader: String::new(),
            server_dir: "~/Minecraft/MeuServidor".into(),
            memory_limit_gb: 4,
            java_path,
            auto_backup: true,
            curseforge_api_key: String::new(),
            e4all: E4allConfig::default(),
            terraria_world: TerrariaWorldConfig::default(),
        }
    }
}

fn home_dir() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        std::env::var_os("USERPROFILE")
            .or_else(|| std::env::var_os("HOME"))
            .map(PathBuf::from)
    }
    #[cfg(not(windows))]
    {
        std::env::var_os("HOME")
            .or_else(|| std::env::var_os("USERPROFILE"))
            .map(PathBuf::from)
    }
}

fn expand(path: &str) -> PathBuf {
    let path = path.trim().trim_matches('"');
    let expanded = if path == "~" {
        home_dir().unwrap_or_else(|| PathBuf::from("."))
    } else if let Some(rest) = path.strip_prefix("~/").or_else(|| path.strip_prefix("~\\")) {
        home_dir()
            .map(|home| home.join(rest))
            .unwrap_or_else(|| PathBuf::from(path))
    } else {
        PathBuf::from(path)
    };
    if expanded.is_absolute() {
        expanded
    } else {
        std::env::current_dir()
            .map(|current| current.join(&expanded))
            .unwrap_or(expanded)
    }
}

fn resolved_directory(path: &Path) -> std::io::Result<PathBuf> {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()?.join(path)
    };
    let canonical = absolute.canonicalize()?;
    if !canonical.is_dir() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("{} não é uma pasta", canonical.display()),
        ));
    }
    Ok(canonical)
}

/// Impede que valores de placeholder ou raízes sejam usados como pasta do servidor.
/// Em especial, evita enviar `\\` ao Explorer do Windows.
fn validate_server_dir_value(value: &str) -> Result<(), String> {
    let value = value.trim();
    if value.is_empty() {
        return Err("Informe a pasta do servidor.".into());
    }
    if value.trim_matches(['\\', '/']).is_empty() || matches!(value, "." | "..") {
        return Err(
            "A pasta do servidor é inválida. Escolha uma pasta específica, como C:\\Servidores\\Terraria.".into()
        );
    }

    // C:\\ ou C:/ é a raiz da unidade, não uma pasta de instalação.
    let bytes = value.as_bytes();
    if bytes.len() == 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && matches!(bytes[2], b'\\' | b'/')
    {
        return Err(
            "Escolha uma pasta dentro da unidade, não a raiz da unidade (por exemplo, use C:\\Servidores\\Terraria).".into()
        );
    }
    Ok(())
}

// ───────────────────────── e4all.toml ─────────────────────────

fn extract_e4all_link(line: &str) -> Option<String> {
    for marker in ["Domain reassigned: ", "Domain assigned: "] {
        let Some(index) = line.find(marker) else {
            continue;
        };
        let candidate = line[index + marker.len()..].split_whitespace().next()?;
        let candidate = candidate.trim_matches(|c: char| {
            !(c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ':'))
        });
        if candidate.contains(".e4mc.link") {
            return Some(candidate.trim_end_matches('.').to_string());
        }
    }
    None
}

async fn latest_e4all_link(minecraft_dir: &str) -> Option<(String, bool)> {
    let path = expand(minecraft_dir.trim()).join("logs").join("latest.log");
    let modified = tokio::fs::metadata(&path).await.ok()?.modified().ok();
    let bytes = tokio::fs::read(path).await.ok()?;
    let start = bytes.len().saturating_sub(2 * 1024 * 1024);
    let text = String::from_utf8_lossy(&bytes[start..]);
    let mut stopped = false;
    for line in text.lines().rev() {
        if line.contains("e4all: relay session stopped") {
            stopped = true;
            continue;
        }
        if let Some(link) = extract_e4all_link(line) {
            let recent = modified
                .and_then(|time| SystemTime::now().duration_since(time).ok())
                .is_some_and(|age| age < Duration::from_secs(300));
            return Some((link, !stopped && recent));
        }
    }
    None
}

fn qr_svg(data: &str) -> Option<String> {
    let qr = QrCode::encode_text(data, QrCodeEcc::Medium).ok()?;
    let border = 4;
    let size = qr.size() + border * 2;
    let mut path = String::new();
    for y in 0..qr.size() {
        for x in 0..qr.size() {
            if qr.get_module(x, y) {
                path.push_str(&format!("M{},{}h1v1h-1z", x + border, y + border));
            }
        }
    }
    Some(
        format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {size} {size}\" shape-rendering=\"crispEdges\"><rect width=\"{size}\" height=\"{size}\" fill=\"#ffffff\"/><path d=\"{path}\" fill=\"#080a10\"/></svg>"
        )
    )
}

fn default_minecraft_dir() -> String {
    if cfg!(windows) {
        if let Ok(appdata) = std::env::var("APPDATA") {
            return format!("{appdata}\\.minecraft");
        }
    }
    if cfg!(target_os = "macos") {
        return "~/Library/Application Support/minecraft".into();
    }
    "~/.minecraft".into()
}

fn config_file(dir: &str) -> PathBuf {
    expand(dir.trim()).join("config").join("e4all.toml")
}

fn is_key(line: &str, key: &str) -> bool {
    line.trim_start()
        .strip_prefix(key)
        .map(|rest| rest.trim_start().starts_with('='))
        .unwrap_or(false)
}

fn read_raw(content: &str, key: &str) -> Option<String> {
    let line = content.lines().find(|l| is_key(l, key))?;
    let value = line.split_once('=')?.1.trim();
    if let Some(rest) = value.strip_prefix('"') {
        return rest.split_once('"').map(|(s, _)| s.to_string());
    }
    Some(value.split('#').next()?.trim().to_string())
}

fn set_value(content: &str, key: &str, rendered: &str) -> String {
    let mut found = false;
    let mut lines: Vec<String> = content
        .lines()
        .map(|l| {
            if is_key(l, key) {
                found = true;
                format!("{key} = {rendered}")
            } else {
                l.to_string()
            }
        })
        .collect();
    if !found {
        lines.push(format!("{key} = {rendered}"));
    }
    let mut out = lines.join("\n");
    out.push('\n');
    out
}

fn apply_toml(c: &mut E4allConfig, t: &str) {
    fn b(t: &str, k: &str, x: &mut bool) {
        if let Some(v) = read_raw(t, k).and_then(|v| v.parse::<bool>().ok()) {
            *x = v;
        }
    }
    fn n(t: &str, k: &str, x: &mut u32) {
        if let Some(v) = read_raw(t, k).and_then(|v| v.parse::<u32>().ok()) {
            *x = v;
        }
    }
    fn s(t: &str, k: &str, x: &mut String) {
        if let Some(v) = read_raw(t, k) {
            *x = v;
        }
    }
    b(t, "useBroker", &mut c.use_broker);
    s(t, "brokerUrl", &mut c.broker_url);
    s(t, "relayHost", &mut c.relay_host);
    n(t, "relayPort", &mut c.relay_port);
    b(
        t,
        "restoreDedicatedCommands",
        &mut c.restore_dedicated_commands,
    );
    b(t, "useWhiteList", &mut c.use_whitelist);
    b(t, "hostEnabled", &mut c.host_enabled);
    b(
        t,
        "preventPauseWhileHosting",
        &mut c.prevent_pause_while_hosting,
    );
    b(t, "dialtoneHostEnabled", &mut c.dialtone_host_enabled);
    b(t, "dialtonePlayerEnabled", &mut c.dialtone_player_enabled);
    s(t, "dialtoneRelayMap", &mut c.dialtone_relay_map);
    b(t, "dialtoneSanitizeTicket", &mut c.dialtone_sanitize_ticket);
    n(t, "reconnectMaxAttempts", &mut c.reconnect_max_attempts);
    n(
        t,
        "reconnectBaseDelaySeconds",
        &mut c.reconnect_base_delay_seconds,
    );
    n(
        t,
        "keepaliveIntervalSeconds",
        &mut c.keepalive_interval_seconds,
    );
    n(t, "loginReadyTimeoutMs", &mut c.login_ready_timeout_ms);
    n(t, "relayConnectTimeoutMs", &mut c.relay_connect_timeout_ms);
    b(t, "offlineMode", &mut c.offline_mode);
    b(t, "hideDomainInChat", &mut c.hide_domain_in_chat);
    b(t, "voiceP2PEnabled", &mut c.voice_p2p_enabled);
    b(t, "useE4all", &mut c.use_e4all);
}

fn toml_pairs(c: &E4allConfig) -> Vec<(&'static str, String)> {
    let q = |s: &str| format!("\"{s}\"");
    vec![
        ("useBroker", c.use_broker.to_string()),
        ("brokerUrl", q(&c.broker_url)),
        ("relayHost", q(&c.relay_host)),
        ("relayPort", c.relay_port.to_string()),
        (
            "restoreDedicatedCommands",
            c.restore_dedicated_commands.to_string(),
        ),
        ("useWhiteList", c.use_whitelist.to_string()),
        ("hostEnabled", c.host_enabled.to_string()),
        (
            "preventPauseWhileHosting",
            c.prevent_pause_while_hosting.to_string(),
        ),
        ("dialtoneHostEnabled", c.dialtone_host_enabled.to_string()),
        (
            "dialtonePlayerEnabled",
            c.dialtone_player_enabled.to_string(),
        ),
        ("dialtoneRelayMap", q(&c.dialtone_relay_map)),
        (
            "dialtoneSanitizeTicket",
            c.dialtone_sanitize_ticket.to_string(),
        ),
        ("reconnectMaxAttempts", c.reconnect_max_attempts.to_string()),
        (
            "reconnectBaseDelaySeconds",
            c.reconnect_base_delay_seconds.to_string(),
        ),
        (
            "keepaliveIntervalSeconds",
            c.keepalive_interval_seconds.to_string(),
        ),
        ("loginReadyTimeoutMs", c.login_ready_timeout_ms.to_string()),
        (
            "relayConnectTimeoutMs",
            c.relay_connect_timeout_ms.to_string(),
        ),
        ("offlineMode", c.offline_mode.to_string()),
        ("hideDomainInChat", c.hide_domain_in_chat.to_string()),
        ("voiceP2PEnabled", c.voice_p2p_enabled.to_string()),
        ("useE4all", c.use_e4all.to_string()),
    ]
}

fn load_e4all(dir: &str) -> E4allConfig {
    let mut cfg = default_e4all_fields();
    cfg.minecraft_dir = dir.trim().to_string();
    if let Ok(content) = fs::read_to_string(config_file(dir)) {
        apply_toml(&mut cfg, &content);
    }
    cfg
}

fn write_e4all_toml(cfg: &E4allConfig) -> Result<PathBuf, String> {
    let path = config_file(&cfg.minecraft_dir);
    let mut content = fs::read_to_string(&path).unwrap_or_default();
    for (key, value) in toml_pairs(cfg) {
        content = set_value(&content, key, &value);
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Não foi possível criar a pasta config: {e}"))?;
    }
    fs::write(&path, content)
        .map_err(|e| format!("Não foi possível gravar {}: {e}", path.display()))?;
    Ok(path)
}

fn safe(s: &str) -> bool {
    !s.is_empty() && !s.chars().any(|c| c.is_control() || c == '"' || c == '\\')
}

fn in_range(name: &str, v: u32, min: u32, max: u32) -> Result<(), String> {
    if v < min || v > max {
        return Err(format!("{name} deve estar entre {min} e {max}"));
    }
    Ok(())
}

fn validate_e4all_fields(c: &E4allConfig) -> Result<(), String> {
    if c.minecraft_dir.trim().is_empty() {
        return Err("Informe a pasta do Minecraft".into());
    }
    for (name, url) in [
        ("URL do broker", &c.broker_url),
        ("URL do mapa de relays", &c.dialtone_relay_map),
    ] {
        if !safe(url) || !(url.starts_with("http://") || url.starts_with("https://")) {
            return Err(format!("{name} inválida (use http:// ou https://)"));
        }
    }
    if !safe(&c.relay_host) || c.relay_host.contains(char::is_whitespace) {
        return Err("Host do relay inválido".into());
    }
    in_range("Porta do relay", c.relay_port, 1, 65535)?;
    in_range("Tentativas de reconexão", c.reconnect_max_attempts, 0, 100)?;
    in_range(
        "Atraso inicial de reconexão (s)",
        c.reconnect_base_delay_seconds,
        1,
        3600,
    )?;
    in_range("Keepalive (s)", c.keepalive_interval_seconds, 1, 3600)?;
    in_range(
        "Tempo de espera do login (ms)",
        c.login_ready_timeout_ms,
        0,
        600_000,
    )?;
    in_range(
        "Tempo de conexão ao relay (ms)",
        c.relay_connect_timeout_ms,
        100,
        600_000,
    )?;
    Ok(())
}

// ───────────────────────── Verificação do e4all.toml ─────────────────────────

#[derive(Serialize, Clone)]
struct E4allStatus {
    dir_exists: bool,
    config_exists: bool,
    config_path: String,
    level: String,
    message: String,
}

fn detect_status(dir_str: &str) -> E4allStatus {
    let dir = expand(dir_str.trim());
    let cfg_path = dir.join("config").join("e4all.toml");
    let dir_exists = dir.is_dir();
    let config_exists = cfg_path.is_file();
    let (level, message) = if !dir_exists {
        (
            "error",
            format!(
                "Pasta '{}' não encontrada. Aponte para a instância correta do Minecraft.",
                dir.display()
            ),
        )
    } else if config_exists {
        (
            "ok",
            "e4all.toml encontrado. As configurações podem ser lidas e salvas abaixo.".into(),
        )
    } else {
        (
            "warn",
            "e4all.toml não encontrado. Salve as configurações para criar o arquivo.".into(),
        )
    };
    E4allStatus {
        dir_exists,
        config_exists,
        config_path: cfg_path.display().to_string(),
        level: level.into(),
        message,
    }
}

// ───────────────────────── Auto-descoberta de launchers ─────────────────────────

#[derive(Serialize, Clone)]
struct LauncherCandidate {
    label: String,
    path: String,
    exists: bool,
    config_exists: bool,
}

fn known_launcher_dirs() -> Vec<(String, PathBuf)> {
    let home = home_dir().unwrap_or_else(|| PathBuf::from("."));
    let mut paths = Vec::new();
    let mut add = |label: String, path: PathBuf| {
        if path.is_dir() {
            paths.push((label, path));
        }
    };

    add("Launcher oficial".into(), home.join(".minecraft"));
    if let Ok(appdata) = std::env::var("APPDATA") {
        add(
            "Launcher oficial (AppData)".into(),
            PathBuf::from(appdata).join(".minecraft"),
        );
    }

    let prism_roots = [
        home.join(".local")
            .join("share")
            .join("PrismLauncher")
            .join("instances"),
        home.join("Library")
            .join("Application Support")
            .join("PrismLauncher")
            .join("instances"),
        PathBuf::from(std::env::var("APPDATA").unwrap_or_default())
            .join("PrismLauncher")
            .join("instances"),
    ];
    for root in prism_roots {
        if let Ok(entries) = fs::read_dir(root) {
            for entry in entries.flatten() {
                let path = entry.path().join(".minecraft");
                add(
                    format!("Prism: {}", entry.file_name().to_string_lossy()),
                    path,
                );
            }
        }
    }

    let curseforge_roots = [
        home.join("Documents")
            .join("curseforge")
            .join("minecraft")
            .join("Instances"),
        home.join("curseforge").join("minecraft").join("Instances"),
    ];
    for root in curseforge_roots {
        if let Ok(entries) = fs::read_dir(root) {
            for entry in entries.flatten() {
                let path = entry.path();
                add(
                    format!("CurseForge: {}", entry.file_name().to_string_lossy()),
                    path,
                );
            }
        }
    }
    paths
}

fn scan_e4all_configs() -> Vec<LauncherCandidate> {
    known_launcher_dirs()
        .into_iter()
        .filter_map(|(label, path)| {
            let config_exists = path.join("config").join("e4all.toml").is_file();
            config_exists.then(|| LauncherCandidate {
                label: label.to_string(),
                path: path.display().to_string(),
                exists: true,
                config_exists,
            })
        })
        .collect()
}

async fn e4all_scan() -> Json<Vec<LauncherCandidate>> {
    Json(scan_e4all_configs())
}

fn scan_terraria_launchers() -> Vec<LauncherCandidate> {
    let home = home_dir().unwrap_or_else(|| PathBuf::from("."));
    let mut roots = vec![
        home.join(".steam/steam/steamapps/common/Terraria"),
        home.join(".local/share/Steam/steamapps/common/Terraria"),
        home.join("Library/Application Support/Steam/steamapps/common/Terraria"),
        home.join("Library/Application Support/Terraria"),
    ];
    if let Ok(appdata) = std::env::var("APPDATA") {
        roots.push(PathBuf::from(appdata.clone()).join("Terraria"));
        roots.push(PathBuf::from(appdata).join(r"..\Local\Terraria"));
    }
    if let Ok(program_files) = std::env::var("PROGRAMFILES(X86)") {
        roots.push(PathBuf::from(program_files).join("Steam/steamapps/common/Terraria"));
    }
    let mut out = Vec::new();
    for root in roots {
        for relative in terraria_native_candidates() {
            let path = root.join(relative);
            if path.is_file() {
                out.push(LauncherCandidate {
                    label: format!("Terraria ({})", terraria_platform_label()),
                    path: path.display().to_string(),
                    exists: true,
                    config_exists: false,
                });
            }
        }
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out.dedup_by(|a, b| a.path == b.path);
    out
}

async fn get_terraria_world_config(
    State(app): State<AppState>,
) -> Result<Json<TerrariaWorldConfig>, ApiErr> {
    Ok(Json(app.0.lock().await.cfg.terraria_world.clone()))
}

async fn save_terraria_world_config(
    State(app): State<AppState>,
    Json(config): Json<TerrariaWorldConfig>,
) -> Result<Json<TerrariaWorldConfig>, ApiErr> {
    validate_terraria_world_config(&config)
        .map_err(|message| err(StatusCode::BAD_REQUEST, message))?;
    let mut i = app.0.lock().await;
    i.cfg.terraria_world = config.clone();
    i.persist().await.map_err(|e| {
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Falha ao salvar configuração Terraria: {e}"),
        )
    })?;
    Ok(Json(config))
}

async fn terraria_worlds(State(app): State<AppState>) -> Json<Vec<Value>> {
    let dir = expand(&app.0.lock().await.cfg.server_dir);
    Json(list_terraria_worlds(&dir))
}

async fn terraria_scan() -> Json<Vec<LauncherCandidate>> {
    Json(scan_terraria_launchers())
}

// ───────────────────────── Helpers de servidor ─────────────────────────

fn server_port(dir: &std::path::Path) -> u16 {
    std::fs::read_to_string(dir.join("server.properties"))
        .ok()
        .and_then(|contents| {
            contents.lines().find_map(|line| {
                let (key, value) = line.split_once('=')?;
                (key.trim() == "server-port")
                    .then(|| value.trim().parse().ok())
                    .flatten()
            })
        })
        .unwrap_or(25565)
}

fn config_path() -> PathBuf {
    if let Ok(p) = std::env::var("SHADOWPAINEL_CONFIG") {
        return p.into();
    }
    home_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join(".shadowpainel")
        .join("config.json")
}

async fn load_config(path: &PathBuf) -> Config {
    match tokio::fs::read_to_string(path).await {
        Ok(s) => serde_json::from_str(&s).unwrap_or_default(),
        Err(_) => Config::default(),
    }
}

fn profiles_path(cfg_path: &Path) -> PathBuf {
    cfg_path
        .parent()
        .unwrap_or_else(|| std::path::Path::new("."))
        .join("servers.json")
}

async fn load_profiles(cfg_path: &Path, current: &Config) -> Vec<Config> {
    let path = profiles_path(cfg_path);
    if let Ok(data) = tokio::fs::read_to_string(path).await {
        if let Ok(items) = serde_json::from_str::<Vec<Config>>(&data) {
            if !items.is_empty() {
                return items;
            }
        }
    }
    let current_dir = expand(&current.server_dir);
    if current_dir.join("server.jar").is_file()
        || current_dir.join("fabric-server-launch.jar").is_file()
        || current_dir.join("server.properties").is_file()
        || current_dir.join("eula.txt").is_file()
    {
        vec![current.clone()]
    } else {
        Vec::new()
    }
}

fn java_major_for_version(version: &str) -> u32 {
    let parts: Vec<u32> = version
        .split(|c: char| !c.is_ascii_digit())
        .filter(|part| !part.is_empty())
        .filter_map(|part| part.parse().ok())
        .collect();
    match parts.first() {
        Some(1) => {
            let minor = parts.get(1).copied().unwrap_or(21);
            let patch = parts.get(2).copied().unwrap_or(0);
            if minor >= 21 || (minor == 20 && patch >= 5) {
                21
            } else if minor >= 17 {
                17
            } else {
                8
            }
        }
        Some(year) if *year >= 26 => 25,
        _ => 21,
    }
}

fn java_runtimes_dir() -> PathBuf {
    home_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join(".shadowpainel")
        .join("java")
}

fn find_java_binary(root: &Path) -> Option<PathBuf> {
    let wanted = if cfg!(windows) { "java.exe" } else { "java" };
    let mut queue = VecDeque::from([(root.to_path_buf(), 0usize)]);
    while let Some((dir, depth)) = queue.pop_front() {
        if depth > 8 || !dir.is_dir() {
            continue;
        }
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                queue.push_back((path, depth + 1));
            } else if path.file_name().and_then(|name| name.to_str()) == Some(wanted)
                && path
                    .parent()
                    .and_then(|parent| parent.file_name())
                    .and_then(|name| name.to_str())
                    == Some("bin")
            {
                return Some(path);
            }
        }
    }
    None
}

fn managed_java_path(major: u32) -> Option<PathBuf> {
    find_java_binary(&java_runtimes_dir().join(major.to_string()))
}

fn is_managed_java(path: &str) -> bool {
    expand(path).starts_with(java_runtimes_dir())
}

fn parse_java_major(output: &str) -> Option<u32> {
    let version = output.split("version \"").nth(1)?.split('"').next()?;
    let first = version.split('.').next()?.trim();
    if first == "1" {
        version.split('.').nth(1)?.parse().ok()
    } else {
        first.parse().ok()
    }
}

async fn detect_java_major(path: &str) -> Option<u32> {
    let mut command = Command::new(path);
    command.arg("-version");
    let output = tokio::time::timeout(Duration::from_secs(6), command.output())
        .await
        .ok()?
        .ok()?;
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stderr),
        String::from_utf8_lossy(&output.stdout)
    );
    parse_java_major(&text)
}

fn adoptium_os() -> &'static str {
    if cfg!(windows) {
        "windows"
    } else if cfg!(target_os = "macos") {
        "mac"
    } else {
        "linux"
    }
}

fn adoptium_arch() -> &'static str {
    match std::env::consts::ARCH {
        "x86_64" => "x64",
        "aarch64" => "aarch64",
        "x86" => "x86",
        "arm" => "arm",
        other => other,
    }
}

async fn install_managed_java(major: u32) -> Result<PathBuf, ApiErr> {
    if let Some(path) = managed_java_path(major) {
        return Ok(path);
    }
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(300))
        .build()
        .map_err(|e| {
            err(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Falha no cliente HTTP: {e}"),
            )
        })?;
    let manifest_url = format!(
        "https://api.adoptium.net/v3/assets/latest/{major}/hotspot?architecture={}&image_type=jre&os={}&vendor=eclipse",
        adoptium_arch(),
        adoptium_os()
    );
    let data: Value = client
        .get(&manifest_url)
        .header("User-Agent", format!("ShadowPainel/{APP_VERSION}"))
        .send()
        .await
        .map_err(|e| {
            err(
                StatusCode::BAD_GATEWAY,
                format!("Falha ao consultar o Java: {e}"),
            )
        })?
        .error_for_status()
        .map_err(|e| {
            err(
                StatusCode::BAD_GATEWAY,
                format!("Adoptium retornou erro: {e}"),
            )
        })?
        .json()
        .await
        .map_err(|e| {
            err(
                StatusCode::BAD_GATEWAY,
                format!("Resposta inválida do Adoptium: {e}"),
            )
        })?;
    let package = data
        .as_array()
        .and_then(|items| items.first())
        .and_then(|item| item.get("binary"))
        .and_then(|binary| binary.get("package"))
        .ok_or_else(|| {
            err(
                StatusCode::NOT_FOUND,
                format!("Java {major} não disponível para esta plataforma."),
            )
        })?;
    let link = package
        .get("link")
        .and_then(Value::as_str)
        .ok_or_else(|| err(StatusCode::BAD_GATEWAY, "Link do Java ausente."))?;
    let name = package
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or("java-runtime.zip");
    let expected = package.get("checksum").and_then(Value::as_str);
    let bytes = client
        .get(link)
        .header("User-Agent", format!("ShadowPainel/{APP_VERSION}"))
        .send()
        .await
        .map_err(|e| {
            err(
                StatusCode::BAD_GATEWAY,
                format!("Falha ao baixar o Java: {e}"),
            )
        })?
        .error_for_status()
        .map_err(|e| {
            err(
                StatusCode::BAD_GATEWAY,
                format!("Download do Java rejeitado: {e}"),
            )
        })?
        .bytes()
        .await
        .map_err(|e| err(StatusCode::BAD_GATEWAY, format!("Falha ao ler o Java: {e}")))?;
    if let Some(expected) = expected {
        let actual = format!("{:x}", Sha256::digest(&bytes));
        if !actual.eq_ignore_ascii_case(expected) {
            return Err(err(
                StatusCode::BAD_GATEWAY,
                "O arquivo do Java chegou corrompido. Tente novamente.",
            ));
        }
    }
    let root = java_runtimes_dir();
    tokio::fs::create_dir_all(&root).await.map_err(|e| {
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Falha ao preparar a pasta do Java: {e}"),
        )
    })?;
    let archive = root.join(format!(".{major}-{name}"));
    let target = root.join(major.to_string());
    let _ = tokio::fs::remove_dir_all(&target).await;
    let _ = tokio::fs::remove_file(&archive).await;
    tokio::fs::write(&archive, &bytes).await.map_err(|e| {
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Falha ao salvar o Java: {e}"),
        )
    })?;
    tokio::fs::create_dir_all(&target).await.map_err(|e| {
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Falha ao criar a pasta do Java: {e}"),
        )
    })?;
    let is_zip = name.ends_with(".zip");
    if is_zip {
        let archive_copy = archive.clone();
        let target_copy = target.clone();
        tokio::task::spawn_blocking(move || {
            extract_zip_blocking(archive_copy, target_copy, Vec::new())
        })
        .await
        .map_err(|e| {
            err(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Falha ao extrair o Java: {e}"),
            )
        })?
        .map_err(|e| {
            let _ = std::fs::remove_dir_all(&target);
            err(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Falha ao extrair o Java: {e}"),
            )
        })?;
    } else {
        let status = tokio::time::timeout(
            Duration::from_secs(180),
            tokio::process::Command::new("tar")
                .arg("-xzf")
                .arg(&archive)
                .arg("-C")
                .arg(&target)
                .status(),
        )
        .await
        .map_err(|_| {
            err(
                StatusCode::GATEWAY_TIMEOUT,
                "A extração do Java demorou demais. Tente novamente.",
            )
        })?
        .map_err(|e| {
            err(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Falha ao extrair o Java: {e}"),
            )
        })?;
        if !status.success() {
            return Err(err(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Falha ao extrair o arquivo do Java.",
            ));
        }
    }
    let _ = tokio::fs::remove_file(&archive).await;
    find_java_binary(&target).ok_or_else(|| {
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            "O Java foi baixado, mas o executável não foi encontrado.",
        )
    })
}

fn eula_accepted(dir: &Path) -> bool {
    fs::read_to_string(dir.join("eula.txt"))
        .ok()
        .is_some_and(|contents| {
            contents
                .lines()
                .any(|line| line.trim().eq_ignore_ascii_case("eula=true"))
        })
}

#[derive(Clone, Debug)]
enum Launch {
    Jar(String),
    Args(String),
    Native(String),
}

fn first_dir_entry(dir: &Path, predicate: impl Fn(&str) -> bool) -> Option<String> {
    fs::read_dir(dir).ok()?.flatten().find_map(|entry| {
        let name = entry.file_name().to_string_lossy().into_owned();
        (entry.path().is_dir() && predicate(&name)).then_some(name)
    })
}

fn terraria_platform_label() -> &'static str {
    if cfg!(windows) {
        "Windows"
    } else if cfg!(target_os = "macos") {
        "macOS"
    } else if cfg!(target_os = "linux") {
        "Linux"
    } else {
        "este sistema"
    }
}

fn terraria_native_candidates() -> &'static [&'static str] {
    if cfg!(windows) {
        &["TerrariaServer.exe"]
    } else if cfg!(target_os = "macos") {
        &[
            "Terraria Server.app/Contents/MacOS/TerrariaServer.bin.osx",
            "TerrariaServer.bin.osx",
        ]
    } else if cfg!(target_os = "linux") {
        &["TerrariaServer.bin.x86_64"]
    } else {
        &[]
    }
}

fn terraria_tmodloader_candidates() -> &'static [&'static str] {
    if cfg!(windows) {
        &["start-tModLoaderServer.bat"]
    } else if cfg!(target_os = "macos") {
        &["start-tModLoaderServer.sh"]
    } else if cfg!(target_os = "linux") {
        &["start-tModLoaderServer.sh", "tModLoaderServer"]
    } else {
        &[]
    }
}

fn validate_terraria_world_config(config: &TerrariaWorldConfig) -> Result<(), String> {
    if config.name.trim().is_empty()
        || config.name.len() > 128
        || config.name.contains(['\n', '\r'])
    {
        return Err("O nome do mundo deve ter entre 1 e 128 caracteres.".into());
    }
    if !matches!(config.size.as_str(), "small" | "medium" | "large") {
        return Err("Tamanho inválido: use small, medium ou large.".into());
    }
    if !matches!(
        config.difficulty.as_str(),
        "classic" | "expert" | "master" | "journey"
    ) {
        return Err("Dificuldade inválida: use classic, expert, master ou journey.".into());
    }
    if config.world_path.trim().is_empty() || config.world_path.contains(['\n', '\r']) {
        return Err("Informe o caminho do arquivo .wld.".into());
    }
    if !config.world_path.to_ascii_lowercase().ends_with(".wld") {
        return Err("O caminho do mundo deve terminar em .wld.".into());
    }
    if config.world_path.contains("..") {
        return Err("O caminho do mundo não pode conter ..".into());
    }
    in_range("Jogadores", config.max_players as u32, 1, 255)?;
    in_range("Porta", config.port as u32, 1, 65535)?;
    if config.seed.len() > 128
        || config.seed.contains(['\n', '\r'])
        || config.password.contains(['\n', '\r'])
        || config.motd.contains(['\n', '\r'])
    {
        return Err(
            "Seed, senha e MOTD não podem conter quebras de linha e têm tamanho limitado.".into(),
        );
    }
    Ok(())
}

fn terraria_difficulty_number(value: &str) -> &'static str {
    match value {
        "classic" => "0",
        "expert" => "1",
        "master" => "2",
        "journey" => "3",
        _ => "0",
    }
}

fn terraria_size_number(value: &str) -> &'static str {
    match value {
        "small" => "1",
        "medium" => "2",
        "large" => "3",
        _ => "1",
    }
}

/// Grava serverconfig.txt do Terraria vanilla garantindo que ele não entre no menu
/// interativo: se o mundo existe, escreve `world=`; se não existe, escreve
/// `autocreate=` + `worldname=` + `seed=` + `difficulty=`.
fn prepare_terraria_server_config(
    dir: &Path,
    world: &TerrariaWorldConfig,
) -> Result<PathBuf, String> {
    validate_terraria_world_config(world)?;
    let worlds_dir = dir.join("Worlds");
    fs::create_dir_all(&worlds_dir)
        .map_err(|error| format!("não foi possível criar a pasta de mundos: {error}"))?;
    let world_path = dir.join(&world.world_path);
    if let Some(parent) = world_path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("não foi possível criar a pasta do mundo: {e}"))?;
    }

    let mut config = format!(
        "worldpath={}\nworldname={}\nmaxplayers={}\nport={}\nupnp={}\nsecure={}\n",
        worlds_dir.display(),
        world.name.trim(),
        world.max_players,
        world.port,
        if world.upnp { 1 } else { 0 },
        if world.secure { 1 } else { 0 }
    );
    if !world.password.is_empty() {
        config.push_str(&format!("password={}\n", world.password));
    }
    if !world.motd.is_empty() {
        config.push_str(&format!("motd={}\n", world.motd));
    }

    if world_path.is_file() {
        // Mundo existe: carrega direto, sem menu
        config = format!("world={}\n{config}", world_path.display());
    } else {
        // Mundo não existe: autocria e inicia direto, sem menu
        config.push_str(&format!(
            "autocreate={}\nworldname={}\nseed={}\ndifficulty={}\n",
            terraria_size_number(&world.size),
            world.name.trim(),
            world.seed.trim(),
            terraria_difficulty_number(&world.difficulty)
        ));
    }

    let config_path = dir.join("serverconfig.txt");
    fs::write(&config_path, config)
        .map_err(|error| format!("não foi possível gravar a configuração do Terraria: {error}"))?;
    Ok(config_path)
}

fn list_terraria_worlds(dir: &Path) -> Vec<Value> {
    let root = dir.join("Worlds");
    let mut worlds = fs
        ::read_dir(root)
        .ok()
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            (
                path
                    .extension()
                    .and_then(|v| v.to_str())
                    .is_some_and(|v| v.eq_ignore_ascii_case("wld")) && path.is_file()
            ).then(
                ||
                    json!({"name": path.file_stem().and_then(|v| v.to_str()).unwrap_or_default(), "path": path.display().to_string()})
            )
        })
        .collect::<Vec<_>>();
    worlds.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
    worlds
}

fn terraria_launcher_error(loader: &str) -> String {
    let architecture = std::env::consts::ARCH;
    if !cfg!(windows) && !cfg!(target_os = "macos") && !cfg!(target_os = "linux") {
        return format!(
            "Terraria {loader} não possui launcher oficial para {}.",
            terraria_platform_label()
        );
    }
    if cfg!(target_arch = "aarch64") && loader == "terraria-tmodloader" {
        return format!(
            "O tModLoader não oferece servidor dedicado oficial para ARM64 ({architecture}) no {}. Use uma versão x86_64/amd64.",
            terraria_platform_label()
        );
    }
    format!(
        "O pacote Terraria {loader} não contém um launcher compatível com {} ({architecture}).",
        terraria_platform_label()
    )
}

fn steam_library_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    let mut add = |path: PathBuf| {
        if path.is_dir() && !roots.iter().any(|item| item == &path) {
            roots.push(path);
        }
    };
    if cfg!(windows) {
        for variable in ["PROGRAMFILES(X86)", "PROGRAMFILES", "LOCALAPPDATA"] {
            if let Some(value) = std::env::var_os(variable) {
                add(PathBuf::from(value).join("Steam"));
            }
        }
    } else if cfg!(target_os = "macos") {
        if let Some(home) = home_dir() {
            add(home.join("Library/Application Support/Steam"));
        }
    } else if let Some(home) = home_dir() {
        add(home.join(".steam/steam"));
        add(home.join(".steam/root"));
        add(home.join(".local/share/Steam"));
    }
    roots
}

fn steam_library_paths() -> Vec<PathBuf> {
    let mut libraries = Vec::new();
    for root in steam_library_roots() {
        libraries.push(root.join("steamapps"));
        let manifest = root.join("steamapps/libraryfolders.vdf");
        if let Ok(contents) = fs::read_to_string(manifest) {
            for line in contents.lines() {
                if let Some((_, value)) = line.split_once("\"path\"") {
                    let path = value
                        .split('"')
                        .nth(1)
                        .map(|item| item.replace("\\\\", "\\"));
                    if let Some(path) = path {
                        let steamapps = PathBuf::from(path).join("steamapps");
                        if steamapps.is_dir() && !libraries.iter().any(|item| item == &steamapps) {
                            libraries.push(steamapps);
                        }
                    }
                }
            }
        }
    }
    libraries
}

fn steam_manifest_value(apps: &Path, app_id: &str, key: &str) -> Option<String> {
    let path = apps.join(format!("appmanifest_{app_id}.acf"));
    let contents = fs::read_to_string(path).ok()?;
    contents.lines().find_map(|line| {
        let line = line.trim();
        let prefix = format!("\"{key}\"");
        if !line.starts_with(&prefix) {
            return None;
        }
        line.split('"').nth(3).map(str::to_owned)
    })
}

fn steam_game_dir(app_id: &str, names: &[&str]) -> Option<(PathBuf, String)> {
    for apps in steam_library_paths() {
        let build = steam_manifest_value(&apps, app_id, "buildid")
            .map(|id| format!("Steam build {id}"))
            .unwrap_or_else(|| "Steam (versão local)".into());
        for name in names {
            let path = apps.join("common").join(name);
            if path.is_dir() {
                let version = embedded_terraria_version(&path).unwrap_or(build);
                return Some((path, version));
            }
        }
    }
    None
}

fn embedded_terraria_version(dir: &Path) -> Option<String> {
    let candidates = [
        dir.join("TerrariaServer.exe"),
        dir.join("TerrariaServer.bin.x86_64"),
        dir.join("TerrariaServer.bin.osx"),
        dir.join("Terraria Server.app/Contents/MacOS/TerrariaServer.bin.osx"),
    ];
    for path in candidates {
        let Ok(bytes) = fs::read(path) else {
            continue;
        };
        let text = String::from_utf8_lossy(&bytes);
        for marker in ["1.4.6.", "1.4.5.", "1.4.4.", "1.4.3."] {
            if let Some(start) = text.find(marker) {
                let version: String = text[start..]
                    .chars()
                    .take_while(|c| c.is_ascii_digit() || *c == '.')
                    .collect();
                if version.matches('.').count() >= 2 {
                    return Some(version);
                }
            }
        }
    }
    None
}

#[derive(Serialize)]
struct TerrariaSteamInfo {
    terraria_installed: bool,
    tmodloader_installed: bool,
    terraria_path: Option<String>,
    tmodloader_path: Option<String>,
    terraria_version: Option<String>,
    tmodloader_version: Option<String>,
    workshop_url: String,
}

async fn terraria_steam() -> Result<Json<TerrariaSteamInfo>, ApiErr> {
    let terraria = steam_game_dir("105600", &["Terraria", "terraria"]);
    let tmodloader = steam_game_dir("1281930", &["tModLoader", "tModLoader"]);
    Ok(Json(TerrariaSteamInfo {
        terraria_installed: terraria.is_some(),
        tmodloader_installed: tmodloader.is_some(),
        terraria_path: terraria
            .as_ref()
            .map(|(path, _)| path.display().to_string()),
        tmodloader_path: tmodloader
            .as_ref()
            .map(|(path, _)| path.display().to_string()),
        terraria_version: terraria.map(|(_, version)| version),
        tmodloader_version: tmodloader.map(|(_, version)| version),
        workshop_url: "https://steamcommunity.com/app/1281930/workshop/".into(),
    }))
}

#[derive(Deserialize)]
struct TerrariaWorkshopSearchRequest {
    query: String,
    #[serde(default = "default_workshop_page")]
    page: u32,
}

fn default_workshop_page() -> u32 {
    1
}

#[derive(Serialize)]
struct TerrariaWorkshopItem {
    id: String,
    title: String,
    description: String,
    preview_url: Option<String>,
    url: String,
}

async fn terraria_workshop_search(
    Json(req): Json<TerrariaWorkshopSearchRequest>,
) -> Result<Json<Value>, ApiErr> {
    let query = req.query.trim();
    if query.len() < 2 || query.len() > 120 {
        return Err(err(
            StatusCode::BAD_REQUEST,
            "Digite entre 2 e 120 caracteres para pesquisar na Workshop.",
        ));
    }
    let page = req.page.clamp(1, 60);
    let body = reqwest::Client::new()
        .get("https://steamcommunity.com/workshop/browse/")
        .query(&[
            ("appid", "1281930"),
            ("searchtext", query),
            ("browsesort", "textsearch"),
            ("section", "readytouseitems"),
            ("p", &page.to_string()),
        ])
        .header("User-Agent", format!("ShadowPainel/{APP_VERSION}"))
        .send()
        .await
        .map_err(|e| err(StatusCode::BAD_GATEWAY, format!("Steam Workshop: {e}")))?
        .error_for_status()
        .map_err(|e| {
            err(
                StatusCode::BAD_GATEWAY,
                format!("Steam Workshop retornou erro: {e}"),
            )
        })?
        .text()
        .await
        .map_err(|e| {
            err(
                StatusCode::BAD_GATEWAY,
                format!("Resposta da Steam inválida: {e}"),
            )
        })?;
    let marker = "\\\"results\\\":";
    let end_marker = "],\\\"total_count\\\"";
    let start = body.find(marker).ok_or_else(|| {
        err(
            StatusCode::BAD_GATEWAY,
            "A Steam não retornou resultados legíveis.",
        )
    })? + marker.len();
    let end = body[start..]
        .find(end_marker)
        .map(|offset| start + offset + 1)
        .ok_or_else(|| {
            err(
                StatusCode::BAD_GATEWAY,
                "A Steam mudou o formato da resposta da Workshop.",
            )
        })?;
    let raw = body[start..end].replace("\\\"", "\"");
    let values: Vec<Value> = serde_json::from_str(&raw).map_err(|e| {
        err(
            StatusCode::BAD_GATEWAY,
            format!("Resultados da Workshop inválidos: {e}"),
        )
    })?;
    let items = values
        .into_iter()
        .filter_map(|item| {
            let id = item["publishedfileid"].as_str()?.to_owned();
            Some(TerrariaWorkshopItem {
                title: item["title"]
                    .as_str()
                    .unwrap_or("Mod sem título")
                    .to_owned(),
                description: item["short_description"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned(),
                preview_url: item["preview_url"].as_str().map(ToOwned::to_owned),
                url: format!("https://steamcommunity.com/sharedfiles/filedetails/?id={id}"),
                id,
            })
        })
        .collect::<Vec<_>>();
    Ok(Json(
        json!({"items": items, "page": page, "source": "Steam Workshop / tModLoader"}),
    ))
}

#[derive(Deserialize)]
struct TerrariaWorkshopInstallRequest {
    ids: Vec<String>,
}

fn steamcmd_executable() -> Option<String> {
    if let Ok(path) = std::env::var("STEAMCMD_PATH") {
        if !path.trim().is_empty() && Path::new(path.trim()).is_file() {
            return Some(path);
        }
    }
    if cfg!(windows) {
        Some("steamcmd.exe".into())
    } else {
        Some("steamcmd".into())
    }
}

fn find_tmod_workshop_files(root: &Path, output: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            find_tmod_workshop_files(&path, output);
        } else if path.extension().and_then(|value| value.to_str()) == Some("tmod") {
            output.push(path);
        }
    }
}

async fn terraria_workshop_install(
    State(app): State<AppState>,
    Json(req): Json<TerrariaWorkshopInstallRequest>,
) -> Result<Json<Value>, ApiErr> {
    let ids = req
        .ids
        .iter()
        .map(|id| id.trim())
        .filter(|id| !id.is_empty())
        .map(str::to_owned)
        .collect::<Vec<_>>();
    if ids.is_empty()
        || ids.len() > 50
        || ids
            .iter()
            .any(|id| !id.chars().all(|ch| ch.is_ascii_digit()))
    {
        return Err(err(
            StatusCode::BAD_REQUEST,
            "Informe de 1 a 50 IDs numéricos da Steam Workshop.",
        ));
    }
    let (dir, tmodloader_path) = {
        let i = app.0.lock().await;
        if i.cfg.kind != "terraria" || i.cfg.loader != "terraria-tmodloader" {
            return Err(err(
                StatusCode::BAD_REQUEST,
                "A Workshop da Steam exige um servidor Terraria com tModLoader.",
            ));
        }
        if i.status != Status::Offline {
            return Err(err(
                StatusCode::CONFLICT,
                "Pare o servidor antes de instalar mods da Workshop.",
            ));
        }
        (
            expand(&i.cfg.server_dir),
            steam_game_dir("1281930", &["tModLoader", "tModLoader"]),
        )
    };
    let mods_dir = dir.join("Mods");
    tokio::fs::create_dir_all(&mods_dir).await.map_err(|e| {
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Não foi possível criar a pasta Mods: {e}"),
        )
    })?;
    let install_path = mods_dir.join("install.txt");
    let existing = tokio::fs::read_to_string(&install_path)
        .await
        .unwrap_or_default();
    let mut all_ids = existing
        .lines()
        .map(str::trim)
        .filter(|line| line.chars().all(|ch| ch.is_ascii_digit()))
        .map(str::to_owned)
        .collect::<Vec<_>>();
    for id in &ids {
        if !all_ids.contains(id) {
            all_ids.push(id.clone());
        }
    }
    tokio::fs::write(&install_path, format!("{}\n", all_ids.join("\n")))
        .await
        .map_err(|e| {
            err(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Não foi possível salvar install.txt: {e}"),
            )
        })?;

    let Some(steamcmd) = steamcmd_executable() else {
        return Ok(Json(
            json!({"ok": true, "installed": 0, "queued": ids.len(), "message": "IDs adicionados a Mods/install.txt. Instale SteamCMD para baixar automaticamente os arquivos."}),
        ));
    };
    let workshop_root = tmodloader_path
        .and_then(|(path, _)| path.ancestors().nth(2).map(Path::to_path_buf))
        .map(|steamapps| steamapps.join("workshop/content/1281930"));
    let mut downloaded = 0usize;
    for id in &ids {
        let result = tokio::time::timeout(
            Duration::from_secs(300),
            Command::new(&steamcmd)
                .args([
                    "+login",
                    "anonymous",
                    "+workshop_download_item",
                    "1281930",
                    id,
                    "+quit",
                ])
                .output(),
        )
        .await;
        if !matches!(result, Ok(Ok(output)) if output.status.success()) {
            continue;
        }
        if let Some(root) = &workshop_root {
            let mut files = Vec::new();
            find_tmod_workshop_files(&root.join(id), &mut files);
            for file in files {
                if let Some(name) = file.file_name() {
                    if tokio::fs::copy(&file, mods_dir.join(name)).await.is_ok() {
                        downloaded += 1;
                    }
                }
            }
        }
    }
    Ok(Json(
        json!({"ok": true, "installed": downloaded, "queued": ids.len(), "message": if downloaded > 0 { format!("{downloaded} mod(s) da Workshop copiado(s) para Mods.") } else { "IDs adicionados a Mods/install.txt; o download será concluído pelo SteamCMD/tModLoader.".into() }}),
    ))
}

fn detect_launch(dir: &Path) -> Option<Launch> {
    // Prioridade máxima: tModLoader
    for native in terraria_tmodloader_candidates() {
        if dir.join(native).is_file() {
            return Some(Launch::Native((*native).into()));
        }
    }
    // Terraria vanilla
    for native in terraria_native_candidates() {
        if dir.join(native).is_file() {
            return Some(Launch::Native((*native).into()));
        }
    }
    for jar in [
        "fabric-server-launch.jar",
        "quilt-server-launch.jar",
        "server.jar",
    ] {
        if dir.join(jar).is_file() {
            return Some(Launch::Jar(jar.to_string()));
        }
    }

    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if entry.path().is_file()
                && name.ends_with(".jar")
                && !name.contains("installer")
                && !name.contains("sources")
                && [
                    "forge-",
                    "neoforge-",
                    "arclight",
                    "mohist",
                    "magma",
                    "paper-",
                    "purpur-",
                    "spigot-",
                    "folia-",
                    "pufferfish-",
                    "leaves-",
                    "leaf-",
                    "velocity-",
                    "waterfall-",
                    "bungeecord-",
                    "sponge",
                    "canvas",
                    "aspaper",
                    "legacy-fabric",
                    "legacy_fabric",
                    "loohp",
                    "nanolimbo",
                    "divinemc",
                    "youer",
                    "pluto",
                ]
                .iter()
                .any(|marker| {
                    name.to_lowercase().starts_with(marker) || name.to_lowercase().contains(marker)
                })
            {
                return Some(Launch::Jar(name));
            }
        }
    }

    let args_file = if cfg!(windows) {
        "win_args.txt"
    } else {
        "unix_args.txt"
    };
    for root in [
        dir.join("libraries")
            .join("net")
            .join("minecraftforge")
            .join("forge"),
        dir.join("libraries")
            .join("net")
            .join("neoforged")
            .join("neoforge"),
        dir.join("libraries")
            .join("net")
            .join("neoforged")
            .join("forge"),
    ] {
        if let Some(version) = first_dir_entry(&root, |_| true) {
            let args = root.join(version).join(args_file);
            if args.is_file() {
                let relative = args
                    .strip_prefix(dir)
                    .unwrap_or(&args)
                    .to_string_lossy()
                    .into_owned();
                return Some(Launch::Args(relative));
            }
        }
    }
    None
}

/// Detecta se o servidor atual é Terraria + tModLoader
#[cfg(windows)]
fn is_terraria_tmodloader(kind: &str, loader: &str) -> bool {
    kind == "terraria" && loader == "terraria-tmodloader"
}

/// Diretório de saves do tModLoader (separado do Terraria vanilla)
#[cfg(windows)]
fn tmodloader_save_dir() -> PathBuf {
    if let Ok(docs) = std::env::var("USERPROFILE") {
        return PathBuf::from(docs)
            .join("Documents")
            .join("My Games")
            .join("Terraria")
            .join("tModLoader");
    }
    home_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("My Games")
        .join("Terraria")
        .join("tModLoader")
}

/// Garante que o serverconfig.txt do tModLoader existe e aponta para o mundo correto.
/// Se o mundo já existe, escreve `world=`. Se não existe, escreve `autocreate=` +
/// `worldname=` + `seed=` + `difficulty=`. Em ambos os casos, o TerrariaServer
/// carrega/cria o mundo e inicia direto — sem entrar no menu "Choose World".
#[cfg(windows)]
fn prepare_tmodloader_config(dir: &Path, world: &TerrariaWorldConfig) -> Result<PathBuf, String> {
    validate_terraria_world_config(world)?;

    // O tModLoader usa o diretório de saves próprio, não `Worlds/` do servidor
    let save_root = tmodloader_save_dir();
    let worlds_dir = save_root.join("Worlds");
    fs::create_dir_all(&worlds_dir)
        .map_err(|e| format!("não foi possível criar pasta de mundos tModLoader: {e}"))?;

    let world_name = world.name.trim();
    let world_file = worlds_dir.join(format!("{world_name}.wld"));

    // Se world_path já aponta para um arquivo existente, respeita
    let user_world = dir.join(&world.world_path);
    let final_world = if user_world.is_file() {
        user_world.clone()
    } else {
        world_file.clone()
    };

    let mut config = String::new();

    // worldpath e worldname sempre presentes
    config.push_str(&format!("worldpath={}\n", worlds_dir.display()));
    config.push_str(&format!("worldname={world_name}\n"));

    // Se o mundo existe: carrega direto (não entra no menu)
    if final_world.is_file() {
        config.push_str(&format!("world={}\n", final_world.display()));
    } else {
        // Se não existe: autocria e inicia direto (também não entra no menu)
        config.push_str(&format!(
            "autocreate={}\nseed={}\ndifficulty={}\n",
            terraria_size_number(&world.size),
            world.seed.trim(),
            terraria_difficulty_number(&world.difficulty)
        ));
    }

    config.push_str(&format!("maxplayers={}\n", world.max_players));
    config.push_str(&format!("port={}\n", world.port));
    config.push_str(&format!("upnp={}\n", if world.upnp { 1 } else { 0 }));
    config.push_str(&format!("secure={}\n", if world.secure { 1 } else { 0 }));
    if !world.password.is_empty() {
        config.push_str(&format!("password={}\n", world.password));
    }
    if !world.motd.is_empty() {
        config.push_str(&format!("motd={}\n", world.motd));
    }

    let config_path = dir.join("serverconfig.txt");
    fs::write(&config_path, config)
        .map_err(|e| format!("não foi possível gravar serverconfig.txt: {e}"))?;
    Ok(config_path)
}

fn infer_loader(dir: &Path) -> String {
    if dir.join("fabric-server-launch.jar").is_file() {
        return "fabric".into();
    }
    if dir.join("quilt-server-launch.jar").is_file() {
        return "quilt".into();
    }
    if let Some(Launch::Args(path)) = detect_launch(dir) {
        if path.contains("neoforge") {
            return "neoforge".into();
        }
        if path.contains("minecraftforge") {
            return "forge".into();
        }
    }
    if let Some(loader) = detect_jar_loader(&dir.join("server.jar")) {
        return loader;
    }
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_lowercase();
            if name.starts_with("forge-") && name.ends_with(".jar") {
                return "forge".into();
            }
            if name.starts_with("paper-") || name == "paper.jar" {
                return "paper".into();
            }
            if name.starts_with("purpur-") || name == "purpur.jar" {
                return "purpur".into();
            }
        }
    }
    "vanilla".into()
}

fn detect_jar_loader(path: &Path) -> Option<String> {
    let file = fs::File::open(path).ok()?;
    let mut archive = ZipArchive::new(file).ok()?;
    let mut markers = Vec::new();
    for index in 0..archive.len().min(600) {
        let entry = archive.by_index(index).ok()?;
        let name = entry.name().to_ascii_lowercase();
        markers.push(name);
    }
    let joined = markers.join("\n");
    [
        ("arclight", "arclight"),
        ("mohist", "mohist"),
        ("magma", "magma"),
        ("neoforge", "neoforge"),
        ("minecraftforge", "forge"),
        ("pufferfish", "pufferfish"),
        ("purpur", "purpur"),
        ("folia", "folia"),
        ("leaves", "leaves"),
        ("spigot", "spigot"),
        ("paper", "paper"),
        ("velocity", "velocity"),
        ("waterfall", "waterfall"),
        ("bungeecord", "bungeecord"),
        ("fabric", "fabric"),
        ("quilt", "quilt"),
        ("sponge", "sponge"),
        ("canvas", "canvas"),
        ("aspaper", "aspaper"),
        ("legacy_fabric", "legacy_fabric"),
        ("legacy-fabric", "legacy_fabric"),
        ("loohp", "loohp_limbo"),
        ("nanolimbo", "nanolimbo"),
        ("divinemc", "divinemc"),
        ("youer", "youer"),
        ("pluto", "pluto"),
    ]
    .iter()
    .find_map(|(marker, loader)| joined.contains(marker).then_some((*loader).into()))
}

fn infer_minecraft_version(dir: &Path) -> Option<String> {
    let mut candidates = Vec::new();
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if let Some(rest) = name
                .strip_prefix("forge-")
                .or_else(|| name.strip_prefix("neoforge-"))
            {
                if let Some(version) = rest.strip_suffix(".jar").and_then(|v| v.split('-').next()) {
                    candidates.push(version.to_owned());
                }
            }
        }
    }
    for root in [
        dir.join("libraries/net/minecraftforge/forge"),
        dir.join("libraries/net/neoforged/neoforge"),
        dir.join("libraries/net/neoforged/forge"),
    ] {
        if let Ok(entries) = fs::read_dir(root) {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                if let Some(version) = name.split('-').next().filter(|v| v.contains('.')) {
                    candidates.push(version.to_owned());
                }
            }
        }
    }
    if let Ok(log) = fs::read_to_string(dir.join("logs/latest.log")) {
        for marker in ["Starting minecraft server version ", "Minecraft version "] {
            if let Some(version) = log
                .lines()
                .rev()
                .find_map(|line| line.split_once(marker).map(|(_, rest)| rest))
                .and_then(|rest| rest.split_whitespace().next())
                .map(|version| version.trim_matches(|c: char| !c.is_ascii_digit() && c != '.'))
                .filter(|version| !version.is_empty())
            {
                candidates.push(version.to_owned());
            }
        }
    }
    candidates
        .into_iter()
        .find(|version| version.chars().next().is_some_and(|c| c.is_ascii_digit()))
}

fn safe_pack_path(base: &Path, relative: &str) -> Option<PathBuf> {
    let rel = Path::new(relative);
    if rel.is_absolute() {
        return None;
    }
    let mut out = base.to_path_buf();
    for component in rel.components() {
        match component {
            Component::Normal(part) => out.push(part),
            Component::CurDir => {}
            _ => {
                return None;
            }
        }
    }
    (out != base).then_some(out)
}

fn safe_filename(filename: &str) -> Option<&str> {
    Path::new(filename)
        .file_name()
        .and_then(|name| name.to_str())
        .filter(|name| *name == filename && !name.is_empty())
}

fn trash_root(base: &Path) -> PathBuf {
    base.join(".shadowpainel").join("trash")
}

fn new_trash_token() -> String {
    SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos().to_string())
        .unwrap_or_else(|_| "0".into())
}

fn valid_trash_token(token: &str) -> bool {
    !token.is_empty() && token.chars().all(|c| c.is_ascii_digit())
}

fn valid_loader(loader: &str) -> bool {
    matches!(
        loader,
        "vanilla"
            | "fabric"
            | "quilt"
            | "forge"
            | "neoforge"
            | "paper"
            | "purpur"
            | "pufferfish"
            | "spigot"
            | "folia"
            | "waterfall"
            | "velocity"
            | "bungeecord"
            | "mohist"
            | "arclight"
            | "sponge"
            | "leaves"
            | "canvas"
            | "aspaper"
            | "legacy_fabric"
            | "loohp_limbo"
            | "nanolimbo"
            | "divinemc"
            | "magma"
            | "leaf"
            | "velocity_ctd"
            | "youer"
            | "pluto"
    )
}

fn mcjars_type(loader: &str) -> Option<&'static str> {
    match loader {
        "vanilla" => Some("VANILLA"),
        "paper" => Some("PAPER"),
        "pufferfish" => Some("PUFFERFISH"),
        "spigot" => Some("SPIGOT"),
        "folia" => Some("FOLIA"),
        "purpur" => Some("PURPUR"),
        "waterfall" => Some("WATERFALL"),
        "velocity" => Some("VELOCITY"),
        "fabric" => Some("FABRIC"),
        "bungeecord" => Some("BUNGEECORD"),
        "quilt" => Some("QUILT"),
        "forge" => Some("FORGE"),
        "neoforge" => Some("NEOFORGE"),
        "mohist" => Some("MOHIST"),
        "arclight" => Some("ARCLIGHT"),
        "sponge" => Some("SPONGE"),
        "leaves" => Some("LEAVES"),
        "canvas" => Some("CANVAS"),
        "aspaper" => Some("ASPAPER"),
        "legacy_fabric" => Some("LEGACY_FABRIC"),
        "loohp_limbo" => Some("LOOHP_LIMBO"),
        "nanolimbo" => Some("NANOLIMBO"),
        "divinemc" => Some("DIVINEMC"),
        "magma" => Some("MAGMA"),
        "leaf" => Some("LEAF"),
        "velocity_ctd" => Some("VELOCITY_CTD"),
        "youer" => Some("YOUER"),
        "pluto" => Some("PLUTO"),
        _ => None,
    }
}

fn is_hybrid_loader(loader: &str) -> bool {
    matches!(loader, "mohist" | "arclight" | "magma")
}

fn effective_base_loader(server_loader: &str, configured: &str) -> String {
    if !is_hybrid_loader(server_loader) {
        return server_loader.to_string();
    }
    if matches!(configured, "fabric" | "forge" | "neoforge") {
        return configured.to_string();
    }
    if server_loader == "magma" {
        return "neoforge".into();
    }
    "forge".into()
}

fn normalize_base_loader(server_loader: &str, configured: &str) -> Result<String, String> {
    let configured = configured.trim().to_ascii_lowercase();
    if configured.is_empty() {
        return Ok(String::new());
    }
    if !is_hybrid_loader(server_loader) && configured == server_loader.trim().to_ascii_lowercase() {
        return Ok(String::new());
    }
    if matches!(configured.as_str(), "fabric" | "forge" | "neoforge") {
        return Ok(configured);
    }
    Err("Loader-base inválido. Use Fabric, Forge ou NeoForge.".into())
}

fn supports_content(kind: &str, server_loader: &str, base_loader: &str) -> bool {
    let loader = effective_base_loader(server_loader, base_loader);
    match kind {
        "mods" => matches!(loader.as_str(), "fabric" | "quilt" | "forge" | "neoforge"),
        "plugins" => matches!(
            server_loader,
            "paper"
                | "purpur"
                | "pufferfish"
                | "spigot"
                | "folia"
                | "leaves"
                | "aspaper"
                | "leaf"
                | "mohist"
                | "arclight"
                | "magma"
        ),
        "datapacks" => true,
        _ => false,
    }
}

fn content_loader(kind: &str, loader: &str) -> String {
    match kind {
        "plugins" => match loader {
            "purpur" => "purpur".into(),
            _ => "paper".into(),
        },
        "datapacks" => "datapack".into(),
        _ => loader.into(),
    }
}

fn validate_content_target(
    kind: &str,
    server_loader: &str,
    base_loader: &str,
) -> Result<(), ApiErr> {
    if supports_content(kind, server_loader, base_loader) {
        Ok(())
    } else if kind == "mods" {
        Err(err(
            StatusCode::BAD_REQUEST,
            "Mods precisam de Fabric, Quilt, Forge ou NeoForge no servidor.",
        ))
    } else if kind == "plugins" {
        Err(
            err(
                StatusCode::BAD_REQUEST,
                "Plugins precisam de Paper/Purpur ou de um servidor híbrido compatível (Arclight, Magma ou Mohist)."
            )
        )
    } else {
        Err(err(StatusCode::BAD_REQUEST, "Tipo de conteúdo inválido."))
    }
}

fn content_class_id(kind: &str) -> Result<&'static str, ApiErr> {
    match kind {
        "mods" => Ok(CF_CLASS_MODS),
        "plugins" => Ok(CF_CLASS_PLUGINS),
        "modpacks" => Ok(CF_CLASS_MODPACKS),
        _ => Err(err(
            StatusCode::BAD_REQUEST,
            "Tipo de conteúdo inválido para o CurseForge.",
        )),
    }
}

fn cf_loader_type(loader: &str) -> Option<u8> {
    match loader {
        "forge" => Some(1),
        "fabric" => Some(4),
        "quilt" => Some(5),
        "neoforge" => Some(6),
        _ => None,
    }
}

fn split_loader_id(id: &str) -> Option<(String, String)> {
    let (kind, version) = id.split_once('-')?;
    let kind = match kind.to_ascii_lowercase().as_str() {
        "forge" => "forge",
        "neoforge" => "neoforge",
        "fabric" => "fabric",
        "quilt" => "quilt",
        _ => {
            return None;
        }
    };
    Some((kind.into(), version.into()))
}

// ───────────────────────── Cliente CurseForge ─────────────────────────

#[derive(Clone)]
struct CurseForge {
    http: reqwest::Client,
    base: &'static str,
    key: Option<String>,
}

impl CurseForge {
    fn new(http: &reqwest::Client, key: &str) -> Self {
        let key = key.trim();
        if key.is_empty() {
            Self {
                http: http.clone(),
                base: CF_PROXY_BASE,
                key: None,
            }
        } else {
            Self {
                http: http.clone(),
                base: CF_OFFICIAL_BASE,
                key: Some(key.to_string()),
            }
        }
    }

    fn mode(&self) -> &'static str {
        if self.key.is_some() {
            "oficial"
        } else {
            "proxy"
        }
    }

    async fn get(&self, path: &str, query: &[(&str, String)]) -> Result<Value, ApiErr> {
        let url = format!("{}{}", self.base, path);
        let mut request = self
            .http
            .get(url)
            .header("User-Agent", format!("ShadowPainel/{APP_VERSION}"))
            .header("Accept", "application/json")
            .query(query);
        if let Some(key) = &self.key {
            request = request.header("x-api-key", key);
        }
        let response = request
            .send()
            .await
            .map_err(|e| err(StatusCode::BAD_GATEWAY, format!("CurseForge: {e}")))?;
        let status = response.status();
        if !status.is_success() {
            let body = response.text().await.unwrap_or_default();
            let detail: String = body.chars().take(240).collect();
            return Err(err(
                StatusCode::BAD_GATEWAY,
                format!("CurseForge respondeu {status}. {detail}"),
            ));
        }
        response
            .json()
            .await
            .map_err(|e| err(StatusCode::BAD_GATEWAY, format!("CurseForge JSON: {e}")))
    }
}

// ───────────────────────── Estado ─────────────────────────

#[derive(Serialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum Status {
    Offline,
    Online,
    Stopping,
}

#[derive(Serialize, Clone)]
struct LogLine {
    time: String,
    text: String,
    kind: String,
}

enum ProcessInput {
    Pipe(ChildStdin),
    #[cfg(windows)]
    Pty(Arc<StdMutex<Box<dyn StdWrite + Send>>>),
}

struct ParallelProcess {
    status: Status,
    pid: Option<u32>,
    stdin: Option<ProcessInput>,
    kill_tx: Option<oneshot::Sender<()>>,
    players: u32,
    started: Option<DateTime<Utc>>,
    e4all_link: Option<String>,
}

struct Inner {
    cfg: Config,
    profiles: Vec<Config>,
    cfg_path: PathBuf,
    java_detected: bool,
    java_major: Option<u32>,
    status: Status,
    logs: VecDeque<LogLine>,
    logs_by_server: HashMap<String, VecDeque<LogLine>>,
    playit_pid: Option<u32>,
    players: u32,
    #[cfg(windows)]
    external_log_offset: u64,
    started: Option<DateTime<Utc>>,
    pid: Option<u32>,
    stdin: Option<ProcessInput>,
    kill_tx: Option<oneshot::Sender<()>>,
    parallel: HashMap<String, ParallelProcess>,
    installing: bool,
    transferring: bool,
    e4all_link: Option<String>,
    sys: System,
}

impl Inner {
    fn new(
        cfg: Config,
        profiles: Vec<Config>,
        cfg_path: PathBuf,
        java_detected: bool,
        java_major: Option<u32>,
    ) -> Self {
        let mut s = Self {
            cfg,
            profiles,
            cfg_path,
            java_detected,
            java_major,
            status: Status::Offline,
            logs: VecDeque::new(),
            logs_by_server: HashMap::new(),
            playit_pid: None,
            players: 0,
            #[cfg(windows)]
            external_log_offset: 0,
            started: None,
            pid: None,
            stdin: None,
            kill_tx: None,
            parallel: HashMap::new(),
            installing: false,
            transferring: false,
            e4all_link: None,
            sys: System::new(),
        };
        s.push("ShadowPainel pronto. Aguardando inicialização.", "muted");
        s
    }

    fn push(&mut self, text: impl Into<String>, kind: &str) {
        if self.logs.len() >= MAX_LOGS {
            self.logs.pop_front();
        }
        self.logs.push_back(LogLine {
            time: Local::now().format("%H:%M:%S").to_string(),
            text: text.into(),
            kind: kind.into(),
        });
    }

    fn save_active_console(&mut self) {
        self.logs_by_server
            .insert(self.cfg.server_dir.clone(), self.logs.clone());
    }

    fn restore_console(&mut self, server_dir: &str) {
        self.logs = self
            .logs_by_server
            .get(server_dir)
            .cloned()
            .unwrap_or_default();
        if self.logs.is_empty() {
            self.push("Console pronto. Aguardando inicialização.", "muted");
        }
    }

    async fn persist(&mut self) -> std::io::Result<()> {
        if let Some(parent) = self.cfg_path.parent() {
            tokio::fs::create_dir_all(parent).await?;
        }
        let current_dir = self.cfg.server_dir.clone();
        if let Some(existing) = self
            .profiles
            .iter_mut()
            .find(|profile| profile.server_dir == current_dir)
        {
            *existing = self.cfg.clone();
        } else if self.cfg.server_name != Config::default().server_name
            || detect_launch(&expand(&self.cfg.server_dir)).is_some()
        {
            self.profiles.push(self.cfg.clone());
        }
        let data = serde_json::to_vec_pretty(&self.cfg).map_err(std::io::Error::other)?;
        let temp = self.cfg_path.with_extension("json.tmp");
        tokio::fs::write(&temp, data).await?;
        tokio::fs::rename(temp, &self.cfg_path).await?;
        let profiles = serde_json::to_vec_pretty(&self.profiles).map_err(std::io::Error::other)?;
        let path = profiles_path(&self.cfg_path);
        let profiles_temp = path.with_extension("json.tmp");
        tokio::fs::write(&profiles_temp, profiles).await?;
        tokio::fs::rename(profiles_temp, path).await
    }
}

/// Resposta à consulta de posição do cursor (ESC[6n) do ConPTY no Windows.
/// Sem esta resposta, o ConPTY bloqueia o processo filho antes de qualquer saída.
#[cfg(windows)]
const CONPTY_DSR_REPLY: &[u8] = b"\x1b[1;1R";

/// Verifica se um chunk de saída contém a consulta DSR (ESC[6n) do ConPTY.
#[cfg(windows)]
fn contains_dsr_query(chunk: &[u8]) -> bool {
    chunk.windows(4).any(|w| w == b"\x1b[6n")
}

#[derive(Clone)]
struct AppState(Arc<Mutex<Inner>>);

#[derive(Deserialize)]
struct ShadowTunnelRequest {
    #[serde(flatten)]
    payload: Value,
}

async fn shadowtunnel_proxy(
    method: reqwest::Method,
    path: &str,
    payload: Option<ShadowTunnelRequest>,
) -> Response {
    let base = std::env::var("SHADOW_TUNNEL_API_URL")
        .unwrap_or_else(|_| "http://127.0.0.1:9100".into())
        .trim_end_matches('/')
        .to_owned();
    let url = format!("{base}{path}");
    let client = reqwest::Client::new();
    let mut request = client.request(method, url);
    if let Ok(token) = std::env::var("SHADOW_TUNNEL_API_TOKEN") {
        if !token.trim().is_empty() {
            request = request.bearer_auth(token);
        }
    }
    if let Some(body) = payload {
        request = request.json(&body.payload);
    }
    match request.send().await {
        Ok(response) => {
            let status =
                StatusCode::from_u16(response.status().as_u16()).unwrap_or(StatusCode::BAD_GATEWAY);
            let content_type = response.headers().get(header::CONTENT_TYPE).cloned();
            match response.bytes().await {
                Ok(body) => {
                    let mut output = Response::new(Body::from(body));
                    *output.status_mut() = status;
                    if let Some(value) = content_type {
                        output.headers_mut().insert(header::CONTENT_TYPE, value);
                    }
                    output
                }
                Err(error) => err(StatusCode::BAD_GATEWAY, error.to_string()).into_response(),
            }
        }
        Err(error) => err(StatusCode::BAD_GATEWAY, error.to_string()).into_response(),
    }
}

async fn shadowtunnel_status(payload: Option<Json<ShadowTunnelRequest>>) -> Response {
    let tunnel = payload
        .map(|Json(value)| value)
        .and_then(|value| {
            value
                .payload
                .get("name")
                .and_then(Value::as_str)
                .map(str::to_owned)
        })
        .unwrap_or_else(|| "default".into());
    shadowtunnel_proxy(
        reqwest::Method::GET,
        &format!("/api/tunnels/{tunnel}/status"),
        None,
    )
    .await
}

async fn shadowtunnel_create(Json(payload): Json<ShadowTunnelRequest>) -> Response {
    shadowtunnel_proxy(reqwest::Method::POST, "/api/tunnels", Some(payload)).await
}

async fn shadowtunnel_connect(payload: Option<Json<ShadowTunnelRequest>>) -> Response {
    let payload = payload
        .map(|Json(value)| value)
        .unwrap_or(ShadowTunnelRequest { payload: json!({}) });
    let tunnel = payload
        .payload
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or("default");
    shadowtunnel_proxy(
        reqwest::Method::POST,
        &format!("/api/tunnels/{tunnel}/connect"),
        None,
    )
    .await
}

async fn shadowtunnel_disconnect(payload: Option<Json<ShadowTunnelRequest>>) -> Response {
    let payload = payload
        .map(|Json(value)| value)
        .unwrap_or(ShadowTunnelRequest { payload: json!({}) });
    let tunnel = payload
        .payload
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or("default");
    shadowtunnel_proxy(
        reqwest::Method::POST,
        &format!("/api/tunnels/{tunnel}/disconnect"),
        None,
    )
    .await
}

const PLAYIT_DOCS_URL: &str = "https://playit.gg/download";

#[derive(Serialize)]
struct PlayitStatus {
    installed: bool,
    running: bool,
    executable: Option<String>,
    pid: Option<u32>,
    message: String,
    docs_url: String,
}

#[derive(Deserialize)]
struct PlayitStartRequest {
    executable: Option<String>,
}

async fn resolve_playit_executable(requested: Option<&str>) -> Option<String> {
    if let Some(path) = requested.map(str::trim).filter(|path| !path.is_empty()) {
        let candidate = expand(path);
        if candidate.is_file() {
            return Some(candidate.to_string_lossy().into_owned());
        }
        return None;
    }
    let playit_candidates = if cfg!(windows) {
        vec!["playit.exe", "playit"]
    } else {
        vec!["playit"]
    };
    for command in playit_candidates {
        let result = tokio::time::timeout(
            Duration::from_secs(4),
            Command::new(command).arg("--version").output(),
        )
        .await;
        if matches!(result, Ok(Ok(output)) if output.status.success()) {
            return Some(command.to_string());
        }
    }
    None
}

async fn playit_status(State(app): State<AppState>) -> Json<PlayitStatus> {
    let (pid, configured_path) = {
        let i = app.0.lock().await;
        (i.playit_pid, std::env::var("PLAYIT_PATH").ok())
    };
    let running = if let Some(pid) = pid {
        let mut sys = System::new();
        let process = Pid::from_u32(pid);
        sys.refresh_processes(ProcessesToUpdate::Some(&[process]), true);
        sys.process(process).is_some()
    } else {
        false
    };
    let executable = resolve_playit_executable(configured_path.as_deref()).await;
    let installed = executable.is_some();
    Json(PlayitStatus {
        installed,
        running,
        executable,
        pid: if running { pid } else { None },
        message: if running {
            "Agente Playit em execução. O endereço público é gerenciado no painel do Playit.".into()
        } else if installed {
            "Agente encontrado. Inicie-o para manter o túnel online.".into()
        } else {
            "Agente Playit não encontrado. Baixe-o no site oficial.".into()
        },
        docs_url: PLAYIT_DOCS_URL.into(),
    })
}

async fn playit_start(
    State(app): State<AppState>,
    Json(req): Json<PlayitStartRequest>,
) -> Result<Json<PlayitStatus>, ApiErr> {
    {
        let mut i = app.0.lock().await;
        let running = i
            .playit_pid
            .map(|pid| {
                let mut sys = System::new();
                let process = Pid::from_u32(pid);
                sys.refresh_processes(ProcessesToUpdate::Some(&[process]), true);
                sys.process(process).is_some()
            })
            .unwrap_or(false);
        if running {
            return Err(err(
                StatusCode::CONFLICT,
                "O agente Playit já foi iniciado pelo painel.",
            ));
        }
        i.playit_pid = None;
    }
    let executable = resolve_playit_executable(req.executable.as_deref())
        .await
        .ok_or_else(|| {
            err(
                StatusCode::NOT_FOUND,
                "Agente Playit não encontrado. Instale-o ou informe o caminho do executável.",
            )
        })?;
    let mut command = Command::new(&executable);
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    hide_console_window(&mut command);
    let child = command.spawn().map_err(|e| {
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Falha ao iniciar o Playit: {e}"),
        )
    })?;
    let pid = child.id();
    let mut i = app.0.lock().await;
    i.playit_pid = pid;
    let status = PlayitStatus {
        installed: true,
        running: pid.is_some(),
        executable: Some(executable),
        pid,
        message: "Agente Playit iniciado. Termine a vinculação no navegador e configure o túnel no painel do Playit.".into(),
        docs_url: PLAYIT_DOCS_URL.into(),
    };
    Ok(Json(status))
}

async fn playit_stop(State(app): State<AppState>) -> Result<Json<PlayitStatus>, ApiErr> {
    let pid = {
        let mut i = app.0.lock().await;
        i.playit_pid.take()
    };
    let Some(pid) = pid else {
        return Err(err(
            StatusCode::CONFLICT,
            "O agente Playit não está sendo gerenciado pelo painel.",
        ));
    };
    let result = if cfg!(windows) {
        Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/T", "/F"])
            .status()
            .await
    } else {
        Command::new("kill")
            .args(["-TERM", &pid.to_string()])
            .status()
            .await
    };
    if !matches!(result, Ok(status) if status.success()) {
        return Err(err(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Não foi possível parar o agente Playit.",
        ));
    }
    Ok(Json(PlayitStatus {
        installed: true,
        running: false,
        executable: None,
        pid: None,
        message: "Agente Playit parado.".into(),
        docs_url: PLAYIT_DOCS_URL.into(),
    }))
}

#[derive(Serialize, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "lowercase")]
enum HealthLevel {
    Ok,
    Warn,
    Danger,
}

#[derive(Serialize, Clone)]
struct HealthItem {
    id: String,
    label: String,
    level: HealthLevel,
    detail: String,
}

#[derive(Serialize, Clone)]
struct HealthView {
    level: HealthLevel,
    items: Vec<HealthItem>,
    advice: Vec<String>,
}

async fn set_java_path(app: &AppState, path: &Path, major: u32) -> Result<(), ApiErr> {
    let mut i = app.0.lock().await;
    i.cfg.java_path = path.to_string_lossy().into_owned();
    i.java_detected = true;
    i.java_major = Some(major);
    i.persist().await.map_err(|e| {
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Java pronto, mas falhou ao salvar a configuração: {e}"),
        )
    })?;
    i.push(
        format!("Java {major} pronto em {}", path.display()),
        "success",
    );
    Ok(())
}

async fn ensure_java_for_version(app: &AppState, version: &str) -> Result<String, ApiErr> {
    let required = java_major_for_version(version);
    let current = {
        let i = app.0.lock().await;
        i.cfg.java_path.clone()
    };
    if detect_java_major(&current).await == Some(required) {
        let mut i = app.0.lock().await;
        i.java_detected = true;
        i.java_major = Some(required);
        return Ok(i.cfg.java_path.clone());
    }
    if let Some(path) = managed_java_path(required) {
        set_java_path(app, &path, required).await?;
        return Ok(path.to_string_lossy().into_owned());
    }
    let path = install_managed_java(required).await?;
    let detected = detect_java_major(&path.to_string_lossy()).await;
    let major = detected.unwrap_or(required);
    set_java_path(app, &path, major).await?;
    Ok(path.to_string_lossy().into_owned())
}

#[derive(Serialize)]
struct View {
    status: Status,
    address: String,
    players: u32,
    memory_mb: u64,
    memory_limit_gb: u64,
    cpu_percent: f32,
    uptime_seconds: u64,
    server_name: String,
    version: String,
    kind: String,
    loader: String,
    base_loader: String,
    server_dir: String,
    java_path: String,
    java_detected: bool,
    java_major: Option<u32>,
    required_java_major: u32,
    java_managed: bool,
    installed: bool,
    eula_accepted: bool,
    installing: bool,
    transferring: bool,
    auto_backup: bool,
    curseforge_mode: String,
    curseforge_configured: bool,
    e4all: E4allConfig,
    e4all_link: Option<String>,
    health: HealthView,
    logs: Vec<LogLine>,
    server_size_bytes: u64,
    external_console: bool,
}

fn view(i: &mut Inner) -> View {
    sync_external_terraria_process(i);
    let (mut memory_mb, mut cpu_percent) = (0u64, 0.0f32);
    if let Some(pid) = i.pid {
        let p = Pid::from_u32(pid);
        i.sys.refresh_processes(ProcessesToUpdate::Some(&[p]), true);
        if let Some(proc_) = i.sys.process(p) {
            memory_mb = proc_.memory() / 1024 / 1024;
            let cores = std::thread::available_parallelism()
                .map(|n| n.get())
                .unwrap_or(1) as f32;
            cpu_percent = (proc_.cpu_usage() / cores).min(100.0);
        }
    }
    let dir = expand(&i.cfg.server_dir);
    let server_size_bytes = directory_size(&dir);
    let installed = detect_launch(&dir).is_some();
    let eula = eula_accepted(&dir);
    let uptime_seconds = i
        .started
        .map(|s| (Utc::now() - s).num_seconds().max(0) as u64)
        .unwrap_or(0);
    let address = format!("localhost:{}", server_port(&dir));
    let required_java_major = java_major_for_version(&i.cfg.version);
    // O Terraria vanilla Windows agora é iniciado pelo processo integrado Rust.
    // O BAT continua disponível somente pela ação manual `/server/open-bat`.
    let external_console = false;

    let mut items = Vec::new();
    let mut advice = Vec::new();

    let java_ok = i.java_detected && i.java_major == Some(required_java_major);
    items.push(HealthItem {
        id: "java".into(),
        label: "Java".into(),
        level: if java_ok {
            HealthLevel::Ok
        } else {
            HealthLevel::Danger
        },
        detail: if java_ok {
            format!("Java {required_java_major} pronto.")
        } else if i.java_detected {
            format!(
                "Versão incompatível: detectado Java {}, necessário Java {required_java_major}.",
                i.java_major
                    .map(|major| major.to_string())
                    .unwrap_or_else(|| "desconhecido".into())
            )
        } else {
            format!("Java {required_java_major} não encontrado.")
        },
    });
    if !java_ok {
        advice.push("Use “Preparar Java automaticamente” para baixar a versão correta.".into());
    }

    i.sys.refresh_memory();
    let total_memory_mb = i.sys.total_memory() / 1024 / 1024;
    let limit_memory_mb = i.cfg.memory_limit_gb * 1024;
    let memory_percent = if limit_memory_mb > 0 {
        (((memory_mb as f32) / (limit_memory_mb as f32)) * 100.0).min(999.0)
    } else {
        0.0
    };
    let memory_too_high =
        total_memory_mb > 0 && limit_memory_mb * 10 >= total_memory_mb.saturating_mul(8);
    let memory_too_low = i.cfg.memory_limit_gb < 2;
    let memory_level = if memory_percent >= 92.0 || memory_too_high {
        HealthLevel::Danger
    } else if memory_percent >= 78.0 || memory_too_low {
        HealthLevel::Warn
    } else {
        HealthLevel::Ok
    };
    items.push(HealthItem {
        id: "memory".into(),
        label: "Memória".into(),
        level: memory_level,
        detail: if i.status == Status::Offline {
            format!(
                "Limite: {} GB{}.",
                i.cfg.memory_limit_gb,
                if total_memory_mb > 0 {
                    format!(" · PC tem {:.1} GB", (total_memory_mb as f64) / 1024.0)
                } else {
                    String::new()
                }
            )
        } else {
            format!(
                "{} MB de {} GB em uso ({:.0}%).",
                memory_mb, i.cfg.memory_limit_gb, memory_percent
            )
        },
    });
    if memory_too_high {
        advice.push(
            "O limite de RAM está alto demais para este PC. Reduza-o para não travar o sistema."
                .into(),
        );
    } else if memory_too_low {
        advice.push("Aumente a memória do servidor para pelo menos 2 GB.".into());
    } else if memory_percent >= 78.0 {
        advice.push(
            "O servidor está perto do limite de RAM. Reduza mods ou aumente o limite se houver RAM sobrando.".into()
        );
    }

    let mut disk_available = None;
    let mut disk_total = None;
    for disk in Disks::new_with_refreshed_list().iter() {
        if dir.starts_with(disk.mount_point()) {
            disk_available = Some(disk.available_space());
            disk_total = Some(disk.total_space());
        }
    }
    let (disk_level, disk_detail) = match (disk_available, disk_total) {
        (Some(available), Some(total)) => {
            let gb = (available as f64) / 1024.0 / 1024.0 / 1024.0;
            let level = if gb < 2.0 {
                HealthLevel::Danger
            } else if gb < 10.0 {
                HealthLevel::Warn
            } else {
                HealthLevel::Ok
            };
            (
                level,
                format!(
                    "{gb:.1} GB livres de {:.1} GB.",
                    (total as f64) / 1024.0 / 1024.0 / 1024.0
                ),
            )
        }
        _ => (HealthLevel::Ok, "Espaço em disco não verificado.".into()),
    };
    items.push(HealthItem {
        id: "disk".into(),
        label: "Disco".into(),
        level: disk_level,
        detail: disk_detail,
    });
    if disk_level >= HealthLevel::Warn {
        advice.push("Libere espaço em disco antes de continuar.".into());
    }

    let max_players = std::fs::read_to_string(dir.join("server.properties"))
        .ok()
        .and_then(|text| property_from_text(&text, "max-players"))
        .and_then(|value| value.parse::<u32>().ok())
        .unwrap_or(20)
        .max(1);
    let players_level = if i.status == Status::Online && i.players >= max_players {
        HealthLevel::Danger
    } else if i.status == Status::Online && i.players * 100 >= max_players * 80 {
        HealthLevel::Warn
    } else {
        HealthLevel::Ok
    };
    items.push(HealthItem {
        id: "players".into(),
        label: "Jogadores".into(),
        level: players_level,
        detail: if i.status == Status::Online {
            format!("{} de {} vagas ocupadas.", i.players, max_players)
        } else {
            format!("Servidor desligado · {} vagas configuradas.", max_players)
        },
    });
    if players_level >= HealthLevel::Warn {
        advice.push("O servidor está quase cheio: aumente as vagas ou entre mais tarde.".into());
    }

    let newest_backup = std::fs::read_dir(backups_dir(&dir))
        .ok()
        .and_then(|entries| {
            entries
                .flatten()
                .filter_map(|entry| entry.metadata().ok()?.modified().ok())
                .max()
        });
    let backup_age_hours = newest_backup.and_then(|time| {
        SystemTime::now()
            .duration_since(time)
            .ok()
            .map(|age| age.as_secs() / 3600)
    });
    let backup_level = match backup_age_hours {
        None if installed => HealthLevel::Warn,
        Some(hours) if hours > 24 * 7 => HealthLevel::Warn,
        _ => HealthLevel::Ok,
    };
    items.push(HealthItem {
        id: "backup".into(),
        label: "Backup".into(),
        level: backup_level,
        detail: match backup_age_hours {
            Some(hours) if hours < 24 => format!("Último backup há {hours} h."),
            Some(hours) => format!("Último backup há {} dia(s).", hours / 24),
            None => "Nenhum backup encontrado.".into(),
        },
    });
    if backup_level == HealthLevel::Warn {
        advice.push("Crie um backup automático antes de instalar mods ou atualizar.".into());
    }

    let overall = items
        .iter()
        .map(|item| item.level)
        .max()
        .unwrap_or(HealthLevel::Ok);

    View {
        status: i.status,
        address,
        players: i.players,
        memory_mb,
        memory_limit_gb: i.cfg.memory_limit_gb,
        cpu_percent,
        uptime_seconds,
        server_name: i.cfg.server_name.clone(),
        version: i.cfg.version.clone(),
        kind: i.cfg.kind.clone(),
        loader: i.cfg.loader.clone(),
        base_loader: if is_hybrid_loader(&i.cfg.loader) {
            effective_base_loader(&i.cfg.loader, &i.cfg.base_loader)
        } else {
            String::new()
        },
        server_dir: i.cfg.server_dir.clone(),
        java_path: i.cfg.java_path.clone(),
        java_detected: i.java_detected,
        java_major: i.java_major,
        required_java_major,
        java_managed: is_managed_java(&i.cfg.java_path),
        installed,
        eula_accepted: eula,
        installing: i.installing,
        transferring: i.transferring,
        auto_backup: i.cfg.auto_backup,
        curseforge_mode: if i.cfg.curseforge_api_key.trim().is_empty() {
            "proxy".into()
        } else {
            "oficial".into()
        },
        curseforge_configured: !i.cfg.curseforge_api_key.trim().is_empty(),
        e4all: i.cfg.e4all.clone(),
        e4all_link: i.e4all_link.clone(),
        health: HealthView {
            level: overall,
            items,
            advice,
        },
        logs: i.logs.iter().cloned().collect(),
        server_size_bytes,
        external_console,
    }
}

// ───────────────────────── Processo do servidor ─────────────────────────

#[cfg(windows)]
fn sync_external_terraria_players(i: &mut Inner) {
    let path = expand(&i.cfg.server_dir).join("server.log");
    let Ok(text) = std::fs::read_to_string(path) else {
        return;
    };
    let start = text.len().saturating_sub(512 * 1024);
    let tail = text.get(start..).unwrap_or(&text);
    let mut players = HashSet::new();
    for line in tail.lines() {
        let lower = line.to_ascii_lowercase();
        let (marker, joined) = if let Some(pos) = lower.find(" has joined") {
            (pos, true)
        } else if let Some(pos) = lower.find(" joined the game") {
            (pos, true)
        } else if let Some(pos) = lower.find(" has left") {
            (pos, false)
        } else if let Some(pos) = lower.find(" left the game") {
            (pos, false)
        } else {
            continue;
        };
        let name = line[..marker]
            .rsplit_once(']')
            .map(|(_, value)| value)
            .unwrap_or(&line[..marker])
            .trim()
            .trim_matches(|c: char| c == ':' || c == '-' || c == '>' || c.is_whitespace())
            .to_string();
        if name.is_empty() || name.len() > 64 {
            continue;
        }
        if joined {
            players.insert(name);
        } else {
            players.remove(&name);
        }
    }
    i.players = players.len() as u32;
}

#[cfg(windows)]
fn sync_external_terraria_log(i: &mut Inner) {
    let path = expand(&i.cfg.server_dir).join("server.log");
    let Ok(metadata) = std::fs::metadata(&path) else {
        return;
    };
    let length = metadata.len();
    if length < i.external_log_offset {
        i.external_log_offset = 0;
    }
    if i.external_log_offset == 0 && length > 512 * 1024 {
        i.external_log_offset = length - 512 * 1024;
    }
    if length == i.external_log_offset {
        return;
    }
    let Ok(mut file) = std::fs::File::open(&path) else {
        return;
    };
    if file.seek(SeekFrom::Start(i.external_log_offset)).is_err() {
        return;
    }
    let mut bytes = Vec::new();
    if file.read_to_end(&mut bytes).is_err() {
        return;
    }
    i.external_log_offset = length;
    for line in String::from_utf8_lossy(&bytes).lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let lower = line.to_ascii_lowercase();
        let kind = if lower.contains("error") || lower.contains("exception") {
            "error"
        } else if lower.contains("warn") || lower.contains("failed") {
            "warning"
        } else {
            "info"
        };
        i.push(line, kind);
    }
}

#[cfg(windows)]
fn sync_external_terraria_process(i: &mut Inner) {
    // Só sincroniza se for Terraria (vanilla ou tModLoader)
    if i.cfg.kind != "terraria" {
        return;
    }

    let is_tmod = i.cfg.loader == "terraria-tmodloader";
    let server_dir = expand(&i.cfg.server_dir);
    let log_path = if is_tmod {
        // tModLoader escreve em server.log na pasta do servidor
        server_dir.join("server.log")
    } else {
        server_dir.join("server.log")
    };

    // Sincroniza jogadores
    if let Ok(text) = std::fs::read_to_string(&log_path) {
        let start = text.len().saturating_sub(512 * 1024);
        let tail = text.get(start..).unwrap_or(&text);
        let mut players = HashSet::new();
        for line in tail.lines() {
            let lower = line.to_ascii_lowercase();
            let (marker, joined) = if let Some(pos) = lower.find(" has joined") {
                (pos, true)
            } else if let Some(pos) = lower.find(" joined the game") {
                (pos, true)
            } else if let Some(pos) = lower.find(" has left") {
                (pos, false)
            } else if let Some(pos) = lower.find(" left the game") {
                (pos, false)
            } else {
                continue;
            };
            let name = line[..marker]
                .rsplit_once(']')
                .map(|(_, value)| value)
                .unwrap_or(&line[..marker])
                .trim()
                .trim_matches(|c: char| c == ':' || c == '-' || c == '>' || c.is_whitespace())
                .to_string();
            if name.is_empty() || name.len() > 64 {
                continue;
            }
            if joined {
                players.insert(name);
            } else {
                players.remove(&name);
            }
        }
        i.players = players.len() as u32;
    }

    // Sincroniza logs
    let Ok(metadata) = std::fs::metadata(&log_path) else {
        return;
    };
    let length = metadata.len();
    if length < i.external_log_offset {
        i.external_log_offset = 0;
    }
    if i.external_log_offset == 0 && length > 512 * 1024 {
        i.external_log_offset = length - 512 * 1024;
    }
    if length == i.external_log_offset {
        return;
    }
    let Ok(mut file) = std::fs::File::open(&log_path) else {
        return;
    };
    if file.seek(SeekFrom::Start(i.external_log_offset)).is_err() {
        return;
    }
    let mut bytes = Vec::new();
    if file.read_to_end(&mut bytes).is_err() {
        return;
    }
    i.external_log_offset = length;
    for line in String::from_utf8_lossy(&bytes).lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let lower = line.to_ascii_lowercase();
        let kind = if lower.contains("error") || lower.contains("exception") {
            "error"
        } else if lower.contains("warn") || lower.contains("failed") {
            "warning"
        } else {
            "info"
        };
        i.push(line, kind);
    }
}

#[cfg(not(windows))]
fn sync_external_terraria_process(_i: &mut Inner) {}

fn strip_ansi(input: &str) -> String {
    let mut output = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\u{1b}' {
            if chars.peek() == Some(&'[') {
                chars.next();
                for code in chars.by_ref() {
                    if ('@'..='~').contains(&code) {
                        break;
                    }
                }
            }
        } else {
            output.push(ch);
        }
    }
    output
}

fn log_kind(line: &str) -> &'static str {
    let lower = line.to_ascii_lowercase();
    // O servidor Terraria imprime esta mensagem ao habilitar o arquivo de
    // log; ela não representa uma falha de inicialização.
    if lower.contains("error logging enabled") {
        return "info";
    }
    if lower.contains("fatal")
        || lower.contains("error")
        || lower.contains("exception")
        || lower.contains("failed")
        || lower.contains("can't")
        || lower.contains("cannot")
    {
        "error"
    } else if lower.contains("warn") || lower.contains("deprecated") {
        "warning"
    } else if lower.contains("done (")
        || lower.contains("started")
        || lower.contains("stopping")
        || lower.contains("success")
    {
        "success"
    } else {
        "info"
    }
}

fn player_event(line: &str) -> Option<bool> {
    let lower = line.to_ascii_lowercase();
    if lower.contains(" joined the game")
        || lower.contains(" has joined")
        || lower.contains(" entrou")
    {
        Some(true)
    } else if lower.contains(" left the game")
        || lower.contains(" has left")
        || lower.contains(" saiu")
    {
        Some(false)
    } else {
        None
    }
}

fn push_process_line(i: &mut Inner, server_dir: &str, raw_line: String) {
    let line = strip_ansi(&raw_line);
    if i.cfg.server_dir == server_dir {
        if let Some(joined) = player_event(&line) {
            if joined {
                i.players += 1;
            } else {
                i.players = i.players.saturating_sub(1);
            }
        }
        if let Some(link) = extract_e4all_link(&line) {
            i.e4all_link = Some(link);
        } else if line.contains("e4all: relay session stopped") {
            i.e4all_link = None;
        }
        i.push(line.clone(), log_kind(&line));
    } else {
        if let Some(process) = i.parallel.get_mut(server_dir) {
            if let Some(joined) = player_event(&line) {
                if joined {
                    process.players += 1;
                } else {
                    process.players = process.players.saturating_sub(1);
                }
            }
            if let Some(link) = extract_e4all_link(&line) {
                process.e4all_link = Some(link);
            } else if line.contains("e4all: relay session stopped") {
                process.e4all_link = None;
            }
        }
        push_parallel_log(i, server_dir, line);
    }
}

async fn pump<R: AsyncRead + Unpin>(app: AppState, server_dir: String, mut reader: R) {
    let mut bytes = [0_u8; 4096];
    let mut pending = String::new();
    loop {
        let read = if pending.is_empty() {
            reader.read(&mut bytes).await
        } else {
            match tokio::time::timeout(Duration::from_millis(120), reader.read(&mut bytes)).await {
                Ok(result) => result,
                Err(_) => {
                    let partial = std::mem::take(&mut pending);
                    let mut i = app.0.lock().await;
                    push_process_line(&mut i, &server_dir, partial);
                    continue;
                }
            }
        };
        let count = match read {
            Ok(count) => count,
            Err(_) => {
                break;
            }
        };
        if count == 0 {
            break;
        }
        pending.push_str(&String::from_utf8_lossy(&bytes[..count]));
        while let Some(index) = pending.find('\n') {
            let line = pending[..index].trim_end_matches('\r').to_owned();
            pending.drain(..=index);
            let mut i = app.0.lock().await;
            push_process_line(&mut i, &server_dir, line);
        }
    }
    if !pending.is_empty() {
        let mut i = app.0.lock().await;
        push_process_line(
            &mut i,
            &server_dir,
            pending.trim_end_matches('\r').to_owned(),
        );
    }
}

async fn wait_child(
    app: AppState,
    server_dir: String,
    mut child: Child,
    kill_rx: oneshot::Receiver<()>,
) {
    let result = tokio::select! {
        r = child.wait() => r,
        k = kill_rx => {
            if k.is_ok() {
                let _ = child.kill().await;
            }
            child.wait().await
        }
    };
    let mut i = app.0.lock().await;
    let message = match result {
        Ok(code) => format!("Servidor encerrado ({code})."),
        Err(e) => format!("Erro ao aguardar o processo: {e}"),
    };
    if i.cfg.server_dir == server_dir {
        i.status = Status::Offline;
        i.pid = None;
        i.stdin = None;
        i.kill_tx = None;
        i.players = 0;
        i.started = None;
        i.e4all_link = None;
        i.push(message, "warning");
    } else {
        i.parallel.remove(&server_dir);
        push_parallel_log(&mut i, &server_dir, message);
    }
}

async fn send_stdin(stdin: &mut ProcessInput, line: &str) -> Result<(), String> {
    match stdin {
        ProcessInput::Pipe(stdin) => {
            // Terraria vanilla lê a entrada redirecionada como fluxo de
            // texto. LF funciona no ReadLine do .NET e evita que o CR seja
            // interpretado como uma tecla separada pelo launcher antigo.
            let ending = "\n";
            let bytes = format!("{line}{ending}");
            stdin
                .write_all(bytes.as_bytes())
                .await
                .map_err(|e| format!("falha ao escrever no stdin: {e}"))?;
            stdin
                .flush()
                .await
                .map_err(|e| format!("falha ao liberar stdin: {e}"))
        }
        #[cfg(windows)]
        ProcessInput::Pty(writer) => {
            // ConPTY recebe o retorno de carro como a tecla Enter. Enviar
            // CRLF aqui pode deixar o Terraria ecoando a entrada (por
            // exemplo, "> n") sem concluir a pergunta interativa.
            let bytes = format!("{line}\r");
            let mut writer = writer
                .lock()
                .map_err(|_| "writer do ConPTY ficou indisponível".to_string())?;
            writer
                .write_all(bytes.as_bytes())
                .map_err(|e| format!("falha ao escrever no ConPTY: {e}"))?;
            writer
                .flush()
                .map_err(|e| format!("falha ao liberar o ConPTY: {e}"))
        }
    }
}

async fn send_line(i: &mut Inner, line: &str) -> Result<(), String> {
    match i.stdin.as_mut() {
        Some(stdin) => send_stdin(stdin, line).await,
        None => Err("stdin do processo não está disponível".into()),
    }
}

// ───────────────────────── Handlers ─────────────────────────

async fn health() -> &'static str {
    "ok"
}

#[derive(Serialize)]
struct ServerSummary {
    server_name: String,
    version: String,
    kind: String,
    server_dir: String,
    installed: bool,
    active: bool,
    status: Status,
    server_size_bytes: u64,
}

fn summary(profile: &Config, active_dir: &str, active_status: Status) -> ServerSummary {
    let dir = expand(&profile.server_dir);
    ServerSummary {
        server_name: profile.server_name.clone(),
        version: profile.version.clone(),
        kind: profile.kind.clone(),
        server_dir: profile.server_dir.clone(),
        installed: detect_launch(&dir).is_some() || dir.join("server.properties").is_file(),
        active: profile.server_dir == active_dir,
        status: active_status,
        server_size_bytes: directory_size(&dir),
    }
}

async fn servers(State(app): State<AppState>) -> Result<Json<Value>, ApiErr> {
    let i = app.0.lock().await;
    let active_dir = i.cfg.server_dir.clone();
    let active_status = i.status;
    let items: Vec<ServerSummary> = i
        .profiles
        .iter()
        .map(|profile| {
            let status = if profile.server_dir == active_dir {
                active_status
            } else {
                i.parallel
                    .get(&profile.server_dir)
                    .map(|process| process.status)
                    .unwrap_or(Status::Offline)
            };
            summary(profile, &active_dir, status)
        })
        .collect();
    Ok(Json(json!({"servers": items})))
}

#[derive(Deserialize)]
struct SwitchServerRequest {
    server_dir: String,
}

async fn switch_server(
    State(app): State<AppState>,
    Json(req): Json<SwitchServerRequest>,
) -> ApiResult {
    let selected = {
        let i = app.0.lock().await;
        if i.installing {
            return Err(err(
                StatusCode::CONFLICT,
                "Aguarde a instalação terminar antes de trocar de servidor.",
            ));
        }
        i.profiles
            .iter()
            .find(|profile| profile.server_dir == req.server_dir)
            .cloned()
            .ok_or_else(|| err(StatusCode::NOT_FOUND, "Servidor não encontrado."))?
    };
    let mut selected = selected;
    let selected_dir = expand(&selected.server_dir);
    if detect_launch(&selected_dir).is_some() {
        selected.loader = infer_loader(&selected_dir);
        if let Some(version) = infer_minecraft_version(&selected_dir) {
            selected.version = version;
        }
    }
    let java_major = detect_java_major(&selected.java_path).await;
    let java_detected = java_major.is_some();
    let mut i = app.0.lock().await;
    if i.installing {
        return Err(err(
            StatusCode::CONFLICT,
            "Aguarde a instalação terminar antes de trocar de servidor.",
        ));
    }
    let previous_dir = i.cfg.server_dir.clone();
    i.save_active_console();
    if i.status != Status::Offline {
        let previous = ParallelProcess {
            status: i.status,
            pid: i.pid,
            stdin: i.stdin.take(),
            kill_tx: i.kill_tx.take(),
            players: i.players,
            started: i.started,
            e4all_link: i.e4all_link.take(),
        };
        i.parallel.insert(previous_dir, previous);
    }
    i.cfg = selected;
    i.java_detected = java_detected;
    i.java_major = java_major;
    let selected_dir = i.cfg.server_dir.clone();
    i.restore_console(&selected_dir);
    if let Some(process) = i.parallel.remove(&selected_dir) {
        i.status = process.status;
        i.pid = process.pid;
        i.stdin = process.stdin;
        i.kill_tx = process.kill_tx;
        i.players = process.players;
        i.started = process.started;
        i.e4all_link = process.e4all_link;
    } else {
        i.status = Status::Offline;
        i.players = 0;
        i.started = None;
        i.pid = None;
        i.stdin = None;
        i.kill_tx = None;
        i.e4all_link = None;
    }
    let active_name = i.cfg.server_name.clone();
    i.push(format!("Servidor ativo: {active_name}"), "success");
    i.persist().await.map_err(|e| {
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Falha ao trocar de servidor: {e}"),
        )
    })?;
    Ok(Json(view(&mut i)))
}

async fn state(State(app): State<AppState>) -> Json<View> {
    let mut i = app.0.lock().await;
    Json(view(&mut i))
}

#[derive(Deserialize)]
struct DownloadRequest {
    version: String,
}

async fn download_server(
    State(app): State<AppState>,
    Json(req): Json<DownloadRequest>,
) -> ApiResult {
    let mut i = app.0.lock().await;
    if i.status != Status::Offline || i.installing {
        return Err(err(
            StatusCode::CONFLICT,
            "Pare o servidor e aguarde instalações antes de baixar arquivos.",
        ));
    }
    let dir = expand(&i.cfg.server_dir);
    tokio::fs::create_dir_all(&dir).await.map_err(|e| {
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Falha ao criar pasta: {e}"),
        )
    })?;
    let jar_path = dir.join("server.jar");

    if detect_launch(&dir).is_some() || jar_path.exists() {
        return Err(err(
            StatusCode::CONFLICT,
            "Esta pasta já possui uma instalação de servidor",
        ));
    }

    let manifest_url = "https://launchermeta.mojang.com/mc/game/version_manifest.json";
    let client = reqwest::Client::new();
    let manifest: Value = client
        .get(manifest_url)
        .header("User-Agent", format!("ShadowPainel/{APP_VERSION}"))
        .send()
        .await
        .map_err(|e| {
            err(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Falha na rede: {e}"),
            )
        })?
        .error_for_status()
        .map_err(|e| {
            err(
                StatusCode::BAD_GATEWAY,
                format!("Serviço externo retornou erro: {e}"),
            )
        })?
        .json()
        .await
        .map_err(|e| {
            err(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("JSON inválido: {e}"),
            )
        })?;

    let version_url = manifest["versions"]
        .as_array()
        .and_then(|versions| {
            versions.iter().find_map(|v| {
                if v["id"] == req.version {
                    v["url"].as_str().map(String::from)
                } else {
                    None
                }
            })
        })
        .ok_or_else(|| {
            err(
                StatusCode::NOT_FOUND,
                format!("Versão {} não encontrada", req.version),
            )
        })?;

    let version_data: Value = client
        .get(&version_url)
        .header("User-Agent", format!("ShadowPainel/{APP_VERSION}"))
        .send()
        .await
        .map_err(|e| {
            err(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Falha na rede: {e}"),
            )
        })?
        .error_for_status()
        .map_err(|e| {
            err(
                StatusCode::BAD_GATEWAY,
                format!("Serviço externo retornou erro: {e}"),
            )
        })?
        .json()
        .await
        .map_err(|e| {
            err(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("JSON inválido: {e}"),
            )
        })?;

    let server_url = version_data["downloads"]["server"]["url"]
        .as_str()
        .ok_or_else(|| {
            err(
                StatusCode::NOT_FOUND,
                "server.jar não disponível para esta versão",
            )
        })?;

    let bytes = client
        .get(server_url)
        .header("User-Agent", format!("ShadowPainel/{APP_VERSION}"))
        .send()
        .await
        .map_err(|e| {
            err(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Falha no download: {e}"),
            )
        })?
        .error_for_status()
        .map_err(|e| err(StatusCode::BAD_GATEWAY, format!("Download rejeitado: {e}")))?
        .bytes()
        .await
        .map_err(|e| {
            err(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Falha na leitura: {e}"),
            )
        })?;

    tokio::fs::write(&jar_path, &bytes).await.map_err(|e| {
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Falha ao salvar: {e}"),
        )
    })?;

    i.cfg.version = req.version.clone();
    let _ = i.persist().await;
    i.push(
        format!("server.jar da versão {} baixado.", req.version),
        "success",
    );
    Ok(Json(view(&mut i)))
}

fn looks_like_jar(bytes: &[u8]) -> bool {
    bytes.starts_with(b"PK\x03\x04")
}

#[derive(Deserialize)]
struct ImportJarQuery {
    server_name: String,
    version: String,
    loader: String,
    #[serde(default)]
    base_loader: Option<String>,
    server_dir: String,
    memory_limit_gb: u64,
    filename: Option<String>,
}

async fn import_server_jar(
    State(app): State<AppState>,
    axum::extract::Query(req): axum::extract::Query<ImportJarQuery>,
    body: Bytes,
) -> ApiResult {
    if req.server_name.trim().is_empty()
        || req.version.trim().is_empty()
        || req.server_dir.trim().is_empty()
    {
        return Err(err(
            StatusCode::BAD_REQUEST,
            "Nome, versão e pasta são obrigatórios.",
        ));
    }
    if !valid_loader(&req.loader) {
        return Err(err(
            StatusCode::BAD_REQUEST,
            "Tipo de servidor não suportado.",
        ));
    }
    if let Some(base_loader) = req.base_loader.as_deref() {
        if !matches!(base_loader, "" | "fabric" | "forge" | "neoforge") {
            return Err(err(
                StatusCode::BAD_REQUEST,
                "Loader-base inválido. Use Fabric, Forge ou NeoForge.",
            ));
        }
    }
    if !(1..=64).contains(&req.memory_limit_gb) {
        return Err(err(
            StatusCode::BAD_REQUEST,
            "Memória deve ficar entre 1 e 64 GB.",
        ));
    }
    if !looks_like_jar(&body) {
        return Err(err(
            StatusCode::BAD_REQUEST,
            "O arquivo enviado não é um server.jar válido.",
        ));
    }
    if body.len() > MAX_SERVER_JAR_BYTES {
        return Err(err(
            StatusCode::PAYLOAD_TOO_LARGE,
            "O server.jar não pode passar de 256 MB.",
        ));
    }

    let dir = expand(&req.server_dir);
    {
        let mut i = app.0.lock().await;
        if i.status != Status::Offline || i.installing {
            return Err(err(
                StatusCode::CONFLICT,
                "Pare o servidor e aguarde instalações antes de importar outro jar.",
            ));
        }
        if detect_launch(&dir).is_some() || dir.join("server.jar").is_file() {
            return Err(err(
                StatusCode::CONFLICT,
                "Esta pasta já possui um servidor. Escolha outra pasta vazia.",
            ));
        }
        i.installing = true;
    }

    let tmp = dir.join(".shadowpainel-import-server.jar.tmp");
    let jar = dir.join("server.jar");
    let write_result: std::io::Result<()> = (async {
        tokio::fs::create_dir_all(&dir).await?;
        tokio::fs::write(&tmp, &body).await?;
        tokio::fs::rename(&tmp, &jar).await?;
        Ok(())
    })
    .await;
    if let Err(e) = write_result {
        let _ = tokio::fs::remove_file(&tmp).await;
        let mut i = app.0.lock().await;
        i.installing = false;
        return Err(err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Falha ao salvar o server.jar: {e}"),
        ));
    }

    let filename = req
        .filename
        .as_deref()
        .unwrap_or("server.jar")
        .chars()
        .filter(|c| !c.is_control())
        .take(80)
        .collect::<String>();
    let filename = if filename.trim().is_empty() {
        "server.jar".to_string()
    } else {
        filename.trim().to_string()
    };

    let mut i = app.0.lock().await;
    i.installing = false;
    i.cfg.server_name = req.server_name.trim().into();
    i.cfg.version = req.version.trim().into();
    let detected_loader = infer_loader(&dir);
    i.cfg.loader = if detected_loader == "vanilla" {
        req.loader.trim().into()
    } else {
        detected_loader
    };
    i.cfg.base_loader =
        effective_base_loader(&i.cfg.loader, req.base_loader.as_deref().unwrap_or(""));
    i.cfg.server_dir = req.server_dir.trim().into();
    i.cfg.memory_limit_gb = req.memory_limit_gb;
    i.persist().await.map_err(|e| {
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("server.jar salvo, mas falhou ao gravar a configuração: {e}"),
        )
    })?;
    let detected_loader = i.cfg.loader.clone();
    i.push(
        format!(
            "server.jar importado de {filename}; tipo detectado: {}.",
            detected_loader
        ),
        "success",
    );
    Ok(Json(view(&mut i)))
}

#[derive(Serialize, Deserialize, Clone)]
struct ServerExportManifest {
    format: u32,
    app_version: String,
    exported_at: String,
    server_name: String,
    version: String,
    loader: String,
    memory_limit_gb: u64,
}

fn downloads_dir() -> PathBuf {
    home_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("Downloads")
}

fn sanitize_export_name(name: &str) -> String {
    let mut out = String::new();
    for ch in name.trim().chars() {
        if ch.is_alphanumeric() || matches!(ch, '-' | '_') {
            out.push(ch);
        } else if (ch.is_whitespace() || matches!(ch, '.' | '/' | '\\')) && !out.ends_with('-') {
            out.push('-');
        }
    }
    let out = out.trim_matches('-').chars().take(48).collect::<String>();
    let out = out.trim_matches('-').to_string();
    if out.is_empty() {
        "servidor".into()
    } else {
        out
    }
}

fn unique_export_path(dir: &Path, server_name: &str) -> PathBuf {
    let base = format!(
        "ShadowPainel-{}-{}",
        sanitize_export_name(server_name),
        Local::now().format("%Y%m%d-%H%M%S")
    );
    let mut path = dir.join(format!("{base}.zip"));
    let mut counter = 2;
    while path.exists() {
        path = dir.join(format!("{base}-{counter}.zip"));
        counter += 1;
    }
    path
}

fn skip_export_top_level(name: &str) -> bool {
    matches!(
        name,
        "backups" | "logs" | "cache" | "crash-reports" | "exports" | ".shadowpainel"
    ) || (name.starts_with(".shadowpainel-") && name != ".shadowpainel-content.json")
}

fn create_server_export_blocking(
    base: &Path,
    destination: &Path,
    manifest: &ServerExportManifest,
) -> Result<u64, String> {
    let file = fs::File::create(destination).map_err(|e| e.to_string())?;
    let mut zip = ZipWriter::new(file);
    let default_options =
        SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);

    zip.start_file(".shadowpainel-export.json", default_options)
        .map_err(|e| e.to_string())?;
    serde_json::to_writer_pretty(&mut zip, manifest).map_err(|e| e.to_string())?;

    fn add_path(
        zip: &mut ZipWriter<fs::File>,
        path: &Path,
        relative: &Path,
        top_level: bool,
    ) -> Result<(), String> {
        let metadata = fs::symlink_metadata(path).map_err(|e| e.to_string())?;
        if metadata.file_type().is_symlink() {
            return Ok(());
        }
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        if top_level && skip_export_top_level(&name) {
            return Ok(());
        }
        if metadata.is_dir() {
            for entry in fs::read_dir(path).map_err(|e| e.to_string())? {
                let entry = entry.map_err(|e| e.to_string())?;
                add_path(zip, &entry.path(), &relative.join(entry.file_name()), false)?;
            }
            return Ok(());
        }
        if !metadata.is_file() {
            return Ok(());
        }
        let entry_name = relative.to_string_lossy().replace('\\', "/");
        if entry_name == ".shadowpainel-export.json" {
            return Ok(());
        }
        let options = SimpleFileOptions::default()
            .compression_method(CompressionMethod::Deflated)
            .large_file(metadata.len() > (u32::MAX as u64));
        zip.start_file(entry_name, options)
            .map_err(|e| e.to_string())?;
        let mut source = fs::File::open(path).map_err(|e| e.to_string())?;
        std::io::copy(&mut source, zip).map_err(|e| e.to_string())?;
        Ok(())
    }

    for entry in fs::read_dir(base).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        add_path(&mut zip, &entry.path(), Path::new(&entry.file_name()), true)?;
    }
    zip.finish().map_err(|e| e.to_string())?;
    fs::metadata(destination)
        .map(|metadata| metadata.len())
        .map_err(|e| e.to_string())
}

fn extract_server_export_blocking(
    zip_path: PathBuf,
    destination: PathBuf,
) -> Result<usize, String> {
    fs::create_dir_all(&destination).map_err(|e| e.to_string())?;
    let file = fs::File::open(&zip_path).map_err(|e| e.to_string())?;
    let mut archive = ZipArchive::new(file).map_err(|e| e.to_string())?;
    if archive.len() > MAX_SERVER_EXPORT_ENTRIES {
        return Err("O ZIP possui arquivos demais.".into());
    }

    let mut extracted = 0usize;
    let mut total = 0u64;
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).map_err(|e| e.to_string())?;
        if entry.is_dir() || entry.is_symlink() {
            continue;
        }
        let name = entry.name().replace('\\', "/");
        let relative = name.trim_start_matches('/');
        if relative.is_empty()
            || relative == ".shadowpainel-export.json"
            || relative.starts_with(".shadowpainel/")
            || relative.starts_with("backups/")
        {
            continue;
        }
        let remaining = MAX_SERVER_EXPORT_UNCOMPRESSED.saturating_sub(total);
        if entry.size() > remaining {
            return Err("O conteúdo do ZIP excede o limite permitido.".into());
        }
        let Some(path) = safe_pack_path(&destination, relative) else {
            continue;
        };
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let mut output = fs::File::create(&path).map_err(|e| e.to_string())?;
        let mut limited = (&mut entry).take(remaining.saturating_add(1));
        let written = std::io::copy(&mut limited, &mut output).map_err(|e| e.to_string())?;
        if written > remaining {
            return Err("O conteúdo do ZIP excede o limite permitido.".into());
        }
        total = total.saturating_add(written);
        extracted += 1;
    }
    Ok(extracted)
}

fn read_server_export_manifest_blocking(path: PathBuf) -> Result<ServerExportManifest, String> {
    let file = fs::File::open(&path).map_err(|e| e.to_string())?;
    let mut archive = ZipArchive::new(file).map_err(|e| e.to_string())?;
    let entry = archive
        .by_name(".shadowpainel-export.json")
        .map_err(|_| "O ZIP não foi exportado pelo ShadowPainel.".to_string())?;
    if entry.size() > 1024 * 1024 {
        return Err("O manifesto do ZIP é grande demais.".into());
    }
    let mut bytes = Vec::new();
    entry
        .take(1024 * 1024 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() > 1024 * 1024 {
        return Err("O manifesto do ZIP é grande demais.".into());
    }
    serde_json::from_slice::<ServerExportManifest>(&bytes)
        .map_err(|_| "O manifesto do ZIP é inválido.".to_string())
}

fn validate_server_export_manifest(manifest: &ServerExportManifest) -> Result<(), ApiErr> {
    if manifest.format != 1 {
        return Err(err(
            StatusCode::BAD_REQUEST,
            "Esta versão do arquivo de exportação não é suportada.",
        ));
    }
    if manifest.server_name.trim().is_empty()
        || manifest.version.trim().is_empty()
        || !valid_loader(&manifest.loader)
        || !(1..=64).contains(&manifest.memory_limit_gb)
    {
        return Err(err(
            StatusCode::BAD_REQUEST,
            "O manifesto da exportação está incompleto.",
        ));
    }
    if manifest.server_name.chars().count() > 120 || manifest.version.chars().count() > 64 {
        return Err(err(
            StatusCode::BAD_REQUEST,
            "O manifesto da exportação contém valores inválidos.",
        ));
    }
    Ok(())
}

async fn save_upload(body: Body, path: &Path, max_bytes: u64) -> Result<u64, ApiErr> {
    let mut file = tokio::fs::File::create(path).await.map_err(|e| {
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Falha ao preparar o upload: {e}"),
        )
    })?;
    let mut stream = body.into_data_stream();
    let mut total = 0u64;
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|e| {
            err(
                StatusCode::BAD_REQUEST,
                format!("Falha ao receber o arquivo: {e}"),
            )
        })?;
        total = total.saturating_add(chunk.len() as u64);
        if total > max_bytes {
            return Err(err(
                StatusCode::PAYLOAD_TOO_LARGE,
                "O ZIP do servidor é grande demais.",
            ));
        }
        file.write_all(&chunk).await.map_err(|e| {
            err(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Falha ao gravar o upload: {e}"),
            )
        })?;
    }
    file.flush().await.map_err(|e| {
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Falha ao gravar o upload: {e}"),
        )
    })?;
    Ok(total)
}

async fn export_server(State(app): State<AppState>) -> Result<Json<Value>, ApiErr> {
    let (base, server_name, version, loader, memory_limit_gb, installed) = {
        let i = app.0.lock().await;
        let dir = expand(&i.cfg.server_dir);
        (
            dir.clone(),
            i.cfg.server_name.clone(),
            i.cfg.version.clone(),
            i.cfg.loader.clone(),
            i.cfg.memory_limit_gb,
            detect_launch(&dir).is_some(),
        )
    };
    if !installed {
        return Err(err(
            StatusCode::BAD_REQUEST,
            "Nenhum servidor instalado para exportar.",
        ));
    }

    let downloads = downloads_dir();
    tokio::fs::create_dir_all(&downloads).await.map_err(|e| {
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Falha ao preparar a pasta Downloads: {e}"),
        )
    })?;
    let manifest = ServerExportManifest {
        format: 1,
        app_version: APP_VERSION.into(),
        exported_at: Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
        server_name,
        version,
        loader,
        memory_limit_gb,
    };
    validate_server_export_manifest(&manifest)?;
    let destination = unique_export_path(&downloads, &manifest.server_name);

    {
        let mut i = app.0.lock().await;
        if i.status != Status::Offline || i.installing {
            return Err(err(
                StatusCode::CONFLICT,
                "Pare o servidor e aguarde instalações antes de exportar.",
            ));
        }
        i.installing = true;
        i.transferring = true;
        i.push("Preparando exportação do servidor…", "muted");
    }

    let temp = downloads.join(format!(".shadowpainel-export-{}.zip", new_trash_token()));
    let base_copy = base.clone();
    let temp_copy = temp.clone();
    let manifest_copy = manifest.clone();
    let result = match tokio::task::spawn_blocking(move || {
        create_server_export_blocking(&base_copy, &temp_copy, &manifest_copy)
    })
    .await
    {
        Ok(result) => result,
        Err(e) => Err(e.to_string()),
    };
    let result = match result {
        Ok(size) => match tokio::fs::rename(&temp, &destination).await {
            Ok(()) => Ok(size),
            Err(e) => {
                let _ = tokio::fs::remove_file(&temp).await;
                Err(format!("Falha ao finalizar o arquivo: {e}"))
            }
        },
        Err(e) => {
            let _ = tokio::fs::remove_file(&temp).await;
            Err(e)
        }
    };

    let mut i = app.0.lock().await;
    i.installing = false;
    i.transferring = false;
    match result {
        Ok(size) => {
            i.push(
                format!("Servidor exportado para {}.", destination.display()),
                "success",
            );
            Ok(Json(json!({
                "ok": true,
                "path": destination.display().to_string(),
                "filename": destination.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default(),
                "size": size,
            })))
        }
        Err(e) => {
            i.push("Falha ao exportar o servidor. Veja o aviso.", "error");
            Err(err(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Falha ao exportar o servidor: {e}"),
            ))
        }
    }
}

#[derive(Deserialize)]
struct ImportServerExportQuery {
    server_dir: String,
}

async fn import_server_export(
    State(app): State<AppState>,
    axum::extract::Query(req): axum::extract::Query<ImportServerExportQuery>,
    body: Body,
) -> ApiResult {
    if req.server_dir.trim().is_empty() {
        return Err(err(
            StatusCode::BAD_REQUEST,
            "Informe a pasta de destino do servidor.",
        ));
    }
    let dir = expand(req.server_dir.trim());
    if dir.as_os_str().is_empty() {
        return Err(err(StatusCode::BAD_REQUEST, "Pasta de destino inválida."));
    }
    let parent = dir
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));
    tokio::fs::create_dir_all(&parent).await.map_err(|e| {
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Falha ao preparar a pasta de destino: {e}"),
        )
    })?;

    let existed = match tokio::fs::metadata(&dir).await {
        Ok(metadata) if metadata.is_dir() => true,
        Ok(_) => {
            return Err(err(
                StatusCode::CONFLICT,
                "O destino existe, mas não é uma pasta.",
            ));
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
        Err(e) => {
            return Err(err(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Falha ao verificar a pasta de destino: {e}"),
            ));
        }
    };
    if existed {
        let mut entries = tokio::fs::read_dir(&dir).await.map_err(|e| {
            err(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Falha ao verificar a pasta de destino: {e}"),
            )
        })?;
        let has_entries = entries
            .next_entry()
            .await
            .map_err(|e| {
                err(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    format!("Falha ao verificar a pasta de destino: {e}"),
                )
            })?
            .is_some();
        if has_entries {
            return Err(err(
                StatusCode::CONFLICT,
                "A pasta de destino precisa estar vazia para importar o servidor.",
            ));
        }
    }

    {
        let mut i = app.0.lock().await;
        if i.status != Status::Offline || i.installing {
            return Err(err(
                StatusCode::CONFLICT,
                "Pare o servidor e aguarde instalações antes de importar.",
            ));
        }
        i.installing = true;
        i.transferring = true;
        i.push("Recebendo servidor exportado…", "muted");
    }

    let token = new_trash_token();
    let zip_path = parent.join(format!(".shadowpainel-import-{token}.zip"));
    let staging = parent.join(format!(".shadowpainel-import-{token}"));
    let result: Result<(ServerExportManifest, u64), ApiErr> = (async {
        let uploaded = save_upload(body, &zip_path, MAX_SERVER_EXPORT_BYTES).await?;
        if uploaded < 22 {
            return Err(err(
                StatusCode::BAD_REQUEST,
                "O ZIP enviado está vazio ou é inválido.",
            ));
        }
        let manifest_path = zip_path.clone();
        let manifest = tokio::task::spawn_blocking(move || {
            read_server_export_manifest_blocking(manifest_path)
        })
        .await
        .map_err(|e| {
            err(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Falha ao ler o ZIP: {e}"),
            )
        })?
        .map_err(|e| err(StatusCode::BAD_REQUEST, e))?;
        validate_server_export_manifest(&manifest)?;

        let zip_copy = zip_path.clone();
        let staging_copy = staging.clone();
        tokio::task::spawn_blocking(move || extract_server_export_blocking(zip_copy, staging_copy))
            .await
            .map_err(|e| {
                err(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    format!("Falha ao extrair o ZIP: {e}"),
                )
            })?
            .map_err(|e| {
                err(
                    StatusCode::BAD_REQUEST,
                    format!("Falha ao extrair o ZIP: {e}"),
                )
            })?;

        if detect_launch(&staging).is_none() {
            return Err(err(
                StatusCode::BAD_REQUEST,
                "O ZIP não contém um servidor válido.",
            ));
        }
        if existed {
            tokio::fs::remove_dir(&dir).await.map_err(|e| {
                err(
                    StatusCode::CONFLICT,
                    format!("A pasta de destino mudou durante a importação: {e}"),
                )
            })?;
        }
        tokio::fs::rename(&staging, &dir).await.map_err(|e| {
            err(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Falha ao concluir a importação: {e}"),
            )
        })?;
        Ok((manifest, uploaded))
    })
    .await;

    let _ = tokio::fs::remove_file(&zip_path).await;
    if result.is_err() {
        let _ = tokio::fs::remove_dir_all(&staging).await;
    }

    let (manifest, uploaded) = match result {
        Ok(value) => value,
        Err(e) => {
            let mut i = app.0.lock().await;
            i.installing = false;
            i.transferring = false;
            i.push("Falha ao importar o servidor. Veja o aviso.", "error");
            return Err(e);
        }
    };

    let mut i = app.0.lock().await;
    i.installing = false;
    i.transferring = false;
    i.cfg.server_name = manifest.server_name;
    i.cfg.version = manifest.version;
    i.cfg.loader = manifest.loader;
    i.cfg.server_dir = req.server_dir.trim().into();
    i.cfg.memory_limit_gb = manifest.memory_limit_gb;
    i.persist().await.map_err(|e| {
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Servidor importado, mas falhou ao gravar a configuração: {e}"),
        )
    })?;
    let imported_name = i.cfg.server_name.clone();
    i.push(
        format!(
            "Servidor importado ({imported_name} de ZIP, {} MB).",
            uploaded / (1024 * 1024)
        ),
        "success",
    );
    Ok(Json(view(&mut i)))
}

#[cfg(windows)]
fn hide_console_window(command: &mut Command) {
    command.creation_flags(0x08000000);
}

#[cfg(windows)]
fn show_console_window(command: &mut Command) {
    // CREATE_NEW_CONSOLE: o Terraria recebe stdin/stdout diretamente do
    // console nativo do Windows, sem passar pelo campo de texto do painel.
    command.creation_flags(0x00000010);
}

#[cfg(windows)]
fn prepare_terraria_windows_batch(dir: &Path) -> Result<PathBuf, String> {
    prepare_terraria_server_config(dir, &TerrariaWorldConfig::default())?;
    let batch = dir.join("start-server.bat");
    let panel_batch = dir.join("ShadowPainel-Terraria.bat");
    // O BAT usa a janela real do Windows. Não limpe a tela nem reinicie em
    // loop: ambos escondem a mensagem real quando o Terraria falha antes
    // de iniciar (XNA, DLL, permissões ou configuração inválida).
    let content = concat!(
        "@echo on\r\n",
        "title Terraria Server - ShadowPainel\r\n",
        "pushd \"%~dp0\"\r\n",
        "set \"SHADOWPAINEL_LOG=%~dp0ShadowPainel-Terraria-startup.log\"\r\n",
        ">\"%SHADOWPAINEL_LOG%\" echo ShadowPainel Terraria diagnostico\r\n",
        ">>\"%SHADOWPAINEL_LOG%\" echo Data: %DATE% %TIME%\r\n",
        ">>\"%SHADOWPAINEL_LOG%\" echo Pasta: %CD%\r\n",
        "echo.\r\n",
        "echo ShadowPainel: iniciando TerrariaServer.exe\r\n",
        "echo Pasta: %CD%\r\n",
        ">>\"%SHADOWPAINEL_LOG%\" echo TerrariaServer.exe sera executado com serverconfig.txt\r\n",
        "if not exist \"TerrariaServer.exe\" (\r\n",
        "  echo ERRO: TerrariaServer.exe nao foi encontrado nesta pasta.\r\n",
        "  >>\"%SHADOWPAINEL_LOG%\" echo ERRO: TerrariaServer.exe nao foi encontrado nesta pasta.\r\n",
        "  pause\r\n",
        "  exit /b 1\r\n",
        ")\r\n",
        "if not exist \"serverconfig.txt\" (\r\n",
        "  echo ERRO: serverconfig.txt nao foi encontrado nesta pasta.\r\n",
        "  >>\"%SHADOWPAINEL_LOG%\" echo ERRO: serverconfig.txt nao foi encontrado nesta pasta.\r\n",
        "  pause\r\n",
        "  exit /b 1\r\n",
        ")\r\n",
        "echo.\r\n",
        "TerrariaServer.exe -config serverconfig.txt\r\n",
        "set SERVER_EXIT=%ERRORLEVEL%\r\n",
        ">>\"%SHADOWPAINEL_LOG%\" echo TerrariaServer.exe encerrou com codigo %SERVER_EXIT% em %DATE% %TIME%\r\n",
        "echo.\r\n",
        "echo TerrariaServer.exe encerrou com codigo %SERVER_EXIT%.\r\n",
        "echo Diagnostico salvo em: %SHADOWPAINEL_LOG%\r\n",
        "echo O console permanecera aberto para leitura do erro.\r\n",
        "pause\r\n",
        "popd\r\n"
    );
    if !batch.is_file() {
        fs::write(&batch, content).map_err(|error| {
            format!("não foi possível criar o start-server.bat oficial do Terraria: {error}")
        })?;
    }
    // A cópia do painel é sempre regenerada para corrigir instalações antigas,
    // mas o start-server.bat oficial nunca é sobrescrito quando já existe.
    fs::write(&panel_batch, content).map_err(|error| {
        format!("não foi possível criar o BAT diagnóstico do ShadowPainel: {error}")
    })?;
    Ok(panel_batch)
}

#[cfg(not(windows))]
fn hide_console_window(_command: &mut Command) {}

#[cfg(windows)]
fn open_terraria_batch(dir: &Path) -> std::io::Result<()> {
    let batch = dir.join("ShadowPainel-Terraria.bat");
    if !batch.is_file() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "start-server.bat não encontrado na pasta do servidor",
        ));
    }
    let dir = resolved_directory(dir)?;
    let mut command = Command::new("cmd.exe");
    command
        .args(["/D", "/K", "ShadowPainel-Terraria.bat"])
        .current_dir(dir)
        // CREATE_NEW_CONSOLE: executar o BAT na janela cmd real, sem
        // substituir os handles de entrada/saída que o console fornece.
        .creation_flags(0x00000010);
    command.spawn().map(|_| ())
}

fn open_folder_in_file_manager(dir: &Path) -> std::io::Result<()> {
    let mut command = if cfg!(windows) {
        let dir = resolved_directory(dir)?;
        let explorer = std::env::var_os("WINDIR")
            .map(|windir| PathBuf::from(windir).join("explorer.exe"))
            .unwrap_or_else(|| PathBuf::from("explorer.exe"));
        let mut command = Command::new(explorer);
        // Sem canonicalização, o Explorer abre Documentos quando o caminho
        // configurado é relativo ou não existe no processo do desktop.
        command.arg("/e,").arg(dir);
        command
    } else if cfg!(target_os = "macos") {
        let mut command = Command::new("open");
        command.arg(dir);
        command
    } else {
        let mut command = Command::new("xdg-open");
        command.arg(dir);
        command
    };
    hide_console_window(&mut command);
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|_| ())
}

async fn open_export_folder() -> Result<Json<Value>, ApiErr> {
    let dir = downloads_dir();
    tokio::fs::create_dir_all(&dir).await.map_err(|e| {
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Falha ao preparar a pasta Downloads: {e}"),
        )
    })?;
    let dir = resolved_directory(&dir).map_err(|e| {
        err(
            StatusCode::BAD_REQUEST,
            format!("A pasta não pôde ser resolvida: {e}"),
        )
    })?;
    open_folder_in_file_manager(&dir).map_err(|e| {
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Não foi possível abrir a pasta: {e}"),
        )
    })?;
    Ok(Json(
        json!({ "ok": true, "path": dir.display().to_string() }),
    ))
}

async fn accept_eula(State(app): State<AppState>) -> Result<Json<Value>, ApiErr> {
    let i = app.0.lock().await;
    let dir = expand(&i.cfg.server_dir);
    let eula_path = dir.join("eula.txt");
    tokio::fs::create_dir_all(&dir).await.map_err(|e| {
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Falha ao criar pasta: {e}"),
        )
    })?;

    let content = format!(
        "# EULA aceita via ShadowPainel em {}\neula=true\n",
        Local::now()
    );
    tokio::fs::write(&eula_path, content).await.map_err(|e| {
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Falha ao escrever eula.txt: {e}"),
        )
    })?;

    Ok(Json(json!({ "ok": true, "message": "EULA aceita." })))
}

#[derive(Deserialize)]
struct JavaEnsureRequest {
    #[serde(default)]
    version: Option<String>,
}

async fn java_ensure(State(app): State<AppState>, Json(req): Json<JavaEnsureRequest>) -> ApiResult {
    let version = {
        let i = app.0.lock().await;
        if i.installing {
            return Err(err(
                StatusCode::CONFLICT,
                "Aguarde a instalação terminar antes de preparar o Java.",
            ));
        }
        req.version
            .filter(|version| !version.trim().is_empty())
            .unwrap_or_else(|| i.cfg.version.clone())
    };
    ensure_java_for_version(&app, &version).await?;
    let mut i = app.0.lock().await;
    Ok(Json(view(&mut i)))
}

#[derive(Deserialize)]
struct ParallelServerRequest {
    server_dir: String,
}

async fn java_for_profile(profile: &Config) -> Result<String, ApiErr> {
    let required = java_major_for_version(&profile.version);
    if detect_java_major(&profile.java_path).await == Some(required) {
        return Ok(profile.java_path.clone());
    }
    if let Some(path) = managed_java_path(required) {
        return Ok(path.to_string_lossy().into_owned());
    }
    let path = install_managed_java(required).await?;
    Ok(path.to_string_lossy().into_owned())
}

#[cfg(windows)]
const XNA_CORE_ASSEMBLIES: &[(&str, &str)] = &[
    ("Microsoft.Xna.Framework", "Microsoft.Xna.Framework.dll"),
    (
        "Microsoft.Xna.Framework.Game",
        "Microsoft.Xna.Framework.Game.dll",
    ),
    (
        "Microsoft.Xna.Framework.Graphics",
        "Microsoft.Xna.Framework.Graphics.dll",
    ),
    (
        "Microsoft.Xna.Framework.Xact",
        "Microsoft.Xna.Framework.Xact.dll",
    ),
];

#[cfg(windows)]
const XNA_NATIVE_DLLS: &[&str] = &[
    "xactengine3_7.dll",
    "xactengine3_6.dll",
    "xinput1_3.dll",
    "d3dx9_43.dll",
    "d3dcompiler_43.dll",
];

#[cfg(windows)]
fn xna_gac_root() -> PathBuf {
    let windows = std::env::var_os("WINDIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    windows.join(r"Microsoft.NET\assembly\GAC_32")
}

#[cfg(windows)]
fn xna_gac_file(assembly: &str, file: &str) -> PathBuf {
    xna_gac_root()
        .join(assembly)
        .join(r"v4.0_4.0.0.0__842cf8be1de50553")
        .join(file)
}

#[cfg(windows)]
fn xna_assembly_installed() -> bool {
    // O XNA 4 usa o GAC do CLR 4, em Microsoft.NET (não o GAC legado em
    // Windows\assembly). As pastas References do XNA Game Studio não contam:
    // elas podem conter apenas assemblies de desenvolvimento.
    XNA_CORE_ASSEMBLIES
        .iter()
        .all(|(assembly, file)| xna_gac_file(assembly, file).is_file())
}

#[cfg(windows)]
fn xna_native_runtime_installed() -> bool {
    let windows = std::env::var_os("WINDIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    let syswow64 = windows.join("SysWOW64");
    // O XNA 4.0 (base do Terraria) carrega a engine XACT 3.7 em
    // `xactengine3_7.dll`. Versões anteriores (3.6) não substituem essa
    // dependência; por isso exigimos a 3.7 aqui. Aceitar a 3.6 faria o
    // ShadowPainel pular a instalação do DirectX e depois falhar ao preparar
    // as DLLs nativas junto do Terraria.
    syswow64.join("xactengine3_7.dll").is_file() && syswow64.join("xinput1_3.dll").is_file()
}

#[cfg(windows)]
fn xna_local_runtime_installed(dir: &Path) -> bool {
    XNA_CORE_ASSEMBLIES
        .iter()
        .all(|(_, file)| dir.join(file).is_file())
}

#[cfg(windows)]
fn stage_xna_native_runtime(dir: &Path) -> Result<(), String> {
    let windows = std::env::var_os("WINDIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    let system32 = windows.join("SysWOW64");
    for file in XNA_NATIVE_DLLS {
        let source = system32.join(file);
        if source.is_file() {
            fs::copy(&source, dir.join(file)).map_err(|error| {
                format!(
                    "não foi possível copiar a DLL nativa {} para a pasta do Terraria: {error}",
                    source.display()
                )
            })?;
        }
    }
    let required = ["xactengine3_7.dll", "xinput1_3.dll"];
    if let Some(file) = required.iter().find(|file| !dir.join(file).is_file()) {
        return Err(format!(
            "a DLL nativa {} não foi encontrada no SysWOW64 nem na pasta do Terraria",
            file
        ));
    }
    Ok(())
}

#[cfg(windows)]
fn stage_xna_runtime(dir: &Path) -> Result<(), String> {
    for (assembly, file) in XNA_CORE_ASSEMBLIES {
        let source = xna_gac_file(assembly, file);
        let destination = dir.join(file);
        fs::copy(&source, &destination).map_err(|error| {
            format!(
                "não foi possível copiar {} para a pasta do Terraria: {error}",
                source.display()
            )
        })?;
    }
    if !xna_local_runtime_installed(dir) {
        return Err(
            "os assemblies XNA foram instalados, mas não puderam ser preparados junto do Terraria."
                .into(),
        );
    }
    stage_xna_native_runtime(dir)?;
    Ok(())
}

#[cfg(windows)]
fn bundled_xna_installer() -> Option<PathBuf> {
    let executable = std::env::current_exe().ok()?;
    let mut candidates = Vec::new();
    for directory in executable.ancestors() {
        candidates.push(directory.join("xnafx40_redist.msi"));
        candidates.push(directory.join("resources").join("xnafx40_redist.msi"));
    }
    candidates.into_iter().find(|path| path.is_file())
}

/// Pacote oficial do DirectX End-User Runtime (June 2010). É a origem das DLLs
/// nativas exigidas pelo XNA 4.0 / Terraria (`xactengine3_7.dll`,
/// `xinput1_3.dll`, `d3dx9_43.dll`, `d3dcompiler_43.dll`), que o pacote
/// gerenciado do XNA (`xnafx40_redist.msi`) não inclui.
#[cfg(windows)]
const DIRECTX_REDIST_URL: &str =
    "https://download.microsoft.com/download/8/4/A/84A35BF1-DAFE-4AE8-82AF-AD2AE20B6B14/directx_Jun2010_redist.exe";

/// Executa um trecho PowerShell de forma elevada (UAC). O `script` deve
/// terminar com `exit <código>`; o valor devolvido é o código de saída.
#[cfg(windows)]
async fn run_elevated(script: &str) -> Result<i32, String> {
    let bytes = script
        .encode_utf16()
        .flat_map(|value| value.to_le_bytes())
        .collect::<Vec<u8>>();
    let encoded = BASE64.encode(bytes);
    let status = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-EncodedCommand", &encoded])
        .status()
        .await
        .map_err(|error| format!("não foi possível solicitar a elevação (UAC): {error}"))?;
    Ok(status.code().unwrap_or_default())
}

/// Instala o Microsoft XNA Framework 4.0 (assemblies gerenciados) a partir do
/// `xnafx40_redist.msi` distribuído junto do ShadowPainel.
#[cfg(windows)]
async fn install_xna_framework() -> Result<(), String> {
    let installer = bundled_xna_installer().ok_or_else(|| {
        "O Terraria precisa do Microsoft XNA Framework 4.0. O arquivo xnafx40_redist.msi não foi encontrado junto do ShadowPainel.".to_string()
    })?;
    let repair = xna_assembly_installed();
    let install_switch = if repair { "/fa" } else { "/i" };
    let status = Command::new("msiexec.exe")
        .args([install_switch])
        .arg(&installer)
        .args(["/passive", "/norestart"])
        .status()
        .await
        .map_err(|error| format!("não foi possível executar o instalador XNA: {error}"))?;
    let code = status.code().unwrap_or_default();
    if (!status.success() && code != 3010) || !xna_assembly_installed() {
        let installer_text = installer.to_string_lossy().replace('\'', "''");
        let arguments = format!("{install_switch} \"{installer_text}\" /passive /norestart");
        let script = format!(
            "$p = Start-Process -FilePath 'msiexec.exe' -Verb RunAs -ArgumentList '{arguments}' -Wait -PassThru; exit $p.ExitCode"
        );
        let elevated_code = run_elevated(&script).await?;
        if elevated_code != 0 && elevated_code != 3010 && !xna_assembly_installed() {
            return Err(format!(
                "o instalador XNA terminou com os códigos {code} e {elevated_code}; execute {} como administrador e tente novamente",
                installer.display()
            ));
        }
    }
    if !xna_assembly_installed() {
        return Err(
            "o instalador XNA terminou, mas Microsoft.Xna.Framework.dll não foi encontrado. "
                .to_string(),
        );
    }
    Ok(())
}

/// Baixa e instala o DirectX End-User Runtime (June 2010). O XNA 4.0 depende
/// das DLLs nativas desse pacote; sem elas o Terraria falha ao iniciar.
#[cfg(windows)]
async fn install_directx_runtime() -> Result<(), String> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(900))
        .build()
        .map_err(|error| format!("não foi possível criar o cliente HTTP do DirectX: {error}"))?;
    let bytes = client
        .get(DIRECTX_REDIST_URL)
        .header("User-Agent", format!("ShadowPainel/{APP_VERSION}"))
        .send()
        .await
        .map_err(|error| format!("falha ao baixar o DirectX: {error}"))?
        .error_for_status()
        .map_err(|error| format!("o download do DirectX foi recusado: {error}"))?
        .bytes()
        .await
        .map_err(|error| format!("falha ao ler o pacote do DirectX: {error}"))?;
    if bytes.len() < 50_000_000 {
        return Err("o pacote do DirectX chegou incompleto. Tente novamente.".into());
    }
    let root = std::env::temp_dir().join("ShadowPainel-directx");
    let extract = root.join("extracted");
    let _ = tokio::fs::remove_dir_all(&root).await;
    tokio::fs::create_dir_all(&extract)
        .await
        .map_err(|error| format!("falha ao preparar a pasta do DirectX: {error}"))?;
    let setup = root.join("directx_Jun2010_redist.exe");
    tokio::fs::write(&setup, &bytes)
        .await
        .map_err(|error| format!("falha ao salvar o pacote do DirectX: {error}"))?;
    // O pacote é um autoextrator IExpress: /Q (silencioso), /C (apenas extrai,
    // sem executar) e /T:<destino>, para então elevarmos o DXSETUP.
    let extract_status = Command::new(&setup)
        .arg("/Q")
        .arg("/C")
        .arg(format!("/T:{}", extract.display()))
        .status()
        .await
        .map_err(|error| format!("falha ao extrair o DirectX: {error}"))?;
    let dsetup = extract.join("DXSETUP.exe");
    if !extract_status.success() || !dsetup.is_file() {
        let _ = tokio::fs::remove_dir_all(&root).await;
        return Err("não foi possível extrair o pacote do DirectX.".into());
    }
    // A instalação grava em SysWOW64 e exige elevação (UAC).
    let dsetup_text = dsetup.to_string_lossy().replace('\'', "''");
    let workdir_text = extract.to_string_lossy().replace('\'', "''");
    let script = format!(
        "$p = Start-Process -FilePath '{dsetup_text}' -ArgumentList '/silent' -WorkingDirectory '{workdir_text}' -Verb RunAs -Wait -PassThru; exit $p.ExitCode"
    );
    let code = run_elevated(&script).await?;
    let _ = tokio::fs::remove_dir_all(&root).await;
    if xna_native_runtime_installed() {
        return Ok(());
    }
    Err(format!(
        "o instalador do DirectX terminou com o código {code}, mas as DLLs nativas continuam ausentes; reinicie o Windows e execute o ShadowPainel como administrador"
    ))
}

#[cfg(windows)]
async fn ensure_terraria_xna(dir: &Path) -> Result<(), String> {
    // Não basta verificar se os arquivos existem na pasta do Terraria: uma
    // tentativa anterior pode ter deixado DLLs antigas, incompletas ou de
    // outra versão. Sempre que o runtime já estiver disponível, reencaminhamos
    // as cópias oficiais para o diretório do executável antes de iniciar.
    if xna_assembly_installed() && xna_native_runtime_installed() {
        return stage_xna_runtime(dir);
    }
    if !xna_assembly_installed() {
        install_xna_framework().await?;
    }
    // O XNA 4.0 depende das DLLs nativas do DirectX End-User Runtime (June
    // 2010), que o pacote gerenciado não fornece.
    if !xna_native_runtime_installed() {
        install_directx_runtime().await?;
    }
    if !xna_assembly_installed() {
        return Err(
            "o instalador XNA terminou, mas Microsoft.Xna.Framework.dll não foi encontrado. "
                .to_string(),
        );
    }
    if !xna_native_runtime_installed() {
        return Err(
            "o runtime nativo do DirectX (XACT/XInput) não foi encontrado; execute o ShadowPainel como administrador e tente novamente.".to_string(),
        );
    }
    stage_xna_runtime(dir)
}

/// Emulador mínimo de terminal para o console do Terraria no Windows.
///
/// O TerrariaServer redesenha o menu de criação e a lista de mundos com
/// `Console.Clear()` e posicionamento de cursor. Como o ConPTY entrega esse
/// desenho como sequências de escape, aplicamos os comandos de limpeza,
/// cursor e escrita em uma grade de células para exibir a tela atual em vez de
/// apenas anexar linhas ao console.
#[cfg(windows)]
struct TermScreen {
    rows: usize,
    cols: usize,
    cells: Vec<Vec<char>>,
    row: usize,
    col: usize,
}

#[cfg(windows)]
impl TermScreen {
    fn new(rows: usize, cols: usize) -> Self {
        let rows = rows.max(1);
        let cols = cols.max(1);
        Self {
            rows,
            cols,
            cells: vec![vec![' '; cols]; rows],
            row: 0,
            col: 0,
        }
    }

    fn blank_row(&self) -> Vec<char> {
        vec![' '; self.cols]
    }

    fn newline(&mut self) {
        if self.row + 1 < self.rows {
            self.row += 1;
        } else {
            self.cells.remove(0);
            self.cells.push(self.blank_row());
        }
    }

    fn put_char(&mut self, ch: char) {
        if self.col >= self.cols {
            self.col = 0;
            self.newline();
        }
        self.cells[self.row][self.col] = ch;
        self.col += 1;
    }

    fn move_up(&mut self, n: usize) {
        self.row = self.row.saturating_sub(n);
    }

    fn move_down(&mut self, n: usize) {
        self.row = (self.row + n).min(self.rows - 1);
    }

    fn move_right(&mut self, n: usize) {
        self.col = (self.col + n).min(self.cols - 1);
    }

    fn move_left(&mut self, n: usize) {
        self.col = self.col.saturating_sub(n);
    }

    fn erase_line(&mut self, mode: u32) {
        let row_index = self.row.min(self.rows - 1);
        let col = self.col.min(self.cols - 1);
        let (start, end) = match mode {
            1 => (0, col + 1),
            2 => (0, self.cols),
            _ => (col, self.cols),
        };
        let row = &mut self.cells[row_index];
        for cell in row.iter_mut().take(end).skip(start) {
            *cell = ' ';
        }
    }

    fn erase_display(&mut self, mode: u32) {
        if mode == 2 || mode == 3 {
            let blank = self.blank_row();
            for row in self.cells.iter_mut() {
                *row = blank.clone();
            }
            return;
        }
        self.erase_line(if mode == 1 { 1 } else { 0 });
        let (start, end) = if mode == 1 {
            (0, self.row.min(self.rows))
        } else {
            ((self.row + 1).min(self.rows), self.rows)
        };
        let blank = self.blank_row();
        for row in self.cells.iter_mut().take(end).skip(start) {
            *row = blank.clone();
        }
    }

    fn apply_csi(&mut self, params: &str, final_byte: char) {
        let numeric = params.trim_start_matches(|c: char| matches!(c, '?' | '>' | '<' | '=' | '!'));
        let nums: Vec<u32> = if numeric.is_empty() {
            Vec::new()
        } else {
            numeric
                .split(';')
                .map(|part| part.parse::<u32>().unwrap_or(0))
                .collect()
        };
        let amount = |index: usize| -> usize {
            match nums.get(index).copied() {
                Some(0) | None => 1,
                Some(value) => value as usize,
            }
        };
        match final_byte {
            'A' | 'e' => self.move_up(amount(0)),
            'B' => self.move_down(amount(0)),
            'C' | 'a' => self.move_right(amount(0)),
            'D' => self.move_left(amount(0)),
            'E' => {
                self.move_down(amount(0));
                self.col = 0;
            }
            'F' => {
                self.move_up(amount(0));
                self.col = 0;
            }
            'G' | '`' => self.col = amount(0).saturating_sub(1).min(self.cols - 1),
            'H' | 'f' => {
                self.row = amount(0).saturating_sub(1).min(self.rows - 1);
                self.col = amount(1).saturating_sub(1).min(self.cols - 1);
            }
            'J' => self.erase_display(nums.first().copied().unwrap_or(0)),
            'K' => self.erase_line(nums.first().copied().unwrap_or(0)),
            _ => {}
        }
    }

    /// Consome uma sequência de escape que começa em `chars[start]` (ESC).
    /// Devolve o índice seguinte ou `None` quando a sequência está incompleta.
    fn consume_escape(&mut self, chars: &[char], start: usize) -> Option<usize> {
        let mut index = start + 1;
        if index >= chars.len() {
            return None;
        }
        match chars[index] {
            '[' => {
                index += 1;
                let param_start = index;
                while index < chars.len() {
                    let current = chars[index];
                    if ('\u{40}'..='\u{7e}').contains(&current) {
                        let params: String = chars[param_start..index].iter().collect();
                        self.apply_csi(&params, current);
                        return Some(index + 1);
                    }
                    if !('\u{20}'..='\u{3f}').contains(&current) {
                        return Some(index + 1);
                    }
                    index += 1;
                }
                None
            }
            ']' => {
                index += 1;
                while index < chars.len() {
                    if chars[index] == '\u{7}' {
                        return Some(index + 1);
                    }
                    if chars[index] == '\u{1b}' {
                        if index + 1 >= chars.len() {
                            return None;
                        }
                        if chars[index + 1] == '\\' {
                            return Some(index + 2);
                        }
                    }
                    index += 1;
                }
                None
            }
            '(' | ')' | '*' | '+' | '#' | '%' => {
                if index + 1 < chars.len() {
                    Some(index + 2)
                } else {
                    None
                }
            }
            _ => Some(index + 1),
        }
    }

    /// Aplica um trecho de saída do ConPTY. Devolve o sufixo incompleto
    /// (por exemplo, uma sequência de escape cortada no meio) para a próxima
    /// leitura.
    fn feed(&mut self, input: &str) -> String {
        let chars: Vec<char> = input.chars().collect();
        let mut index = 0;
        while index < chars.len() {
            let current = chars[index];
            match current {
                '\u{1b}' => match self.consume_escape(&chars, index) {
                    Some(next) => index = next,
                    None => return chars[index..].iter().collect(),
                },
                '\n' => {
                    self.newline();
                    index += 1;
                }
                '\r' => {
                    self.col = 0;
                    index += 1;
                }
                '\u{8}' => {
                    self.col = self.col.saturating_sub(1);
                    index += 1;
                }
                '\t' => {
                    self.col = (((self.col / 8) + 1) * 8).min(self.cols - 1);
                    index += 1;
                }
                control if (control as u32) < 0x20 => {
                    index += 1;
                }
                printable => {
                    self.put_char(printable);
                    index += 1;
                }
            }
        }
        String::new()
    }

    fn lines(&self) -> Vec<String> {
        let mut lines: Vec<String> = self
            .cells
            .iter()
            .map(|row| {
                row.iter()
                    .copied()
                    .collect::<String>()
                    .trim_end()
                    .to_string()
            })
            .collect();
        while lines.last().is_some_and(|line| line.is_empty()) {
            lines.pop();
        }
        lines
    }
}

/// Substitui o conteúdo do console pela tela atual do terminal do Terraria.
#[cfg(windows)]
fn set_console_lines(i: &mut Inner, server_dir: &str, lines: Vec<String>) {
    let entries: VecDeque<LogLine> = lines
        .into_iter()
        .map(|text| LogLine {
            time: String::new(),
            kind: log_kind(&text).to_string(),
            text,
        })
        .collect();
    if i.cfg.server_dir == server_dir {
        i.logs = entries;
    } else {
        i.logs_by_server.insert(server_dir.to_owned(), entries);
    }
}

/// Responde à consulta de posição do cursor (ESC[6n) enviada pelo ConPTY.
#[cfg(windows)]
fn reply_dsr_query(writer: &Arc<StdMutex<Box<dyn StdWrite + Send>>>) {
    if let Ok(mut handle) = writer.lock() {
        let _ = handle.write_all(CONPTY_DSR_REPLY);
        let _ = handle.flush();
    }
}

#[cfg(windows)]
struct TerrariaPtyProcess {
    child: Box<dyn PtyChild + Send>,
    reader: Box<dyn Read + Send>,
    input: ProcessInput,
    writer: Arc<StdMutex<Box<dyn StdWrite + Send>>>,
    pid: Option<u32>,
}

#[cfg(windows)]
fn spawn_terraria_pty(
    dir: &Path,
    launch: &Launch,
    config_path: &Path,
) -> Result<TerrariaPtyProcess, String> {
    let Launch::Native(native) = launch else {
        return Err("Launcher Terraria inválido para ConPTY.".into());
    };
    let mut command = if native.to_ascii_lowercase().ends_with(".bat") {
        CommandBuilder::new("cmd.exe")
    } else {
        CommandBuilder::new(dir.join(native))
    };
    if native.to_ascii_lowercase().ends_with(".bat") {
        command.args(["/D", "/S", "/C", native]);
    } else {
        command.arg("-config");
        command.arg(config_path);
    }
    command.cwd(dir);
    let pty = native_pty_system();
    let pair = pty
        .openpty(PtySize {
            rows: 40,
            cols: 160,
            pixel_width: 0,
            pixel_height: 0,
        })
        .map_err(|e| format!("falha ao criar ConPTY: {e}"))?;
    let child = pair
        .slave
        .spawn_command(command)
        .map_err(|e| format!("falha ao iniciar Terraria no ConPTY: {e}"))?;
    let pid = child.process_id();
    let reader = pair
        .master
        .try_clone_reader()
        .map_err(|e| format!("falha ao abrir leitura do ConPTY: {e}"))?;
    let writer = pair
        .master
        .take_writer()
        .map_err(|e| format!("falha ao abrir escrita do ConPTY: {e}"))?;
    let writer: Arc<StdMutex<Box<dyn StdWrite + Send>>> = Arc::new(StdMutex::new(writer));
    Ok(TerrariaPtyProcess {
        child,
        reader,
        input: ProcessInput::Pty(writer.clone()),
        writer,
        pid,
    })
}

#[cfg(windows)]
async fn pump_terraria_pty(
    app: AppState,
    server_dir: String,
    mut reader: Box<dyn Read + Send>,
    writer: Arc<StdMutex<Box<dyn StdWrite + Send>>>,
) {
    let (tx, mut rx) = mpsc::unbounded_channel::<Vec<u8>>();
    tokio::task::spawn_blocking(move || {
        let mut bytes = [0_u8; 4096];
        loop {
            match reader.read(&mut bytes) {
                Ok(0) | Err(_) => {
                    break;
                }
                Ok(count) => {
                    if tx.send(bytes[..count].to_vec()).is_err() {
                        break;
                    }
                }
            }
        }
    });
    // O TerrariaServer limpa a tela e redesenha o menu com sequências de escape.
    // Um emulador de terminal mínimo aplica essas sequências para que o console
    // mostre a tela atual (menu de criação, lista de mundos) em vez de apenas
    // anexar linhas.
    let mut screen = TermScreen::new(40, 160);
    let mut pending = String::new();
    loop {
        let next = if pending.is_empty() {
            rx.recv().await
        } else {
            // Há uma sequência de escape incompleta: espera um pouco por mais
            // bytes antes de renderizar o que já chegou.
            match tokio::time::timeout(Duration::from_millis(60), rx.recv()).await {
                Ok(value) => value,
                Err(_) => {
                    let mut i = app.0.lock().await;
                    set_console_lines(&mut i, &server_dir, screen.lines());
                    continue;
                }
            }
        };
        let Some(bytes) = next else {
            break;
        };
        pending.push_str(&String::from_utf8_lossy(&bytes));
        if contains_dsr_query(pending.as_bytes()) {
            reply_dsr_query(&writer);
        }
        pending = screen.feed(&pending);
        let mut i = app.0.lock().await;
        set_console_lines(&mut i, &server_dir, screen.lines());
    }
    if !pending.is_empty() {
        screen.feed(&pending);
    }
    let mut i = app.0.lock().await;
    set_console_lines(&mut i, &server_dir, screen.lines());
}

#[cfg(windows)]
async fn wait_terraria_pty(
    app: AppState,
    server_dir: String,
    mut child: Box<dyn PtyChild + Send>,
    kill_rx: oneshot::Receiver<()>,
) {
    let (kill_tx, kill_request_rx) = std::sync::mpsc::channel();
    tokio::spawn(async move {
        if kill_rx.await.is_ok() {
            let _ = kill_tx.send(());
        }
    });
    let result = tokio::task::spawn_blocking(move || loop {
        if kill_request_rx.try_recv().is_ok() {
            let _ = child.kill();
        }
        match child.try_wait() {
            Ok(Some(status)) => {
                break Ok(status);
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(100)),
            Err(error) => {
                break Err(error);
            }
        }
    })
    .await;
    let mut i = app.0.lock().await;
    let message = match result {
        Ok(Ok(status)) if status.exit_code() == 0xc0000142 => {
            "Terraria não conseguiu inicializar (0xc0000142). Instale o Microsoft XNA Framework 4.0 e o DirectX End-User Runtime (June 2010) e tente novamente.".into()
        }
        Ok(Ok(status)) => format!("Servidor Terraria encerrado ({status:?})."),
        Ok(Err(error)) => format!("Erro ao aguardar o Terraria: {error}"),
        Err(error) => format!("Erro na tarefa do Terraria: {error}"),
    };
    if i.cfg.server_dir == server_dir {
        i.status = Status::Offline;
        i.pid = None;
        i.stdin = None;
        i.kill_tx = None;
        i.players = 0;
        i.started = None;
        i.e4all_link = None;
        i.push(message, "warning");
    } else {
        i.parallel.remove(&server_dir);
        push_parallel_log(&mut i, &server_dir, message);
    }
}

fn push_parallel_log(i: &mut Inner, server_dir: &str, text: String) {
    let logs = i.logs_by_server.entry(server_dir.to_owned()).or_default();
    if logs.len() >= MAX_LOGS {
        logs.pop_front();
    }
    logs.push_back(LogLine {
        time: Local::now().format("%H:%M:%S").to_string(),
        kind: log_kind(&text).into(),
        text,
    });
}

async fn pump_parallel<R: AsyncRead + Unpin>(app: AppState, server_dir: String, reader: R) {
    pump(app, server_dir, reader).await;
}

async fn wait_parallel(
    app: AppState,
    server_dir: String,
    mut child: Child,
    kill_rx: oneshot::Receiver<()>,
) {
    let result = tokio::select! {
        r = child.wait() => r,
        k = kill_rx => {
            if k.is_ok() { let _ = child.kill().await; }
            child.wait().await
        }
    };
    let mut i = app.0.lock().await;
    i.parallel.remove(&server_dir);
    push_parallel_log(
        &mut i,
        &server_dir,
        match result {
            Ok(code) => format!("Servidor secundário encerrado ({code})."),
            Err(error) => format!("Erro ao aguardar servidor secundário: {error}"),
        },
    );
}

async fn start_parallel(
    State(app): State<AppState>,
    Json(req): Json<ParallelServerRequest>,
) -> Result<Json<Value>, ApiErr> {
    let profile = {
        let i = app.0.lock().await;
        if i.installing {
            return Err(err(
                StatusCode::CONFLICT,
                "Aguarde a instalação terminar antes de iniciar.",
            ));
        }
        if req.server_dir == i.cfg.server_dir {
            return Err(err(
                StatusCode::CONFLICT,
                "Este é o servidor selecionado; use o botão principal para iniciá-lo.",
            ));
        }
        if i.parallel
            .get(&req.server_dir)
            .is_some_and(|process| process.status != Status::Offline)
        {
            return Err(err(
                StatusCode::CONFLICT,
                "Este servidor já está em execução ou parando.",
            ));
        }
        i.profiles
            .iter()
            .find(|profile| profile.server_dir == req.server_dir)
            .cloned()
            .ok_or_else(|| err(StatusCode::NOT_FOUND, "Servidor não encontrado."))?
    };
    let dir = expand(&profile.server_dir);
    let launch = detect_launch(&dir).ok_or_else(|| {
        err(
            StatusCode::BAD_REQUEST,
            "Nenhum servidor instalado nesta pasta.",
        )
    })?;
    if profile.kind != "terraria" && !eula_accepted(&dir) {
        return Err(err(
            StatusCode::BAD_REQUEST,
            "Aceite a EULA antes de iniciar este servidor.",
        ));
    }
    let is_terraria = profile.kind == "terraria";
    #[cfg(windows)]
    if is_terraria {
        if profile.loader == "terraria-vanilla" {
            ensure_terraria_xna(&dir).await.map_err(|error| {
                err(
                    StatusCode::PRECONDITION_FAILED,
                    format!("Não foi possível preparar o Terraria: {error}"),
                )
            })?;
        }
        let config_path = (if is_terraria_tmodloader(&profile.kind, &profile.loader) {
            prepare_tmodloader_config(&dir, &profile.terraria_world)
        } else {
            prepare_terraria_server_config(&dir, &profile.terraria_world)
        })
        .map_err(|error| {
            err(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Falha ao preparar a configuração automática do Terraria: {error}"),
            )
        })?;
        let pty = spawn_terraria_pty(&dir, &launch, &config_path).map_err(|error| {
            err(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Falha ao iniciar Terraria com ConPTY: {error}"),
            )
        })?;
        let target = profile.server_dir.clone();
        let launch_name = match &launch {
            Launch::Native(native) => native.clone(),
            _ => "TerrariaServer".into(),
        };
        let (tx, rx) = oneshot::channel();
        let pid = pty.pid;
        {
            let mut i = app.0.lock().await;
            i.parallel.insert(
                target.clone(),
                ParallelProcess {
                    status: Status::Online,
                    pid,
                    stdin: Some(pty.input),
                    kill_tx: Some(tx),
                    players: 0,
                    started: Some(Utc::now()),
                    e4all_link: None,
                },
            );
            push_parallel_log(
                &mut i,
                &target,
                format!("Iniciando Terraria em ConPTY com {launch_name}."),
            );
        }
        tokio::spawn(pump_terraria_pty(
            app.clone(),
            target.clone(),
            pty.reader,
            pty.writer,
        ));
        tokio::spawn(wait_terraria_pty(
            app.clone(),
            target.clone(),
            pty.child,
            rx,
        ));
        return Ok(Json(
            json!({"ok": true, "server_dir": target, "status": "online"}),
        ));
    }
    let java_path = if is_terraria {
        String::new()
    } else {
        java_for_profile(&profile).await?
    };
    let mut cmd = if is_terraria {
        match launch.clone() {
            Launch::Native(ref native) if cfg!(windows) && native.ends_with(".bat") => {
                let mut command = Command::new("cmd");
                command.args(["/C", native]);
                command
            }
            Launch::Native(ref native) if native.ends_with(".sh") => {
                let mut command = Command::new("sh");
                command.arg(native);
                command
            }
            Launch::Native(ref native) => Command::new(dir.join(native)),
            _ => {
                return Err(err(StatusCode::BAD_REQUEST, "Launcher Terraria inválido."));
            }
        }
    } else {
        let mut command = Command::new(&java_path);
        command
            .current_dir(&dir)
            .arg(format!("-Xmx{}G", profile.memory_limit_gb))
            .arg("-Dfile.encoding=UTF-8");
        command
    };
    cmd.current_dir(&dir);
    if is_terraria {
        let config =
            prepare_terraria_server_config(&dir, &profile.terraria_world).map_err(|error| {
                err(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    format!("Falha ao preparar a configuração automática do Terraria: {error}"),
                )
            })?;
        cmd.arg("-config").arg(config);
    }
    let launch_name = match launch {
        Launch::Jar(jar) => {
            cmd.args(["-jar", &jar, "nogui"]);
            jar
        }
        Launch::Args(args) => {
            cmd.arg(format!("@{args}")).arg("nogui");
            args
        }
        Launch::Native(native) => native,
    };
    cmd.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    hide_console_window(&mut cmd);
    let mut child = cmd.spawn().map_err(|error| {
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Falha ao iniciar servidor secundário com {launch_name}: {error}"),
        )
    })?;
    let stdin = child.stdin.take().map(ProcessInput::Pipe);
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let (tx, rx) = oneshot::channel();
    let target = profile.server_dir.clone();
    {
        let mut i = app.0.lock().await;
        i.parallel.insert(
            target.clone(),
            ParallelProcess {
                status: Status::Online,
                pid: child.id(),
                stdin,
                kill_tx: Some(tx),
                players: 0,
                started: Some(Utc::now()),
                e4all_link: None,
            },
        );
        push_parallel_log(
            &mut i,
            &target,
            format!("Iniciando servidor em paralelo com {launch_name}."),
        );
    }
    if let Some(stdout) = stdout {
        tokio::spawn(pump_parallel(app.clone(), target.clone(), stdout));
    }
    if let Some(stderr) = stderr {
        tokio::spawn(pump_parallel(app.clone(), target.clone(), stderr));
    }
    tokio::spawn(wait_parallel(app.clone(), target.clone(), child, rx));
    Ok(Json(
        json!({"ok": true, "server_dir": target, "status": "online"}),
    ))
}

async fn stop_parallel(
    State(app): State<AppState>,
    Json(req): Json<ParallelServerRequest>,
) -> Result<Json<Value>, ApiErr> {
    let mut i = app.0.lock().await;
    let process = i.parallel.get_mut(&req.server_dir).ok_or_else(|| {
        err(
            StatusCode::NOT_FOUND,
            "Servidor paralelo não está em execução.",
        )
    })?;
    if process.status != Status::Online {
        return Err(err(StatusCode::CONFLICT, "Este servidor já está parando."));
    }
    process.status = Status::Stopping;
    if let Some(stdin) = process.stdin.as_mut() {
        let _ = send_stdin(stdin, "stop").await;
    }
    push_parallel_log(&mut i, &req.server_dir, "Parando servidor paralelo…".into());
    let target = req.server_dir.clone();
    let timeout_app = app.clone();
    tokio::spawn(async move {
        tokio::time::sleep(STOP_TIMEOUT).await;
        let mut i = timeout_app.0.lock().await;
        let mut timed_out = false;
        let sender = if let Some(process) = i.parallel.get_mut(&target) {
            if process.status == Status::Stopping {
                timed_out = true;
                process.kill_tx.take()
            } else {
                None
            }
        } else {
            None
        };
        if timed_out {
            push_parallel_log(
                &mut i,
                &target,
                "Tempo esgotado: encerrando servidor paralelo à força.".into(),
            );
        }
        if let Some(tx) = sender {
            let _ = tx.send(());
        }
    });
    Ok(Json(json!({"ok": true, "status": "stopping"})))
}

async fn start(State(app): State<AppState>) -> ApiResult {
    let version = {
        let i = app.0.lock().await;
        if i.installing {
            return Err(err(
                StatusCode::CONFLICT,
                "Aguarde a instalação terminar antes de iniciar.",
            ));
        }
        if i.status != Status::Offline {
            return Err(err(
                StatusCode::CONFLICT,
                "O servidor já está em execução ou parando.",
            ));
        }
        let dir = expand(&i.cfg.server_dir);
        if detect_launch(&dir).is_none() {
            return Err(err(
                StatusCode::BAD_REQUEST,
                "Nenhum servidor instalado nesta pasta. Use o assistente de criação.",
            ));
        }
        if i.cfg.kind != "terraria" && !eula_accepted(&dir) {
            return Err(err(
                StatusCode::BAD_REQUEST,
                "Aceite a EULA antes de iniciar.",
            ));
        }
        i.cfg.version.clone()
    };
    let is_terraria = {
        let i = app.0.lock().await;
        i.cfg.kind == "terraria"
    };
    let java_path = if is_terraria {
        String::new()
    } else {
        ensure_java_for_version(&app, &version).await?
    };

    let mut i = app.0.lock().await;
    if i.installing {
        return Err(err(
            StatusCode::CONFLICT,
            "Aguarde a instalação terminar antes de iniciar.",
        ));
    }
    if i.status != Status::Offline {
        return Err(err(
            StatusCode::CONFLICT,
            "O servidor já está em execução ou parando.",
        ));
    }
    let dir = expand(&i.cfg.server_dir);
    let launch = detect_launch(&dir).ok_or_else(|| {
        err(
            StatusCode::BAD_REQUEST,
            "Nenhum servidor instalado nesta pasta. Use o assistente de criação.",
        )
    })?;
    if i.cfg.kind != "terraria" && !eula_accepted(&dir) {
        return Err(err(
            StatusCode::BAD_REQUEST,
            "Aceite a EULA antes de iniciar.",
        ));
    }
    let mut cmd;
    let is_terraria = i.cfg.kind == "terraria";
    #[cfg(windows)]
    if is_terraria {
        if i.cfg.loader == "terraria-vanilla" {
            ensure_terraria_xna(&dir).await.map_err(|error| {
                err(
                    StatusCode::PRECONDITION_FAILED,
                    format!("Não foi possível preparar o Terraria: {error}"),
                )
            })?;
        }
        let config_path = (if is_terraria_tmodloader(&i.cfg.kind, &i.cfg.loader) {
            prepare_tmodloader_config(&dir, &i.cfg.terraria_world)
        } else {
            prepare_terraria_server_config(&dir, &i.cfg.terraria_world)
        })
        .map_err(|error| {
            err(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Falha ao preparar a configuração automática do Terraria: {error}"),
            )
        })?;
        let pty = spawn_terraria_pty(&dir, &launch, &config_path).map_err(|error| {
            err(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Falha ao iniciar Terraria com ConPTY: {error}"),
            )
        })?;
        let target = i.cfg.server_dir.clone();
        let launch_name = match &launch {
            Launch::Native(native) => native.clone(),
            _ => "TerrariaServer".into(),
        };
        let (tx, rx) = oneshot::channel();
        i.pid = pty.pid;
        i.stdin = Some(pty.input);
        i.kill_tx = Some(tx);
        i.status = Status::Online;
        i.started = Some(Utc::now());
        i.players = 0;
        i.e4all_link = None;
        i.push(
            format!("Iniciando Terraria com ConPTY e {launch_name}"),
            "success",
        );
        tokio::spawn(pump_terraria_pty(
            app.clone(),
            target.clone(),
            pty.reader,
            pty.writer,
        ));
        tokio::spawn(wait_terraria_pty(app.clone(), target, pty.child, rx));
        return Ok(Json(view(&mut i)));
    }
    if is_terraria {
        cmd = match launch.clone() {
            Launch::Native(ref native) if cfg!(windows) && native.ends_with(".bat") => {
                let mut c = Command::new("cmd");
                c.args(["/C", native]);
                c
            }
            Launch::Native(ref native) if native.ends_with(".sh") => {
                let mut c = Command::new("sh");
                c.arg(native);
                c
            }
            Launch::Native(ref native) => Command::new(dir.join(native)),
            _ => {
                return Err(err(StatusCode::BAD_REQUEST, "Launcher Terraria inválido."));
            }
        };
        cmd.current_dir(&dir);
    } else {
        cmd = Command::new(&java_path);
        cmd.current_dir(&dir)
            .arg(format!("-Xmx{}G", i.cfg.memory_limit_gb))
            .arg("-Dfile.encoding=UTF-8");
    }
    if is_terraria {
        let config =
            prepare_terraria_server_config(&dir, &i.cfg.terraria_world).map_err(|error| {
                err(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    format!("Falha ao preparar a configuração automática do Terraria: {error}"),
                )
            })?;
        cmd.arg("-config").arg(config);
    }
    let launch_name = match launch {
        Launch::Jar(jar) => {
            cmd.args(["-jar", &jar, "nogui"]);
            jar
        }
        Launch::Args(args) => {
            cmd.arg(format!("@{args}")).arg("nogui");
            args
        }
        Launch::Native(native) => native,
    };

    cmd.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    hide_console_window(&mut cmd);

    let target = i.cfg.server_dir.clone();
    let mut child = cmd.spawn().map_err(|e| {
        let subject = if is_terraria {
            "o servidor Terraria"
        } else {
            "o Java"
        };
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Falha ao iniciar {subject} com o launcher {launch_name}: {e}"),
        )
    })?;

    i.pid = child.id();
    i.stdin = child.stdin.take().map(ProcessInput::Pipe);
    if let Some(o) = child.stdout.take() {
        tokio::spawn(pump(app.clone(), target.clone(), o));
    }
    if let Some(e) = child.stderr.take() {
        tokio::spawn(pump(app.clone(), target.clone(), e));
    }
    let (tx, rx) = oneshot::channel();
    i.kill_tx = Some(tx);
    i.status = Status::Online;
    i.started = Some(Utc::now());
    i.players = 0;
    i.e4all_link = None;
    if is_terraria {
        i.push(
            format!(
                "Iniciando Terraria com console integrado (stdin/stdout/stderr capturados) usando {launch_name}."
            ),
            "success"
        );
    } else {
        i.push(format!("Iniciando servidor com {launch_name}"), "success");
    }
    tokio::spawn(wait_child(app.clone(), target, child, rx));
    Ok(Json(view(&mut i)))
}

async fn stop(State(app): State<AppState>) -> ApiResult {
    let mut i = app.0.lock().await;
    if i.status != Status::Online {
        return Err(err(StatusCode::CONFLICT, "O servidor não está online"));
    }
    i.status = Status::Stopping;
    if let Err(e) = send_line(&mut i, "stop").await {
        i.push(
            format!("Não foi possível enviar stop ao Terraria: {e}"),
            "error",
        );
    }
    if i.status == Status::Stopping && i.stdin.is_some() {
        i.push("Parando o servidor (comando stop)…", "warning");
    }
    let a = app.clone();
    tokio::spawn(async move {
        tokio::time::sleep(STOP_TIMEOUT).await;
        let mut i = a.0.lock().await;
        if i.status == Status::Stopping {
            if let Some(tx) = i.kill_tx.take() {
                i.push("Tempo esgotado: encerrando à força.", "error");
                let _ = tx.send(());
            }
        }
    });
    Ok(Json(view(&mut i)))
}

#[derive(Deserialize)]
struct ConfigRequest {
    server_name: String,
    version: String,
    loader: Option<String>,
    base_loader: Option<String>,
    server_dir: String,
    memory_limit_gb: u64,
    java_path: Option<String>,
    curseforge_api_key: Option<String>,
}

fn validate_config(req: &ConfigRequest) -> Result<(), String> {
    if req.server_name.trim().is_empty() || req.version.trim().is_empty() {
        return Err("Nome, versão e pasta são obrigatórios".into());
    }
    validate_server_dir_value(&req.server_dir)?;
    if let Some(loader) = req.loader.as_deref() {
        if !valid_loader(loader) {
            return Err("Tipo de servidor inválido.".into());
        }
    }
    if let Some(base_loader) = req.base_loader.as_deref() {
        let server_loader = req.loader.as_deref().unwrap_or("");
        normalize_base_loader(server_loader, base_loader)?;
    }
    if let Some(java_path) = req.java_path.as_deref() {
        if java_path.trim().is_empty() {
            return Err("Informe o caminho do Java.".into());
        }
    }
    if !(1..=64).contains(&req.memory_limit_gb) {
        return Err("Memória deve ficar entre 1 e 64 GB".into());
    }
    Ok(())
}

async fn save_config(State(app): State<AppState>, Json(req): Json<ConfigRequest>) -> ApiResult {
    validate_config(&req).map_err(|message| err(StatusCode::BAD_REQUEST, message))?;
    let mut i = app.0.lock().await;
    if i.status != Status::Offline || i.installing {
        return Err(err(
            StatusCode::CONFLICT,
            "Pare o servidor e aguarde instalações para alterar a instalação.",
        ));
    }
    let java_path = req
        .java_path
        .as_deref()
        .map(str::trim)
        .unwrap_or(&i.cfg.java_path)
        .to_string();
    i.cfg.server_name = req.server_name.trim().into();
    i.cfg.version = req.version.trim().into();
    if let Some(loader) = req.loader.as_deref() {
        i.cfg.loader = loader.trim().into();
    }
    if let Some(base_loader) = req.base_loader.as_deref() {
        i.cfg.base_loader = normalize_base_loader(&i.cfg.loader, base_loader)
            .map_err(|message| err(StatusCode::BAD_REQUEST, message))?;
    }
    i.cfg.server_dir = req.server_dir.trim().into();
    i.cfg.memory_limit_gb = req.memory_limit_gb;
    if java_path != i.cfg.java_path {
        i.cfg.java_path = java_path;
        i.java_major = detect_java_major(&i.cfg.java_path).await;
        i.java_detected = i.java_major.is_some();
    }
    if let Some(key) = req.curseforge_api_key.as_deref() {
        let key = key.trim();
        if key.chars().any(char::is_control) {
            return Err(err(
                StatusCode::BAD_REQUEST,
                "A chave do CurseForge contém caracteres inválidos.",
            ));
        }
        i.cfg.curseforge_api_key = key.to_string();
    }
    if let Err(e) = i.persist().await {
        return Err(err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Falha ao gravar: {e}"),
        ));
    }
    i.push("Configuração salva.", "success");
    Ok(Json(view(&mut i)))
}

// ───────────────────────── e4all endpoints ─────────────────────────

#[derive(Deserialize)]
struct DirRequest {
    minecraft_dir: String,
}

async fn e4all_status(Json(req): Json<DirRequest>) -> Json<E4allStatus> {
    Json(detect_status(&req.minecraft_dir))
}

async fn e4all_load(Json(req): Json<DirRequest>) -> Json<E4allConfig> {
    Json(load_e4all(&req.minecraft_dir))
}

#[derive(Serialize)]
struct E4allLinkView {
    link: Option<String>,
    source: Option<String>,
    active: bool,
    checked_at: String,
    qr_svg: Option<String>,
}

async fn e4all_link(
    State(app): State<AppState>,
    Json(req): Json<DirRequest>,
) -> Json<E4allLinkView> {
    let (server_link, server_online, default_dir, use_e4all) = {
        let i = app.0.lock().await;
        (
            i.e4all_link.clone(),
            i.status == Status::Online,
            i.cfg.e4all.minecraft_dir.clone(),
            i.cfg.e4all.use_e4all,
        )
    };
    if !use_e4all {
        return Json(E4allLinkView {
            qr_svg: None,
            link: None,
            source: None,
            active: false,
            checked_at: Local::now().to_rfc3339(),
        });
    }
    if let Some(link) = server_link {
        return Json(E4allLinkView {
            qr_svg: qr_svg(&link),
            link: Some(link),
            source: Some("servidor".into()),
            active: server_online,
            checked_at: Local::now().to_rfc3339(),
        });
    }
    let minecraft_dir = if req.minecraft_dir.trim().is_empty() {
        default_dir
    } else {
        req.minecraft_dir
    };
    let (link, active) = match latest_e4all_link(&minecraft_dir).await {
        Some((link, active)) => (Some(link), active),
        None => (None, false),
    };
    Json(E4allLinkView {
        qr_svg: link.as_deref().and_then(qr_svg),
        source: link.as_ref().map(|_| "Minecraft".into()),
        link,
        active,
        checked_at: Local::now().to_rfc3339(),
    })
}

async fn save_e4all(State(app): State<AppState>, Json(mut cfg): Json<E4allConfig>) -> ApiResult {
    cfg.minecraft_dir = cfg.minecraft_dir.trim().into();
    cfg.broker_url = cfg.broker_url.trim().into();
    cfg.relay_host = cfg.relay_host.trim().into();
    cfg.dialtone_relay_map = cfg.dialtone_relay_map.trim().into();
    validate_e4all_fields(&cfg).map_err(|message| err(StatusCode::BAD_REQUEST, message))?;

    let written = match write_e4all_toml(&cfg) {
        Ok(p) => p,
        Err(e) => {
            return Err(err(StatusCode::INTERNAL_SERVER_ERROR, e));
        }
    };

    let mut i = app.0.lock().await;
    i.cfg.e4all = cfg;
    if let Err(e) = i.persist().await {
        return Err(err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Falha ao gravar config: {e}"),
        ));
    }
    i.push(
        format!(
            "e4all.toml atualizado em {}. Reabra o mundo LAN para aplicar.",
            written.display()
        ),
        "success",
    );
    Ok(Json(view(&mut i)))
}

// ───────────────────────── Rede / pastas ─────────────────────────

#[derive(Serialize)]
struct NetworkCheck {
    id: String,
    label: String,
    level: HealthLevel,
    detail: String,
}

#[derive(Serialize)]
struct NetworkDiagnostic {
    port: u16,
    local_ip: Option<String>,
    public_ip: Option<String>,
    checks: Vec<NetworkCheck>,
    summary: String,
    recommendation: String,
}

async fn command_text(program: &str, args: &[&str]) -> Option<String> {
    let mut command = Command::new(program);
    command.args(args);
    hide_console_window(&mut command);
    let output = tokio::time::timeout(Duration::from_secs(4), command.output())
        .await
        .ok()?
        .ok()?;
    let mut text = String::from_utf8_lossy(&output.stdout).to_lowercase();
    text.push_str(&String::from_utf8_lossy(&output.stderr).to_lowercase());
    Some(text)
}

async fn local_ipv4() -> Option<String> {
    let socket = UdpSocket::bind("0.0.0.0:0").await.ok()?;
    socket.connect("8.8.8.8:80").await.ok()?;
    Some(socket.local_addr().ok()?.ip().to_string())
}

async fn public_ipv4() -> Option<String> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(6))
        .build()
        .ok()?;
    let text = client
        .get("https://api.ipify.org")
        .send()
        .await
        .ok()?
        .error_for_status()
        .ok()?
        .text()
        .await
        .ok()?;
    text.trim()
        .parse::<std::net::IpAddr>()
        .ok()
        .map(|ip| ip.to_string())
}

async fn firewall_check(port: u16) -> (HealthLevel, String) {
    if cfg!(windows) {
        let Some(text) = command_text("netsh", &["advfirewall", "show", "allprofiles"]).await
        else {
            return (
                HealthLevel::Warn,
                "Não foi possível consultar o Firewall do Windows.".into(),
            );
        };
        if text.contains("state") && text.contains("off") && !text.contains("on") {
            return (HealthLevel::Ok, "Firewall do Windows desativado.".into());
        }
        return (
            HealthLevel::Warn,
            format!("Firewall do Windows ativo: confirme a regra de entrada para a porta {port}."),
        );
    }
    if cfg!(target_os = "macos") {
        let Some(text) = command_text(
            "/usr/libexec/ApplicationFirewall/socketfilterfw",
            &["--getglobalstate"],
        )
        .await
        else {
            return (
                HealthLevel::Warn,
                "Não foi possível consultar o firewall do macOS.".into(),
            );
        };
        if text.contains("disabled") {
            return (HealthLevel::Ok, "Firewall do macOS desativado.".into());
        }
        return (
            HealthLevel::Warn,
            format!("Firewall do macOS ativo: permita o Java na porta {port} se necessário."),
        );
    }
    if let Some(text) = command_text("ufw", &["status"]).await {
        if text.contains("status: inactive") {
            return (HealthLevel::Ok, "UFW desativado.".into());
        }
        if text.contains("status: active") {
            let port_text = port.to_string();
            let allowed = text
                .lines()
                .any(|line| line.contains(&port_text) && line.contains("allow"));
            return if allowed {
                (
                    HealthLevel::Ok,
                    format!("UFW ativo com regra para a porta {port}."),
                )
            } else {
                (
                    HealthLevel::Warn,
                    format!("UFW ativo: libere a porta {port}/tcp para receber amigos."),
                )
            };
        }
    }
    if let Some(text) = command_text("firewall-cmd", &["--state"]).await {
        return if text.contains("running") {
            (
                HealthLevel::Warn,
                format!("firewalld ativo: confirme a porta {port}/tcp."),
            )
        } else {
            (HealthLevel::Ok, "firewalld desativado.".into())
        };
    }
    (
        HealthLevel::Ok,
        "Nenhum firewall conhecido detectado.".into(),
    )
}

async fn upnp_available() -> bool {
    let Ok(socket) = UdpSocket::bind("0.0.0.0:0").await else {
        return false;
    };
    let message = concat!(
        "M-SEARCH * HTTP/1.1\r\n",
        "HOST: 239.255.255.250:1900\r\n",
        "MAN: \"ssdp:discover\"\r\n",
        "MX: 2\r\n",
        "ST: urn:schemas-upnp-org:device:InternetGatewayDevice:1\r\n",
        "\r\n"
    );
    if socket
        .send_to(message.as_bytes(), "239.255.255.250:1900")
        .await
        .is_err()
    {
        return false;
    }
    let mut buffer = [0u8; 4096];
    tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            match socket.recv_from(&mut buffer).await {
                Ok((size, _)) => {
                    let text = String::from_utf8_lossy(&buffer[..size]).to_lowercase();
                    if text.contains("internetgatewaydevice") || text.contains("upnp") {
                        return true;
                    }
                }
                Err(_) => {
                    return false;
                }
            }
        }
    })
    .await
    .unwrap_or(false)
}

async fn network_diagnose(State(app): State<AppState>) -> Json<NetworkDiagnostic> {
    let (dir, minecraft_dir, online) = {
        let i = app.0.lock().await;
        (
            expand(&i.cfg.server_dir),
            i.cfg.e4all.minecraft_dir.clone(),
            i.status == Status::Online,
        )
    };
    let port = server_port(&dir);
    let (local_ip, public_ip, (firewall_level, firewall_detail), upnp) = tokio::join!(
        local_ipv4(),
        public_ipv4(),
        firewall_check(port),
        upnp_available()
    );

    let (port_level, port_detail) = if online {
        match tokio::time::timeout(
            Duration::from_secs(2),
            TcpStream::connect(("127.0.0.1", port)),
        )
        .await
        {
            Ok(Ok(_)) => (
                HealthLevel::Ok,
                format!("O servidor está respondendo na porta {port}."),
            ),
            _ => (
                HealthLevel::Danger,
                format!("O servidor está ligado, mas não responde na porta {port}."),
            ),
        }
    } else {
        match TcpListener::bind(("0.0.0.0", port)).await {
            Ok(_) => (
                HealthLevel::Warn,
                format!("A porta {port} está livre, mas o servidor está desligado."),
            ),
            Err(_) => (
                HealthLevel::Danger,
                format!("A porta {port} já está ocupada por outro programa."),
            ),
        }
    };

    let internet_level = if public_ip.is_some() {
        HealthLevel::Ok
    } else {
        HealthLevel::Danger
    };
    let internet_detail = public_ip
        .as_ref()
        .map(|ip| format!("Seu IP público é {ip}."))
        .unwrap_or_else(|| "Não foi possível consultar seu IP público.".into());
    let upnp_level = if upnp {
        HealthLevel::Ok
    } else {
        HealthLevel::Warn
    };
    let upnp_detail = if upnp {
        "Roteador compatível com UPnP encontrado.".to_string()
    } else {
        "UPnP não encontrado. O e4all evita abrir portas no roteador.".to_string()
    };
    let (e4all_level, e4all_detail) = match latest_e4all_link(&minecraft_dir).await {
        Some((link, true)) if online => {
            (HealthLevel::Ok, format!("Link e4all ativo agora: {link}."))
        }
        Some((link, true)) => (
            HealthLevel::Warn,
            format!("O último link e4all foi {link}, mas o servidor está desligado."),
        ),
        Some((link, false)) => (
            HealthLevel::Warn,
            format!("O último link e4all ({link}) expirou. Inicie o servidor para gerar outro."),
        ),
        None => (
            HealthLevel::Warn,
            "Nenhum link e4all encontrado ainda. Ele aparece quando o servidor abre o mod."
                .to_string(),
        ),
    };
    let recommendation = if e4all_level == HealthLevel::Ok {
        "Compartilhe o link e4all ativo: ele funciona sem abrir portas no roteador."
    } else {
        "Inicie o servidor e compartilhe o link e4all para jogar sem abrir portas."
    };

    let summary = if !online {
        "O servidor está desligado. Ligue-o antes de testar com amigos.".to_string()
    } else if port_level == HealthLevel::Ok {
        "O servidor está escutando. O próximo passo é testar de outra rede.".to_string()
    } else {
        "O servidor está ligado, mas a porta não respondeu. Veja as dicas abaixo.".to_string()
    };

    Json(NetworkDiagnostic {
        port,
        local_ip,
        public_ip,
        checks: vec![
            NetworkCheck {
                id: "port".into(),
                label: "Porta do servidor".into(),
                level: port_level,
                detail: port_detail,
            },
            NetworkCheck {
                id: "firewall".into(),
                label: "Firewall".into(),
                level: firewall_level,
                detail: firewall_detail,
            },
            NetworkCheck {
                id: "upnp".into(),
                label: "Roteador / UPnP".into(),
                level: upnp_level,
                detail: upnp_detail,
            },
            NetworkCheck {
                id: "internet".into(),
                label: "Internet".into(),
                level: internet_level,
                detail: internet_detail,
            },
            NetworkCheck {
                id: "e4all".into(),
                label: "Alternativa e4all".into(),
                level: e4all_level,
                detail: e4all_detail,
            },
        ],
        summary,
        recommendation: recommendation.into(),
    })
}

#[derive(Serialize)]
struct ServerFileEntry {
    name: String,
    path: String,
    directory: bool,
    size: u64,
    modified: Option<String>,
}
#[derive(Deserialize)]
struct ServerFileQuery {
    path: Option<String>,
}
#[derive(Deserialize)]
struct ServerFileRequest {
    path: String,
    content: Option<String>,
}
fn server_relative_path(base: &Path, relative: &str) -> Option<PathBuf> {
    let relative = relative.trim().replace('\\', "/");
    if relative.is_empty() || relative == "." {
        return Some(base.to_path_buf());
    }
    safe_pack_path(base, &relative)
}
fn is_editable_server_text(path: &Path) -> bool {
    matches!(
        path.extension()
            .and_then(|ext| ext.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase()
            .as_str(),
        "json"
            | "json5"
            | "properties"
            | "yml"
            | "yaml"
            | "toml"
            | "cfg"
            | "conf"
            | "txt"
            | "ini"
            | "xml"
            | "js"
            | "script"
            | "lang"
    )
}
async fn server_files(
    State(app): State<AppState>,
    axum::extract::Query(query): axum::extract::Query<ServerFileQuery>,
) -> Result<Json<Value>, ApiErr> {
    let base = expand(&app.0.lock().await.cfg.server_dir);
    let relative = query.path.as_deref().unwrap_or("");
    let dir = server_relative_path(&base, relative)
        .ok_or_else(|| err(StatusCode::BAD_REQUEST, "Caminho inválido."))?;
    if !dir.is_dir() {
        return Err(err(StatusCode::NOT_FOUND, "Pasta não encontrada."));
    }
    let mut entries = tokio::fs::read_dir(&dir).await.map_err(|e| {
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Falha ao listar arquivos: {e}"),
        )
    })?;
    let base_canonical = tokio::fs::canonicalize(&base).await.map_err(|e| {
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Falha ao acessar servidor: {e}"),
        )
    })?;
    let dir_canonical = tokio::fs::canonicalize(&dir)
        .await
        .map_err(|e| err(StatusCode::BAD_REQUEST, format!("Pasta inválida: {e}")))?;
    if !dir_canonical.starts_with(&base_canonical) {
        return Err(err(
            StatusCode::FORBIDDEN,
            "Acesso fora da pasta do servidor.",
        ));
    }
    let mut files = Vec::new();
    while let Some(entry) = entries.next_entry().await.map_err(|e| {
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Falha ao ler arquivo: {e}"),
        )
    })? {
        let path = entry.path();
        let metadata = match tokio::fs::symlink_metadata(&path).await {
            Ok(value) => value,
            Err(_) => {
                continue;
            }
        };
        if metadata.file_type().is_symlink() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') && name != ".minecraft" {
            continue;
        }
        let child_path = if relative.trim().is_empty() {
            name.clone()
        } else {
            format!("{}/{}", relative.trim_matches('/'), name)
        };
        let modified = metadata
            .modified()
            .ok()
            .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs().to_string());
        files.push(ServerFileEntry {
            name,
            path: child_path,
            directory: metadata.is_dir(),
            size: if metadata.is_file() {
                metadata.len()
            } else {
                0
            },
            modified,
        });
    }
    files.sort_by_key(|entry| (!entry.directory, entry.name.to_ascii_lowercase()));
    Ok(Json(
        json!({"path": relative.trim_matches('/'), "entries": files}),
    ))
}
async fn read_server_file(
    State(app): State<AppState>,
    Json(req): Json<ServerFileRequest>,
) -> Result<Json<Value>, ApiErr> {
    let base = expand(&app.0.lock().await.cfg.server_dir);
    let path = server_relative_path(&base, &req.path)
        .ok_or_else(|| err(StatusCode::BAD_REQUEST, "Caminho inválido."))?;
    if !path.is_file() || !is_editable_server_text(&path) {
        return Err(err(
            StatusCode::BAD_REQUEST,
            "Escolha um arquivo de texto suportado.",
        ));
    }
    let canonical = tokio::fs::canonicalize(&path).await.map_err(|e| {
        err(
            StatusCode::NOT_FOUND,
            format!("Arquivo não encontrado: {e}"),
        )
    })?;
    let base_canonical = tokio::fs::canonicalize(&base).await.map_err(|e| {
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Falha ao acessar servidor: {e}"),
        )
    })?;
    if !canonical.starts_with(&base_canonical) {
        return Err(err(
            StatusCode::FORBIDDEN,
            "Acesso fora da pasta do servidor.",
        ));
    }
    let metadata = tokio::fs::metadata(&path).await.map_err(|e| {
        err(
            StatusCode::NOT_FOUND,
            format!("Arquivo não encontrado: {e}"),
        )
    })?;
    if metadata.len() > 4 * 1024 * 1024 {
        return Err(err(
            StatusCode::PAYLOAD_TOO_LARGE,
            "Arquivo maior que 4 MB.",
        ));
    }
    let content = tokio::fs::read_to_string(&path).await.map_err(|e| {
        err(
            StatusCode::BAD_REQUEST,
            format!("Arquivo não é texto UTF-8: {e}"),
        )
    })?;
    Ok(Json(json!({"path": req.path, "content": content})))
}
async fn write_server_file(
    State(app): State<AppState>,
    Json(req): Json<ServerFileRequest>,
) -> Result<Json<Value>, ApiErr> {
    let (base, status) = {
        let i = app.0.lock().await;
        (expand(&i.cfg.server_dir), i.status)
    };
    if status != Status::Offline {
        return Err(err(
            StatusCode::CONFLICT,
            "Pare o servidor antes de editar arquivos.",
        ));
    }
    let content = req
        .content
        .ok_or_else(|| err(StatusCode::BAD_REQUEST, "Conteúdo ausente."))?;
    if content.len() > 4 * 1024 * 1024 {
        return Err(err(
            StatusCode::PAYLOAD_TOO_LARGE,
            "Arquivo maior que 4 MB.",
        ));
    }
    let path = server_relative_path(&base, &req.path)
        .ok_or_else(|| err(StatusCode::BAD_REQUEST, "Caminho inválido."))?;
    if !is_editable_server_text(&path) {
        return Err(err(
            StatusCode::BAD_REQUEST,
            "Somente arquivos de texto podem ser editados.",
        ));
    }
    if !path.is_file() {
        return Err(err(StatusCode::NOT_FOUND, "Arquivo não encontrado."));
    }
    let base_canonical = tokio::fs::canonicalize(&base).await.map_err(|e| {
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Falha ao acessar servidor: {e}"),
        )
    })?;
    let canonical = tokio::fs::canonicalize(&path).await.map_err(|e| {
        err(
            StatusCode::NOT_FOUND,
            format!("Arquivo não encontrado: {e}"),
        )
    })?;
    if !canonical.starts_with(&base_canonical) {
        return Err(err(
            StatusCode::FORBIDDEN,
            "Acesso fora da pasta do servidor.",
        ));
    }
    tokio::fs::write(&path, content).await.map_err(|e| {
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Falha ao salvar arquivo: {e}"),
        )
    })?;
    Ok(Json(json!({"ok": true, "path": req.path})))
}
#[derive(Deserialize)]
struct ContentFolderRequest {
    kind: String,
}

async fn open_content_folder(
    State(app): State<AppState>,
    Json(req): Json<ContentFolderRequest>,
) -> Result<Json<Value>, ApiErr> {
    let dir = {
        let i = app.0.lock().await;
        let base = expand(&i.cfg.server_dir);
        match req.kind.as_str() {
            "mods" | "plugins" => base.join(&req.kind),
            "datapacks" => {
                let level = tokio::fs::read_to_string(base.join("server.properties"))
                    .await
                    .ok()
                    .and_then(|text| {
                        text.lines()
                            .find_map(|line| line.strip_prefix("level-name=").map(str::to_owned))
                    })
                    .unwrap_or_else(|| "world".into());
                let world = base.join(level).join("datapacks");
                if world.exists() {
                    world
                } else {
                    base.join("datapacks")
                }
            }
            _ => {
                return Err(err(StatusCode::BAD_REQUEST, "Pasta de conteúdo inválida."));
            }
        }
    };
    tokio::fs::create_dir_all(&dir).await.map_err(|e| {
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Falha ao criar a pasta: {e}"),
        )
    })?;
    let dir = resolved_directory(&dir).map_err(|e| {
        err(
            StatusCode::BAD_REQUEST,
            format!("A pasta de conteúdo não pôde ser resolvida: {e}"),
        )
    })?;
    open_folder_in_file_manager(&dir).map_err(|e| {
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Não foi possível abrir a pasta: {e}"),
        )
    })?;
    Ok(Json(json!({"ok": true, "path": dir.display().to_string()})))
}

async fn open_server_folder(State(app): State<AppState>) -> Result<Json<Value>, ApiErr> {
    let configured_dir = app.0.lock().await.cfg.server_dir.clone();
    validate_server_dir_value(&configured_dir)
        .map_err(|message| err(StatusCode::BAD_REQUEST, message))?;
    let dir = expand(&configured_dir);
    if dir.is_file() {
        return Err(err(
            StatusCode::BAD_REQUEST,
            format!("O caminho configurado não é uma pasta: {}", dir.display()),
        ));
    }
    tokio::fs::create_dir_all(&dir).await.map_err(|e| {
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Falha ao criar a pasta do servidor: {e}"),
        )
    })?;
    let dir = resolved_directory(&dir).map_err(|e| {
        err(
            StatusCode::BAD_REQUEST,
            format!("A pasta do servidor não pôde ser resolvida: {e}"),
        )
    })?;
    open_folder_in_file_manager(&dir).map_err(|e| {
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!(
                "Não foi possível abrir a pasta do servidor {}: {e}",
                dir.display()
            ),
        )
    })?;
    Ok(Json(
        json!({ "ok": true, "path": dir.display().to_string() }),
    ))
}

#[cfg(windows)]
async fn open_server_batch(State(app): State<AppState>) -> Result<Json<Value>, ApiErr> {
    let (dir, is_terraria) = {
        let i = app.0.lock().await;
        (expand(&i.cfg.server_dir), i.cfg.kind == "terraria")
    };
    if !is_terraria || !cfg!(windows) {
        return Err(err(
            StatusCode::BAD_REQUEST,
            "O BAT externo está disponível somente para o Terraria no Windows.",
        ));
    }
    let dir = resolved_directory(&dir).map_err(|e| {
        err(
            StatusCode::BAD_REQUEST,
            format!("A pasta do Terraria não pôde ser resolvida: {e}"),
        )
    })?;
    prepare_terraria_windows_batch(&dir).map_err(|message| {
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Falha ao preparar o arquivo BAT do Terraria: {message}"),
        )
    })?;
    open_terraria_batch(&dir).map_err(|error| {
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Não foi possível abrir o start-server.bat: {error}"),
        )
    })?;
    Ok(Json(
        json!({"ok": true, "path": dir.join("start-server.bat").display().to_string()}),
    ))
}

#[cfg(not(windows))]
async fn open_server_batch(State(_app): State<AppState>) -> Result<Json<Value>, ApiErr> {
    Err(err(
        StatusCode::BAD_REQUEST,
        "O BAT externo está disponível somente para o Terraria no Windows.",
    ))
}

#[derive(Deserialize)]
struct NextPortRequest {
    #[serde(default)]
    current: Option<u16>,
}

async fn next_port(Json(req): Json<NextPortRequest>) -> Json<Value> {
    let start = req.current.unwrap_or(25565).clamp(1024, 65000);
    for port in start + 1..=start + 40 {
        if let Ok(listener) = TcpListener::bind(("0.0.0.0", port)).await {
            drop(listener);
            return Json(json!({ "port": port }));
        }
    }
    Json(json!({ "port": null }))
}

// ───────────────────────── Whitelist ─────────────────────────

#[derive(Serialize, Deserialize, Clone)]
struct WhitelistEntry {
    uuid: String,
    name: String,
}

fn whitelist_path(base: &Path) -> PathBuf {
    base.join("whitelist.json")
}

async fn read_whitelist(base: &Path) -> Vec<WhitelistEntry> {
    tokio::fs::read(whitelist_path(base))
        .await
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

async fn write_whitelist(base: &Path, entries: &[WhitelistEntry]) -> Result<(), ApiErr> {
    let bytes = serde_json::to_vec_pretty(entries).map_err(|e| {
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Falha ao preparar whitelist: {e}"),
        )
    })?;
    tokio::fs::write(whitelist_path(base), bytes)
        .await
        .map_err(|e| {
            err(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Falha ao salvar whitelist: {e}"),
            )
        })
}

fn property_from_text(text: &str, key: &str) -> Option<String> {
    text.lines().find_map(|line| {
        let (line_key, value) = line.split_once('=')?;
        (line_key.trim() == key).then(|| value.trim().to_string())
    })
}

async fn set_server_property(base: &Path, key: &str, value: &str) -> Result<(), ApiErr> {
    let path = base.join("server.properties");
    let content = tokio::fs::read_to_string(&path).await.unwrap_or_default();
    let mut found = false;
    let mut lines = Vec::new();
    for line in content.lines() {
        if let Some((line_key, _)) = line.split_once('=') {
            if line_key.trim() == key {
                lines.push(format!("{key}={value}"));
                found = true;
                continue;
            }
        }
        lines.push(line.to_string());
    }
    if !found {
        lines.push(format!("{key}={value}"));
    }
    let mut output = lines.join("\n");
    output.push('\n');
    tokio::fs::write(path, output).await.map_err(|e| {
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Falha ao salvar server.properties: {e}"),
        )
    })
}

fn offline_uuid(name: &str) -> String {
    let digest = md5_digest(format!("OfflinePlayer:{name}").as_bytes());
    let mut bytes = digest.0;
    bytes[6] = (bytes[6] & 0x0f) | 0x30;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        bytes[0],
        bytes[1],
        bytes[2],
        bytes[3],
        bytes[4],
        bytes[5],
        bytes[6],
        bytes[7],
        bytes[8],
        bytes[9],
        bytes[10],
        bytes[11],
        bytes[12],
        bytes[13],
        bytes[14],
        bytes[15]
    )
}

fn valid_player_name(name: &str) -> bool {
    (3..=16).contains(&name.len()) && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

async fn whitelist_view(base: &Path) -> Result<Value, ApiErr> {
    let entries = read_whitelist(base).await;
    let props = tokio::fs::read_to_string(base.join("server.properties"))
        .await
        .unwrap_or_default();
    let enabled = property_from_text(&props, "white-list")
        .map(|value| value == "true")
        .unwrap_or(false);
    let online_mode = property_from_text(&props, "online-mode")
        .map(|value| value == "true")
        .unwrap_or(true);
    Ok(json!({
        "entries": entries,
        "enabled": enabled,
        "online_mode": online_mode,
    }))
}

async fn get_whitelist(State(app): State<AppState>) -> Result<Json<Value>, ApiErr> {
    let base = {
        let i = app.0.lock().await;
        expand(&i.cfg.server_dir)
    };
    Ok(Json(whitelist_view(&base).await?))
}

#[derive(Deserialize)]
struct WhitelistAddRequest {
    name: String,
    #[serde(default)]
    online_mode: Option<bool>,
}

async fn add_whitelist(
    State(app): State<AppState>,
    Json(req): Json<WhitelistAddRequest>,
) -> Result<Json<Value>, ApiErr> {
    let name = req.name.trim();
    if !valid_player_name(name) {
        return Err(err(
            StatusCode::BAD_REQUEST,
            "Use um nome de jogador válido (3 a 16 letras, números ou _).",
        ));
    }
    let base = {
        let i = app.0.lock().await;
        expand(&i.cfg.server_dir)
    };
    let props = tokio::fs::read_to_string(base.join("server.properties"))
        .await
        .unwrap_or_default();
    let online_mode = req.online_mode.unwrap_or_else(|| {
        property_from_text(&props, "online-mode")
            .map(|value| value == "true")
            .unwrap_or(true)
    });
    let entry = if online_mode {
        let client = reqwest::Client::new();
        let response = client
            .get(format!(
                "https://api.mojang.com/users/profiles/minecraft/{name}"
            ))
            .header("User-Agent", format!("ShadowPainel/{APP_VERSION}"))
            .send()
            .await
            .map_err(|e| err(StatusCode::BAD_GATEWAY, format!("Mojang: {e}")))?;
        if response.status() == StatusCode::NO_CONTENT || response.status() == StatusCode::NOT_FOUND
        {
            return Err(err(
                StatusCode::NOT_FOUND,
                "Jogador não encontrado. Confira o nome ou use a conta offline.",
            ));
        }
        let data: Value = response
            .error_for_status()
            .map_err(|e| {
                err(
                    StatusCode::BAD_GATEWAY,
                    format!("Mojang retornou erro: {e}"),
                )
            })?
            .json()
            .await
            .map_err(|e| err(StatusCode::BAD_GATEWAY, format!("Mojang JSON: {e}")))?;
        let uuid = data["id"]
            .as_str()
            .ok_or_else(|| err(StatusCode::BAD_GATEWAY, "Mojang não retornou o UUID."))?;
        let canonical = data["name"].as_str().unwrap_or(name);
        WhitelistEntry {
            uuid: uuid.to_string(),
            name: canonical.to_string(),
        }
    } else {
        WhitelistEntry {
            uuid: offline_uuid(name),
            name: name.to_string(),
        }
    };

    let mut entries = read_whitelist(&base).await;
    entries.retain(|item| !item.name.eq_ignore_ascii_case(&entry.name));
    entries.push(entry.clone());
    write_whitelist(&base, &entries).await?;
    set_server_property(&base, "white-list", "true").await?;
    let mut i = app.0.lock().await;
    if i.status == Status::Online {
        let _ = send_line(&mut i, "whitelist reload").await;
        let _ = send_line(&mut i, "whitelist on").await;
    }
    i.push(
        format!(
            "{} convidado. UUID: {}",
            entry.name,
            if online_mode {
                "conta original"
            } else {
                "conta offline"
            }
        ),
        "success",
    );
    drop(i);
    Ok(Json(whitelist_view(&base).await?))
}

#[derive(Deserialize)]
struct WhitelistRemoveRequest {
    name: String,
}

async fn remove_whitelist(
    State(app): State<AppState>,
    Json(req): Json<WhitelistRemoveRequest>,
) -> Result<Json<Value>, ApiErr> {
    let base = {
        let i = app.0.lock().await;
        expand(&i.cfg.server_dir)
    };
    let mut entries = read_whitelist(&base).await;
    let before = entries.len();
    entries.retain(|item| !item.name.eq_ignore_ascii_case(req.name.trim()));
    if entries.len() == before {
        return Err(err(StatusCode::NOT_FOUND, "Jogador não está na whitelist."));
    }
    write_whitelist(&base, &entries).await?;
    let mut i = app.0.lock().await;
    if i.status == Status::Online {
        let _ = send_line(&mut i, "whitelist reload").await;
    }
    i.push(
        format!("{} removido da whitelist.", req.name.trim()),
        "info",
    );
    drop(i);
    Ok(Json(whitelist_view(&base).await?))
}

#[derive(Deserialize)]
struct WhitelistToggleRequest {
    enabled: bool,
}

async fn toggle_whitelist(
    State(app): State<AppState>,
    Json(req): Json<WhitelistToggleRequest>,
) -> Result<Json<Value>, ApiErr> {
    let base = {
        let i = app.0.lock().await;
        expand(&i.cfg.server_dir)
    };
    set_server_property(
        &base,
        "white-list",
        if req.enabled { "true" } else { "false" },
    )
    .await?;
    let mut i = app.0.lock().await;
    if i.status == Status::Online {
        let _ = send_line(
            &mut i,
            if req.enabled {
                "whitelist on"
            } else {
                "whitelist off"
            },
        )
        .await;
    }
    i.push(
        if req.enabled {
            "Whitelist ativada: só jogadores convidados entram."
        } else {
            "Whitelist desativada: qualquer jogador pode entrar."
        },
        "info",
    );
    drop(i);
    Ok(Json(whitelist_view(&base).await?))
}

// ───────────────────────── Atualizações ─────────────────────────

const RELEASES_API: &str = "https://api.github.com/repos/NoteDarck/ShadowPainel/releases";

fn updates_dir() -> PathBuf {
    home_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join(".shadowpainel")
        .join("updates")
}

fn update_state_path() -> PathBuf {
    updates_dir().join("state.json")
}

#[cfg(unix)]
async fn make_executable(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let _ = tokio::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).await;
}

#[cfg(not(unix))]
async fn make_executable(_path: &Path) {}

#[cfg(target_os = "linux")]
async fn linux_command_available(command: &str) -> bool {
    let check = match command {
        "gearlever" => "command -v gearlever >/dev/null 2>&1",
        "flatpak" => "command -v flatpak >/dev/null 2>&1",
        _ => {
            return false;
        }
    };
    Command::new("sh")
        .args(["-c", check])
        .status()
        .await
        .is_ok_and(|status| status.success())
}

#[cfg(not(target_os = "linux"))]
async fn linux_command_available(_command: &str) -> bool {
    false
}

#[cfg(target_os = "linux")]
async fn gearlever_installed() -> bool {
    linux_command_available("flatpak").await
        && Command::new("flatpak")
            .args(["info", "it.mijorus.gearlever"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .await
            .is_ok_and(|status| status.success())
}

#[cfg(not(target_os = "linux"))]
async fn gearlever_installed() -> bool {
    false
}

async fn launch_update_installer(path: &Path) -> Result<(), ApiErr> {
    let is_appimage = path
        .extension()
        .and_then(|value| value.to_str())
        .is_some_and(|value| value.eq_ignore_ascii_case("appimage"));
    let mut command = if cfg!(windows) {
        Command::new(path)
    } else if cfg!(target_os = "macos") {
        let mut command = Command::new("open");
        command.arg(path);
        command
    } else if path.extension().and_then(|value| value.to_str()) == Some("deb")
        && Command::new("sh")
            .args(["-c", "command -v pkexec >/dev/null 2>&1"])
            .status()
            .await
            .is_ok_and(|status| status.success())
    {
        let mut command = Command::new("pkexec");
        command.args(["dpkg", "--install"]).arg(path);
        command
    } else if is_appimage && linux_command_available("gearlever").await {
        let mut command = Command::new("gearlever");
        command.args(["--integrate"]).arg(path);
        command
    } else if is_appimage && gearlever_installed().await {
        let mut command = Command::new("flatpak");
        command.args(["run", "it.mijorus.gearlever", "--integrate"]);
        command.arg(path);
        command
    } else if is_appimage {
        // Deixe o desktop pedir/usar o aplicativo associado (por exemplo,
        // Gear Lever) em vez de executar o AppImage diretamente.
        let mut command = Command::new("xdg-open");
        command.arg(path);
        command
    } else {
        let mut command = Command::new("xdg-open");
        command.arg(path);
        command
    };
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|e| {
            err(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Falha ao iniciar o instalador: {e}"),
            )
        })
}

fn version_parts(version: &str) -> (u64, u64, u64) {
    let mut parts = version.trim_start_matches('v').split('.').map(|part| {
        part.chars()
            .take_while(|c| c.is_ascii_digit())
            .collect::<String>()
            .parse()
            .unwrap_or(0)
    });
    (
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
    )
}

fn linux_has_dpkg() -> bool {
    cfg!(target_os = "linux")
        && StdCommand::new("sh")
            .args(["-c", "command -v dpkg >/dev/null 2>&1"])
            .status()
            .is_ok_and(|status| status.success())
}

fn update_asset_rank(name: &str) -> Option<u8> {
    let lower = name.to_lowercase();
    if cfg!(windows) {
        if lower.ends_with(".exe") {
            return Some(0);
        }
        if lower.ends_with(".msi") {
            return Some(1);
        }
        return None;
    }
    if cfg!(target_os = "macos") {
        if lower.ends_with(".dmg") {
            return Some(0);
        }
        if lower.ends_with(".tar.gz") {
            return Some(1);
        }
        return None;
    }
    if lower.ends_with(".deb") {
        linux_has_dpkg().then_some(0)
    } else if lower.ends_with(".appimage") {
        Some(if linux_has_dpkg() { 1 } else { 0 })
    } else if lower.ends_with(".tar.gz") {
        Some(2)
    } else {
        None
    }
}

fn release_asset(release: &Value) -> Option<(String, String, u64, Option<String>)> {
    release["assets"]
        .as_array()?
        .iter()
        .filter_map(|asset| {
            let name = asset["name"].as_str()?;
            let rank = update_asset_rank(name)?;
            let url = asset["browser_download_url"].as_str()?.to_string();
            let size = asset["size"].as_u64().unwrap_or(0);
            let digest = asset["digest"]
                .as_str()
                .and_then(|value| value.strip_prefix("sha256:"))
                .map(str::to_owned);
            Some((rank, name.to_string(), url, size, digest))
        })
        .min_by_key(|(rank, ..)| *rank)
        .map(|(_, name, url, size, digest)| (name, url, size, digest))
}

#[derive(Serialize)]
struct UpdateInfo {
    current_version: String,
    latest_version: String,
    available: bool,
    release_url: String,
    notes: String,
    published_at: String,
    asset_name: Option<String>,
    asset_size: u64,
    can_rollback: bool,
}

async fn fetch_release(client: &reqwest::Client, tag: Option<&str>) -> Result<Value, ApiErr> {
    let url = match tag {
        Some(tag) => format!("{RELEASES_API}/tags/{tag}"),
        None => format!("{RELEASES_API}/latest"),
    };
    client
        .get(url)
        .timeout(Duration::from_secs(20))
        .header("User-Agent", format!("ShadowPainel/{APP_VERSION}"))
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .map_err(|e| err(StatusCode::BAD_GATEWAY, format!("GitHub: {e}")))?
        .error_for_status()
        .map_err(|e| {
            err(
                StatusCode::BAD_GATEWAY,
                format!("GitHub retornou erro: {e}"),
            )
        })?
        .json()
        .await
        .map_err(|e| err(StatusCode::BAD_GATEWAY, format!("GitHub JSON: {e}")))
}

fn update_info(release: &Value) -> UpdateInfo {
    let latest = release["tag_name"]
        .as_str()
        .unwrap_or(APP_VERSION)
        .trim_start_matches('v')
        .to_string();
    let asset = release_asset(release);
    let previous = std::fs::read(update_state_path())
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        .and_then(|state| state["previous_version"].as_str().map(str::to_owned));
    UpdateInfo {
        current_version: APP_VERSION.into(),
        available: version_parts(&latest) > version_parts(APP_VERSION),
        latest_version: latest,
        release_url: release["html_url"]
            .as_str()
            .unwrap_or("https://github.com/NoteDarck/ShadowPainel/releases")
            .into(),
        notes: release["body"]
            .as_str()
            .unwrap_or("")
            .chars()
            .take(4000)
            .collect(),
        published_at: release["published_at"].as_str().unwrap_or("").into(),
        asset_name: asset.as_ref().map(|(name, ..)| name.clone()),
        asset_size: asset.as_ref().map(|(_, _, size, _)| *size).unwrap_or(0),
        can_rollback: previous.is_some(),
    }
}

async fn check_update() -> Result<Json<UpdateInfo>, ApiErr> {
    let client = reqwest::Client::new();
    let release = fetch_release(&client, None).await?;
    Ok(Json(update_info(&release)))
}

fn update_checksum_from_sums(text: &str, asset_name: &str) -> Option<String> {
    text.lines().find_map(|line| {
        let mut parts = line.split_whitespace();
        let hash = parts.next()?;
        let name = parts.next()?.trim_start_matches('*');
        (name == asset_name).then(|| hash.to_lowercase())
    })
}

async fn install_update(State(app): State<AppState>) -> Result<Json<Value>, ApiErr> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(600))
        .connect_timeout(Duration::from_secs(15))
        .build()
        .map_err(|e| {
            err(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Falha ao preparar o download: {e}"),
            )
        })?;
    let release = fetch_release(&client, None).await?;
    let info = update_info(&release);
    if !info.available {
        return Err(err(
            StatusCode::CONFLICT,
            "Você já está usando a versão mais recente.",
        ));
    }
    let (asset_name, asset_url, size, digest) = release_asset(&release).ok_or_else(|| {
        err(
            StatusCode::NOT_FOUND,
            "Esta versão não tem instalador para o seu sistema.",
        )
    })?;
    let dir = updates_dir();
    tokio::fs::create_dir_all(&dir).await.map_err(|e| {
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Falha ao preparar atualizações: {e}"),
        )
    })?;
    let destination = dir.join(
        safe_filename(&asset_name)
            .ok_or_else(|| err(StatusCode::BAD_GATEWAY, "Nome de instalador inválido."))?,
    );
    let cached_size_matches = size == 0
        || tokio::fs::metadata(&destination)
            .await
            .map(|metadata| metadata.len() == size)
            .unwrap_or(false);
    if !destination.is_file() || !cached_size_matches {
        let _ = tokio::fs::remove_file(&destination).await;
        save_download(&client, &asset_url, &destination).await?;
    }
    let expected = if let Some(digest) = digest {
        Some(digest)
    } else if let Some(url) = release["assets"].as_array().and_then(|assets| {
        assets.iter().find_map(|asset| {
            (asset["name"].as_str() == Some("SHA256SUMS.txt"))
                .then(|| asset["browser_download_url"].as_str())
                .flatten()
        })
    }) {
        let sums = client
            .get(url)
            .timeout(Duration::from_secs(20))
            .header("User-Agent", format!("ShadowPainel/{APP_VERSION}"))
            .send()
            .await
            .ok()
            .and_then(|response| response.error_for_status().ok());
        match sums {
            Some(response) => response
                .text()
                .await
                .ok()
                .and_then(|text| update_checksum_from_sums(&text, &asset_name)),
            None => None,
        }
    } else {
        None
    };
    if let Some(expected) = expected {
        let bytes = tokio::fs::read(&destination).await.map_err(|e| {
            err(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Falha ao verificar o instalador: {e}"),
            )
        })?;
        let actual = format!("{:x}", Sha256::digest(&bytes));
        if !actual.eq_ignore_ascii_case(&expected) {
            let _ = tokio::fs::remove_file(&destination).await;
            return Err(err(
                StatusCode::BAD_GATEWAY,
                "O instalador chegou corrompido e foi apagado. Tente novamente.",
            ));
        }
    }
    make_executable(&destination).await;
    if let Some(parent) = config_path().parent() {
        let _ = tokio::fs::create_dir_all(parent).await;
    }
    let config = config_path();
    if config.is_file() {
        let backup = dir.join(format!("config-antes-de-{APP_VERSION}.json"));
        let _ = tokio::fs::copy(&config, &backup).await;
    }
    let state = json!({
        "previous_version": APP_VERSION,
        "target_version": info.latest_version,
        "asset": asset_name,
        "saved_at": Local::now().to_rfc3339(),
    });
    let _ = tokio::fs::write(
        update_state_path(),
        serde_json::to_vec_pretty(&state).unwrap_or_default(),
    )
    .await;
    launch_update_installer(&destination).await?;
    app.0.lock().await.push(
        format!(
            "Atualização {} baixada. Feche o ShadowPainel e conclua no instalador.",
            info.latest_version
        ),
        "success",
    );
    Ok(Json(json!({
        "ok": true,
        "version": info.latest_version,
        "path": destination,
        "message": "Instalador aberto. Feche o ShadowPainel para concluir a atualização.",
    })))
}

async fn rollback_update(State(app): State<AppState>) -> Result<Json<Value>, ApiErr> {
    let state: Value = tokio::fs::read(update_state_path())
        .await
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .ok_or_else(|| {
            err(
                StatusCode::NOT_FOUND,
                "Ainda não há uma versão anterior registrada para voltar.",
            )
        })?;
    let previous = state["previous_version"]
        .as_str()
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "Versão anterior não encontrada."))?;
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(600))
        .connect_timeout(Duration::from_secs(15))
        .build()
        .map_err(|e| {
            err(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Falha ao preparar o download: {e}"),
            )
        })?;
    let release = fetch_release(&client, Some(&format!("v{previous}"))).await?;
    let (asset_name, asset_url, _size, digest) = release_asset(&release).ok_or_else(|| {
        err(
            StatusCode::NOT_FOUND,
            "A versão anterior não tem instalador para este sistema.",
        )
    })?;
    let dir = updates_dir();
    tokio::fs::create_dir_all(&dir).await.map_err(|e| {
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Falha ao preparar atualizações: {e}"),
        )
    })?;
    let destination = dir.join(
        safe_filename(&asset_name)
            .ok_or_else(|| err(StatusCode::BAD_GATEWAY, "Nome de instalador inválido."))?,
    );
    save_download(&client, &asset_url, &destination).await?;
    if let Some(expected) = digest {
        let bytes = tokio::fs::read(&destination).await.map_err(|e| {
            err(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Falha ao verificar o instalador anterior: {e}"),
            )
        })?;
        let actual = format!("{:x}", Sha256::digest(&bytes));
        if !actual.eq_ignore_ascii_case(&expected) {
            let _ = tokio::fs::remove_file(&destination).await;
            return Err(err(
                StatusCode::BAD_GATEWAY,
                "O instalador anterior chegou corrompido e foi apagado. Tente novamente.",
            ));
        }
    }
    make_executable(&destination).await;
    let _ = state;
    launch_update_installer(&destination).await?;
    app.0.lock().await.push(
        format!("Instalador da versão {previous} aberto para reversão."),
        "info",
    );
    Ok(Json(json!({
        "ok": true,
        "version": previous,
        "message": format!("Instalador da versão {previous} aberto."),
    })))
}

// ───────────────────────── Delete / Command ─────────────────────────

#[derive(Deserialize)]
struct DeleteServerRequest {
    confirm_name: String,
}

async fn delete_server(
    State(app): State<AppState>,
    Json(req): Json<DeleteServerRequest>,
) -> ApiResult {
    let mut i = app.0.lock().await;

    if i.status != Status::Offline || i.installing {
        return Err(err(
            StatusCode::CONFLICT,
            "Pare o servidor e aguarde instalações antes de excluí-lo.",
        ));
    }

    let expected = i.cfg.server_name.trim();
    if req.confirm_name.trim() != expected {
        return Err(err(
            StatusCode::BAD_REQUEST,
            "O nome digitado não corresponde ao nome do servidor.",
        ));
    }

    let dir = expand(&i.cfg.server_dir);
    if dir.exists() {
        let looks_like_server = detect_launch(&dir).is_some()
            || dir.join("server.properties").is_file()
            || dir.join("eula.txt").is_file();
        if !looks_like_server {
            return Err(
                err(
                    StatusCode::BAD_REQUEST,
                    "A pasta configurada não parece ser de um servidor. Exclusão cancelada por segurança."
                )
            );
        }
        tokio::fs::remove_dir_all(&dir).await.map_err(|e| {
            err(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Falha ao remover a pasta do servidor: {e}"),
            )
        })?;
    }

    let deleted_dir = i.cfg.server_dir.clone();
    i.profiles
        .retain(|profile| profile.server_dir != deleted_dir);
    i.cfg = Config::default();
    i.status = Status::Offline;
    i.players = 0;
    i.started = None;
    i.pid = None;
    i.stdin = None;
    i.kill_tx = None;
    i.logs.clear();
    i.push(
        "Servidor excluído. Crie uma nova instalação para continuar.",
        "warning",
    );

    if let Err(e) = i.persist().await {
        return Err(err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Falha ao gravar config: {e}"),
        ));
    }

    Ok(Json(view(&mut i)))
}

#[derive(Deserialize)]
struct CommandRequest {
    command: String,
}

async fn command(
    State(app): State<AppState>,
    Json(req): Json<CommandRequest>,
) -> Result<Json<Value>, ApiErr> {
    let cmd = req.command.trim();
    if cmd.contains(['\n', '\r']) || cmd.len() > 4096 {
        return Err(err(
            StatusCode::BAD_REQUEST,
            "Comando inválido ou muito longo",
        ));
    }
    let mut i = app.0.lock().await;
    if i.status != Status::Online {
        return Err(err(StatusCode::CONFLICT, "Servidor offline."));
    }
    if let Err(detail) = send_line(&mut i, cmd).await {
        return Err(err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Falha ao enviar comando ao servidor: {detail}"),
        ));
    }
    if !cmd.is_empty() {
        i.push(format!("> {cmd}"), "command");
    } else if i.cfg.kind != "terraria" {
        i.push("> (Enter)", "command");
    }
    Ok(Json(json!({ "ok": true })))
}

// ───────────────────────── server.properties ─────────────────────────

#[derive(Serialize, Deserialize, Clone)]
struct ServerProperties {
    motd: String,
    max_players: u32,
    gamemode: String,
    difficulty: String,
    white_list: bool,
    online_mode: bool,
    allow_flight: bool,
    force_gamemode: bool,
    spawn_protection: u32,
    require_resource_pack: bool,
    resource_pack: String,
    resource_pack_prompt: String,
    view_distance: u32,
    simulation_distance: u32,
    pvp: bool,
    spawn_monsters: bool,
    spawn_animals: bool,
    generate_structures: bool,
    hardcore: bool,
    enable_command_block: bool,
    allow_nether: bool,
    level_name: String,
    level_seed: String,
    level_type: String,
    server_port: u16,
    icon_exists: bool,
    timezone: String,
    java_version: String,
}

impl Default for ServerProperties {
    fn default() -> Self {
        Self {
            motd: "Servidor ShadowPainel".into(),
            max_players: 20,
            gamemode: "survival".into(),
            difficulty: "easy".into(),
            white_list: false,
            online_mode: true,
            allow_flight: false,
            force_gamemode: false,
            spawn_protection: 0,
            require_resource_pack: false,
            resource_pack: "".into(),
            resource_pack_prompt: "".into(),
            view_distance: 10,
            simulation_distance: 10,
            pvp: true,
            spawn_monsters: true,
            spawn_animals: true,
            generate_structures: true,
            hardcore: false,
            enable_command_block: false,
            allow_nether: true,
            level_name: "world".into(),
            level_seed: "".into(),
            level_type: "minecraft:normal".into(),
            server_port: 25565,
            icon_exists: false,
            timezone: "America/Sao_Paulo".into(),
            java_version: "Java 21".into(),
        }
    }
}

async fn get_server_properties(
    State(app): State<AppState>,
) -> Result<Json<ServerProperties>, ApiErr> {
    let i = app.0.lock().await;
    let dir = expand(&i.cfg.server_dir);
    let path = dir.join("server.properties");

    let mut props = ServerProperties::default();

    if let Ok(content) = tokio::fs::read_to_string(&path).await {
        let mut map = HashMap::new();
        for line in content.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if let Some((key, value)) = line.split_once('=') {
                map.insert(key.trim().to_string(), value.trim().to_string());
            }
        }

        if let Some(v) = map.get("motd") {
            props.motd = v.clone();
        }
        if let Some(v) = map.get("max-players") {
            props.max_players = v.parse().unwrap_or(20);
        }
        if let Some(v) = map.get("gamemode") {
            props.gamemode = v.clone();
        }
        if let Some(v) = map.get("difficulty") {
            props.difficulty = v.clone();
        }
        if let Some(v) = map.get("white-list") {
            props.white_list = v == "true";
        }
        if let Some(v) = map.get("online-mode") {
            props.online_mode = v == "true";
        }
        if let Some(v) = map.get("allow-flight") {
            props.allow_flight = v == "true";
        }
        if let Some(v) = map.get("force-gamemode") {
            props.force_gamemode = v == "true";
        }
        if let Some(v) = map.get("spawn-protection") {
            props.spawn_protection = v.parse().unwrap_or(0);
        }
        if let Some(v) = map.get("require-resource-pack") {
            props.require_resource_pack = v == "true";
        }
        if let Some(v) = map.get("resource-pack") {
            props.resource_pack = v.clone();
        }
        if let Some(v) = map.get("resource-pack-prompt") {
            props.resource_pack_prompt = v.clone();
        }
        if let Some(v) = map.get("view-distance") {
            props.view_distance = v.parse().unwrap_or(10);
        }
        if let Some(v) = map.get("simulation-distance") {
            props.simulation_distance = v.parse().unwrap_or(10);
        }
        if let Some(v) = map.get("pvp") {
            props.pvp = v == "true";
        }
        if let Some(v) = map.get("spawn-monsters") {
            props.spawn_monsters = v == "true";
        }
        if let Some(v) = map.get("spawn-animals") {
            props.spawn_animals = v == "true";
        }
        if let Some(v) = map.get("generate-structures") {
            props.generate_structures = v == "true";
        }
        if let Some(v) = map.get("hardcore") {
            props.hardcore = v == "true";
        }
        if let Some(v) = map.get("enable-command-block") {
            props.enable_command_block = v == "true";
        }
        if let Some(v) = map.get("allow-nether") {
            props.allow_nether = v == "true";
        }
        if let Some(v) = map.get("level-name") {
            props.level_name = v.clone();
        }
        if let Some(v) = map.get("level-seed") {
            props.level_seed = v.clone();
        }
        if let Some(v) = map.get("level-type") {
            props.level_type = v.clone();
        }
        if let Some(v) = map.get("server-port") {
            props.server_port = v.parse().unwrap_or(25565);
        }
        props.icon_exists = dir.join("server-icon.png").is_file();
        if let Some(v) = map.get("shadowpainel-timezone") {
            props.timezone = v.clone();
        }
        if let Some(v) = map.get("shadowpainel-java-version") {
            props.java_version = v.clone();
        }
    }

    Ok(Json(props))
}

async fn save_server_properties(
    State(app): State<AppState>,
    Json(req): Json<ServerProperties>,
) -> Result<Json<Value>, ApiErr> {
    let i = app.0.lock().await;
    let dir = expand(&i.cfg.server_dir);

    if !dir.exists() {
        return Err(err(
            StatusCode::BAD_REQUEST,
            "A pasta do servidor não existe.",
        ));
    }

    let path = dir.join("server.properties");

    let mut lines = Vec::new();
    if let Ok(content) = tokio::fs::read_to_string(&path).await {
        lines = content.lines().map(|s| s.to_string()).collect();
    } else {
        lines.push("#Minecraft server properties".into());
    }

    let mut map: HashMap<String, String> = HashMap::new();
    for line in &lines {
        if let Some((k, v)) = line.trim().split_once('=') {
            map.insert(k.trim().to_string(), v.trim().to_string());
        }
    }

    map.insert("motd".into(), req.motd);
    map.insert("max-players".into(), req.max_players.to_string());
    map.insert("gamemode".into(), req.gamemode);
    map.insert("difficulty".into(), req.difficulty);
    map.insert("white-list".into(), req.white_list.to_string());
    map.insert("online-mode".into(), req.online_mode.to_string());
    map.insert("allow-flight".into(), req.allow_flight.to_string());
    map.insert("force-gamemode".into(), req.force_gamemode.to_string());
    map.insert("spawn-protection".into(), req.spawn_protection.to_string());
    map.insert(
        "require-resource-pack".into(),
        req.require_resource_pack.to_string(),
    );
    map.insert("resource-pack".into(), req.resource_pack);
    map.insert("resource-pack-prompt".into(), req.resource_pack_prompt);
    map.insert("view-distance".into(), req.view_distance.to_string());
    map.insert(
        "simulation-distance".into(),
        req.simulation_distance.to_string(),
    );
    map.insert("pvp".into(), req.pvp.to_string());
    map.insert("spawn-monsters".into(), req.spawn_monsters.to_string());
    map.insert("spawn-animals".into(), req.spawn_animals.to_string());
    map.insert(
        "generate-structures".into(),
        req.generate_structures.to_string(),
    );
    map.insert("hardcore".into(), req.hardcore.to_string());
    map.insert(
        "enable-command-block".into(),
        req.enable_command_block.to_string(),
    );
    map.insert("allow-nether".into(), req.allow_nether.to_string());
    map.insert("level-name".into(), req.level_name);
    map.insert("level-seed".into(), req.level_seed);
    map.insert("level-type".into(), req.level_type);
    map.insert("server-port".into(), req.server_port.to_string());
    map.insert("shadowpainel-timezone".into(), req.timezone);
    map.insert("shadowpainel-java-version".into(), req.java_version);

    let mut out = String::new();
    for line in lines {
        if line.trim().starts_with('#') || line.trim().is_empty() {
            out.push_str(&line);
            out.push('\n');
        } else if let Some((k, _)) = line.trim().split_once('=') {
            let key = k.trim();
            if let Some(val) = map.remove(key) {
                out.push_str(&format!("{}={}\n", key, val));
            }
        }
    }
    for (k, v) in map {
        out.push_str(&format!("{}={}\n", k, v));
    }

    tokio::fs::write(&path, out).await.map_err(|e| {
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Falha ao salvar server.properties: {e}"),
        )
    })?;

    Ok(Json(json!({ "ok": true })))
}

#[derive(Serialize)]
struct WorldSummary {
    name: String,
    path: String,
    active: bool,
    size_bytes: u64,
    has_level_dat: bool,
    universe_configured: bool,
    dimensions: Vec<String>,
}

#[derive(Deserialize)]
struct WorldRequest {
    name: String,
}

#[derive(Deserialize)]
struct WorldPairRequest {
    source: String,
    target: String,
}

#[derive(Deserialize)]
struct WorldCreateRequest {
    name: String,
    seed: String,
    level_type: String,
}

#[derive(Deserialize)]
struct WorldBackupRequest {
    name: String,
}

fn trash_world_dir(base: &Path) -> PathBuf {
    base.join(".shadowpainel-trash").join("worlds")
}

fn trash_world_path(base: &Path, name: &str) -> PathBuf {
    trash_world_dir(base).join(name)
}

async fn open_world_folder(
    State(app): State<AppState>,
    Json(req): Json<WorldRequest>,
) -> Result<Json<Value>, ApiErr> {
    let i = app.0.lock().await;
    let base = expand(&i.cfg.server_dir);
    let path = world_path(&base, &req.name)
        .ok_or_else(|| err(StatusCode::BAD_REQUEST, "Nome de mundo inválido."))?;
    if !path.is_dir() {
        return Err(err(StatusCode::NOT_FOUND, "Mundo não encontrado."));
    }
    tokio::fs::create_dir_all(&path).await.map_err(|e| {
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Falha ao preparar pasta: {e}"),
        )
    })?;
    open_folder_in_file_manager(&path).map_err(|e| {
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Não foi possível abrir a pasta: {e}"),
        )
    })?;
    Ok(Json(
        json!({"ok": true, "path": path.display().to_string()}),
    ))
}

async fn restore_world(
    State(app): State<AppState>,
    Json(req): Json<WorldRequest>,
) -> Result<Json<Vec<WorldSummary>>, ApiErr> {
    let i = app.0.lock().await;
    if i.status != Status::Offline {
        return Err(err(
            StatusCode::CONFLICT,
            "Pare o servidor antes de restaurar um mundo.",
        ));
    }
    let base = expand(&i.cfg.server_dir);
    let trash_path = trash_world_path(&base, &req.name);
    if !trash_path.is_dir() {
        return Err(err(StatusCode::NOT_FOUND, "Mundo não está na lixeira."));
    }
    let target = world_path(&base, &req.name)
        .ok_or_else(|| err(StatusCode::BAD_REQUEST, "Nome de mundo inválido."))?;
    if target.exists() {
        return Err(err(
            StatusCode::CONFLICT,
            "Já existe um mundo com esse nome.",
        ));
    }
    tokio::fs::rename(&trash_path, &target).await.map_err(|e| {
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Falha ao restaurar mundo: {e}"),
        )
    })?;
    drop(i);
    list_worlds(State(app)).await
}

async fn clean_world_trash(State(app): State<AppState>) -> Result<Json<Value>, ApiErr> {
    let i = app.0.lock().await;
    if i.status != Status::Offline {
        return Err(err(
            StatusCode::CONFLICT,
            "Pare o servidor antes de esvaziar a lixeira.",
        ));
    }
    let base = expand(&i.cfg.server_dir);
    let trash_dir = trash_world_dir(&base);
    if trash_dir.is_dir() {
        tokio::fs::remove_dir_all(&trash_dir).await.map_err(|e| {
            err(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Falha ao esvaziar lixeira: {e}"),
            )
        })?;
    }
    Ok(Json(json!({"ok": true})))
}

async fn backup_world(
    State(app): State<AppState>,
    Json(req): Json<WorldBackupRequest>,
) -> Result<Json<Value>, ApiErr> {
    let i = app.0.lock().await;
    if i.status != Status::Offline {
        return Err(err(
            StatusCode::CONFLICT,
            "Pare o servidor antes de fazer backup.",
        ));
    }
    let base = expand(&i.cfg.server_dir);
    let source = world_path(&base, &req.name)
        .ok_or_else(|| err(StatusCode::BAD_REQUEST, "Nome de mundo inválido."))?;
    if !source.is_dir() {
        return Err(err(StatusCode::NOT_FOUND, "Mundo não encontrado."));
    }
    let backups_dir = base.join("backups");
    tokio::fs::create_dir_all(&backups_dir).await.map_err(|e| {
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Falha ao preparar pasta de backups: {e}"),
        )
    })?;
    let stamp = Local::now().format("%Y%m%d-%H%M%S");
    let zip_path = backups_dir.join(format!(
        "world-backup-{}-{}.zip",
        sanitize_export_name(&req.name),
        stamp
    ));
    let source_copy = source.clone();
    let zip_copy = zip_path.clone();
    let size =
        tokio::task::spawn_blocking(move || create_world_backup_blocking(&source_copy, &zip_copy))
            .await
            .map_err(|e| {
                err(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    format!("Falha ao criar backup: {e}"),
                )
            })?
            .map_err(|e| {
                err(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    format!("Falha ao copiar backup: {e}"),
                )
            })?;
    Ok(Json(
        json!({"ok": true, "path": zip_path.display().to_string(), "size": size}),
    ))
}

fn create_world_backup_blocking(source: &Path, destination: &Path) -> Result<u64, String> {
    let file = fs::File::create(destination).map_err(|e| e.to_string())?;
    let mut zip = ZipWriter::new(file);
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    fn add(
        zip: &mut ZipWriter<fs::File>,
        path: &Path,
        rel: &Path,
        options: &SimpleFileOptions,
    ) -> Result<(), String> {
        let meta = fs::symlink_metadata(path).map_err(|e| e.to_string())?;
        if meta.file_type().is_symlink() {
            return Ok(());
        }
        if meta.is_dir() {
            for entry in fs::read_dir(path).map_err(|e| e.to_string())? {
                let entry = entry.map_err(|e| e.to_string())?;
                add(zip, &entry.path(), &rel.join(entry.file_name()), options)?;
            }
            return Ok(());
        }
        if !meta.is_file() {
            return Ok(());
        }
        let name = rel.to_string_lossy().replace('\\', "/");
        zip.start_file(name, *options).map_err(|e| e.to_string())?;
        let mut src = fs::File::open(path).map_err(|e| e.to_string())?;
        std::io::copy(&mut src, zip).map_err(|e| e.to_string())?;
        Ok(())
    }
    add(
        &mut zip,
        source,
        Path::new(source.file_name().unwrap_or(std::ffi::OsStr::new(""))),
        &options,
    )?;
    zip.finish().map_err(|e| e.to_string())?;
    Ok(fs::metadata(destination).map_err(|e| e.to_string())?.len())
}

#[derive(Deserialize)]
struct WorldImportQuery {
    name: Option<String>,
    filename: Option<String>,
}

async fn import_world(
    State(app): State<AppState>,
    axum::extract::Query(req): axum::extract::Query<WorldImportQuery>,
    body: Bytes,
) -> Result<Json<Vec<WorldSummary>>, ApiErr> {
    if body.len() > 2 * 1024 * 1024 * 1024usize || !body.starts_with(b"PK\x03\x04") {
        return Err(err(
            StatusCode::BAD_REQUEST,
            "Envie um arquivo ZIP de mundo válido (até 2 GB).",
        ));
    }
    let (base, offline) = {
        let i = app.0.lock().await;
        (expand(&i.cfg.server_dir), i.status == Status::Offline)
    };
    if !offline {
        return Err(err(
            StatusCode::CONFLICT,
            "Pare o servidor antes de importar um mundo.",
        ));
    }
    let filename = req.filename.as_deref().unwrap_or("mundo.zip");
    let fallback = Path::new(filename)
        .file_stem()
        .and_then(|v| v.to_str())
        .unwrap_or("mundo");
    let target_name = req.name.as_deref().unwrap_or(fallback).trim();
    let target = world_path(&base, target_name)
        .ok_or_else(|| err(StatusCode::BAD_REQUEST, "Nome de mundo inválido."))?;
    if target.exists() {
        return Err(err(
            StatusCode::CONFLICT,
            "Já existe um mundo com esse nome.",
        ));
    }
    tokio::fs::create_dir_all(&base).await.map_err(|e| {
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Falha ao preparar servidor: {e}"),
        )
    })?;
    let staging = base.join(format!(".shadowpainel-world-import-{}", new_trash_token()));
    tokio::fs::create_dir_all(&staging).await.map_err(|e| {
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Falha ao criar área temporária: {e}"),
        )
    })?;
    let zip_path = staging.join("upload.zip");
    tokio::fs::write(&zip_path, body).await.map_err(|e| {
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Falha ao salvar upload: {e}"),
        )
    })?;
    let extracted = extract_zip(&zip_path, &staging, Vec::new()).await;
    let _ = tokio::fs::remove_file(&zip_path).await;
    if let Err(e) = extracted {
        let _ = tokio::fs::remove_dir_all(&staging).await;
        return Err(e);
    }
    let candidate = if staging.join("level.dat").is_file() {
        staging.clone()
    } else {
        let mut dirs = tokio::fs::read_dir(&staging)
            .await
            .map_err(|e| err(StatusCode::BAD_GATEWAY, format!("Falha ao ler ZIP: {e}")))?;
        let mut found = None;
        while let Some(entry) = dirs
            .next_entry()
            .await
            .map_err(|e| err(StatusCode::BAD_GATEWAY, format!("Falha ao ler ZIP: {e}")))?
        {
            if entry.path().is_dir() && entry.path().join("level.dat").is_file() {
                found = Some(entry.path());
                break;
            }
        }
        found.ok_or_else(|| {
            err(
                StatusCode::BAD_REQUEST,
                "O ZIP não contém level.dat na raiz ou em uma pasta de mundo.",
            )
        })?
    };
    tokio::fs::rename(&candidate, &target).await.map_err(|e| {
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Falha ao colocar o mundo no servidor: {e}"),
        )
    })?;
    let _ = tokio::fs::remove_dir_all(&staging).await;
    list_worlds(State(app)).await
}

async fn list_worlds_from_trash(
    State(app): State<AppState>,
) -> Result<Json<Vec<WorldSummary>>, ApiErr> {
    list_worlds(State(app)).await
}

fn valid_world_name(name: &str) -> bool {
    let name = name.trim();
    !name.is_empty()
        && name != "."
        && name != ".."
        && name.len() <= 128
        && !name.contains(['/', '\\'])
        && !Path::new(name).is_absolute()
        && !name.chars().any(|c| c.is_control())
}

fn world_path(base: &Path, name: &str) -> Option<PathBuf> {
    if !valid_world_name(name) {
        return None;
    }
    Some(base.join(name.trim()))
}

fn directory_size(path: &Path) -> u64 {
    let Ok(entries) = fs::read_dir(path) else {
        return 0;
    };
    entries
        .flatten()
        .map(|entry| {
            let path = entry.path();
            if path.is_dir() {
                directory_size(&path)
            } else {
                entry.metadata().map(|m| m.len()).unwrap_or(0)
            }
        })
        .sum()
}

fn world_dimensions(path: &Path) -> Vec<String> {
    let mut dimensions = Vec::new();
    for (label, relative) in [
        ("Nether", Path::new("DIM-1")),
        ("End", Path::new("DIM1")),
        ("Dimensões", Path::new("dimensions")),
    ] {
        if path.join(relative).is_dir() {
            dimensions.push(label.to_string());
        }
    }
    dimensions
}

async fn list_worlds(State(app): State<AppState>) -> Result<Json<Vec<WorldSummary>>, ApiErr> {
    let i = app.0.lock().await;
    let base = expand(&i.cfg.server_dir);
    let active_name = tokio::fs::read_to_string(base.join("server.properties"))
        .await
        .ok()
        .and_then(|text| {
            text.lines()
                .find_map(|line| line.trim().strip_prefix("level-name=").map(str::to_owned))
        })
        .unwrap_or_else(|| "world".into());
    let universe_configured = base.join("plugins").join("Universe").exists()
        || base.join("plugins").join("Universe.jar").exists();
    let mut worlds = Vec::new();
    let mut entries = tokio::fs::read_dir(&base).await.map_err(|e| {
        err(
            StatusCode::BAD_REQUEST,
            format!("Não foi possível ler a pasta do servidor: {e}"),
        )
    })?;
    while let Some(entry) = entries.next_entry().await.map_err(|e| {
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Falha ao listar mundos: {e}"),
        )
    })? {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let Some(name) = path
            .file_name()
            .map(|value| value.to_string_lossy().into_owned())
        else {
            continue;
        };
        if name.starts_with('.')
            || name == "plugins"
            || name == "mods"
            || name == "config"
            || name == "logs"
            || name == "crash-reports"
            || name == "backups"
        {
            continue;
        }
        let has_level_dat = path.join("level.dat").is_file();
        let has_region = path.join("region").is_dir();
        if !has_level_dat && !has_region && name != active_name {
            continue;
        }
        worlds.push(WorldSummary {
            name: name.clone(),
            path: path.display().to_string(),
            active: name == active_name,
            size_bytes: directory_size(&path),
            has_level_dat,
            universe_configured,
            dimensions: world_dimensions(&path),
        });
    }
    worlds.sort_by_key(|world| (!world.active, world.name.to_lowercase()));
    Ok(Json(worlds))
}

async fn update_level_name(base: &Path, name: &str) -> Result<(), ApiErr> {
    let path = base.join("server.properties");
    let content = tokio::fs::read_to_string(&path)
        .await
        .unwrap_or_else(|_| "#Minecraft server properties\n".into());
    let mut found = false;
    let output = content
        .lines()
        .map(|line| {
            if line.trim_start().starts_with("level-name=") {
                found = true;
                format!("level-name={name}")
            } else {
                line.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    let output = if found {
        format!("{output}\n")
    } else {
        format!("{output}\nlevel-name={name}\n")
    };
    tokio::fs::write(path, &output).await.map_err(|e| {
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Falha ao salvar mundo ativo: {e}"),
        )
    })
}

async fn activate_world(
    State(app): State<AppState>,
    Json(req): Json<WorldRequest>,
) -> Result<Json<Vec<WorldSummary>>, ApiErr> {
    let i = app.0.lock().await;
    if i.status != Status::Offline {
        return Err(err(
            StatusCode::CONFLICT,
            "Pare o servidor antes de trocar o mundo.",
        ));
    }
    let base = expand(&i.cfg.server_dir);
    let path = world_path(&base, &req.name)
        .ok_or_else(|| err(StatusCode::BAD_REQUEST, "Nome de mundo inválido."))?;
    if !path.is_dir() || !path.join("level.dat").is_file() {
        return Err(err(
            StatusCode::NOT_FOUND,
            "Mundo não encontrado ou inválido.",
        ));
    }
    update_level_name(&base, req.name.trim()).await?;
    drop(i);
    list_worlds(State(app)).await
}

async fn create_world(
    State(app): State<AppState>,
    Json(req): Json<WorldCreateRequest>,
) -> Result<Json<Vec<WorldSummary>>, ApiErr> {
    let i = app.0.lock().await;
    if i.status != Status::Offline {
        return Err(err(
            StatusCode::CONFLICT,
            "Pare o servidor antes de criar um mundo.",
        ));
    }
    let base = expand(&i.cfg.server_dir);
    let path = world_path(&base, &req.name)
        .ok_or_else(|| err(StatusCode::BAD_REQUEST, "Nome de mundo inválido."))?;
    if path.exists() {
        return Err(err(
            StatusCode::CONFLICT,
            "Já existe um mundo com esse nome.",
        ));
    }
    tokio::fs::create_dir_all(&path).await.map_err(|e| {
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Falha ao criar mundo: {e}"),
        )
    })?;
    update_level_name(&base, req.name.trim()).await?;
    let props = base.join("server.properties");
    let content = tokio::fs::read_to_string(&props).await.unwrap_or_default();
    let mut output = content.lines().map(ToOwned::to_owned).collect::<Vec<_>>();
    for (key, value) in [
        ("level-seed", req.seed.trim()),
        ("level-type", req.level_type.trim()),
    ] {
        if value.is_empty() {
            continue;
        }
        if let Some(line) = output
            .iter_mut()
            .find(|line| line.starts_with(&format!("{key}=")))
        {
            *line = format!("{key}={value}");
        } else {
            output.push(format!("{key}={value}"));
        }
    }
    tokio::fs::write(props, format!("{}\n", output.join("\n")))
        .await
        .map_err(|e| {
            err(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Falha ao salvar configuração do mundo: {e}"),
            )
        })?;
    drop(i);
    list_worlds(State(app)).await
}

async fn duplicate_world(
    State(app): State<AppState>,
    Json(req): Json<WorldPairRequest>,
) -> Result<Json<Vec<WorldSummary>>, ApiErr> {
    let i = app.0.lock().await;
    if i.status != Status::Offline {
        return Err(err(
            StatusCode::CONFLICT,
            "Pare o servidor antes de duplicar um mundo.",
        ));
    }
    let base = expand(&i.cfg.server_dir);
    let source = world_path(&base, &req.source)
        .ok_or_else(|| err(StatusCode::BAD_REQUEST, "Nome de mundo de origem inválido."))?;
    let target = world_path(&base, &req.target).ok_or_else(|| {
        err(
            StatusCode::BAD_REQUEST,
            "Nome de mundo de destino inválido.",
        )
    })?;
    if !source.is_dir() || !source.join("level.dat").is_file() {
        return Err(err(
            StatusCode::NOT_FOUND,
            "Mundo de origem não encontrado.",
        ));
    }
    if target.exists() {
        return Err(err(
            StatusCode::CONFLICT,
            "Já existe um mundo com esse nome.",
        ));
    }
    let source_copy = source.clone();
    let target_copy = target.clone();
    tokio::task::spawn_blocking(move || copy_world(&source_copy, &target_copy))
        .await
        .map_err(|e| {
            err(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Falha ao duplicar mundo: {e}"),
            )
        })?
        .map_err(|e| {
            err(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Falha ao copiar mundo: {e}"),
            )
        })?;
    drop(i);
    list_worlds(State(app)).await
}

fn copy_world(source: &Path, target: &Path) -> Result<(), std::io::Error> {
    fs::create_dir_all(target)?;
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let path = entry.path();
        if path.file_name().and_then(|n| n.to_str()) == Some("session.lock") {
            continue;
        }
        let destination = target.join(entry.file_name());
        if path.is_dir() {
            copy_world(&path, &destination)?;
        } else {
            fs::copy(path, destination)?;
        }
    }
    Ok(())
}

async fn rename_world(
    State(app): State<AppState>,
    Json(req): Json<WorldPairRequest>,
) -> Result<Json<Vec<WorldSummary>>, ApiErr> {
    let i = app.0.lock().await;
    if i.status != Status::Offline {
        return Err(err(
            StatusCode::CONFLICT,
            "Pare o servidor antes de renomear um mundo.",
        ));
    }
    let base = expand(&i.cfg.server_dir);
    let source = world_path(&base, &req.source)
        .ok_or_else(|| err(StatusCode::BAD_REQUEST, "Nome de origem inválido."))?;
    let target = world_path(&base, &req.target)
        .ok_or_else(|| err(StatusCode::BAD_REQUEST, "Nome de destino inválido."))?;
    if !source.is_dir() || !source.join("level.dat").is_file() {
        return Err(err(StatusCode::NOT_FOUND, "Mundo não encontrado."));
    }
    if target.exists() {
        return Err(err(
            StatusCode::CONFLICT,
            "Já existe um mundo com esse nome.",
        ));
    }
    let current = tokio::fs::read_to_string(base.join("server.properties"))
        .await
        .unwrap_or_default();
    let active = current
        .lines()
        .find_map(|line| line.trim().strip_prefix("level-name="))
        .unwrap_or("world");
    tokio::fs::rename(source, target).await.map_err(|e| {
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Falha ao renomear mundo: {e}"),
        )
    })?;
    if req.source.trim() == active {
        update_level_name(&base, req.target.trim()).await?;
    }
    drop(i);
    list_worlds(State(app)).await
}

async fn delete_world(
    State(app): State<AppState>,
    Json(req): Json<WorldRequest>,
) -> Result<Json<Vec<WorldSummary>>, ApiErr> {
    let i = app.0.lock().await;
    if i.status != Status::Offline {
        return Err(err(
            StatusCode::CONFLICT,
            "Pare o servidor antes de excluir um mundo.",
        ));
    }
    let base = expand(&i.cfg.server_dir);
    let source = world_path(&base, &req.name)
        .ok_or_else(|| err(StatusCode::BAD_REQUEST, "Nome de mundo inválido."))?;
    let current = tokio::fs::read_to_string(base.join("server.properties"))
        .await
        .unwrap_or_default();
    let active = current
        .lines()
        .find_map(|line| line.trim().strip_prefix("level-name="))
        .unwrap_or("world");
    if req.name.trim() == active {
        return Err(err(
            StatusCode::CONFLICT,
            "Não é possível excluir o mundo ativo.",
        ));
    }
    if !source.is_dir() {
        return Err(err(StatusCode::NOT_FOUND, "Mundo não encontrado."));
    }
    let trash = base
        .join(".shadowpainel-trash")
        .join("worlds")
        .join(new_trash_token());
    tokio::fs::create_dir_all(&trash).await.map_err(|e| {
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Falha ao preparar lixeira: {e}"),
        )
    })?;
    tokio::fs::rename(source, trash.join(req.name.trim()))
        .await
        .map_err(|e| {
            err(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Falha ao mover mundo para lixeira: {e}"),
            )
        })?;
    drop(i);
    list_worlds(State(app)).await
}

#[derive(Deserialize)]
struct ServerIconRequest {
    data_url: String,
}

async fn save_server_icon(
    State(app): State<AppState>,
    Json(req): Json<ServerIconRequest>,
) -> Result<Json<Value>, ApiErr> {
    let encoded = req
        .data_url
        .split_once(',')
        .map(|(_, value)| value)
        .ok_or_else(|| err(StatusCode::BAD_REQUEST, "Imagem inválida."))?;
    let bytes = BASE64
        .decode(encoded)
        .map_err(|_| err(StatusCode::BAD_REQUEST, "A imagem não está em PNG válido."))?;
    if bytes.len() > 1024 * 1024 {
        return Err(err(
            StatusCode::PAYLOAD_TOO_LARGE,
            "O ícone não pode passar de 1 MB.",
        ));
    }
    if bytes.len() < 24 || &bytes[..8] != b"\x89PNG\r\n\x1a\n" {
        return Err(err(StatusCode::BAD_REQUEST, "O ícone precisa ser um PNG."));
    }
    let Some(width_bytes) = bytes.get(16..20) else {
        return Err(err(StatusCode::BAD_REQUEST, "Cabeçalho PNG incompleto."));
    };
    let Some(height_bytes) = bytes.get(20..24) else {
        return Err(err(StatusCode::BAD_REQUEST, "Cabeçalho PNG incompleto."));
    };
    let width = u32::from_be_bytes(
        width_bytes
            .try_into()
            .map_err(|_| err(StatusCode::BAD_REQUEST, "Largura PNG inválida."))?,
    );
    let height = u32::from_be_bytes(
        height_bytes
            .try_into()
            .map_err(|_| err(StatusCode::BAD_REQUEST, "Altura PNG inválida."))?,
    );
    if width != 64 || height != 64 {
        return Err(err(
            StatusCode::BAD_REQUEST,
            "O ícone precisa ter exatamente 64×64 pixels.",
        ));
    }
    let i = app.0.lock().await;
    let dir = expand(&i.cfg.server_dir);
    if !dir.exists() {
        return Err(err(
            StatusCode::BAD_REQUEST,
            "A pasta do servidor não existe.",
        ));
    }
    tokio::fs::write(dir.join("server-icon.png"), bytes)
        .await
        .map_err(|e| {
            err(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Falha ao salvar o ícone: {e}"),
            )
        })?;
    Ok(Json(
        json!({ "ok": true, "message": "server-icon.png salvo. Reinicie o servidor para aplicar." }),
    ))
}

// ───────────────────────── Instalação e conteúdo ─────────────────────────

#[derive(Serialize)]
struct MinecraftVersion {
    id: String,
    kind: String,
    release_time: String,
}

#[derive(Serialize, Clone)]
struct TerrariaVersion {
    id: &'static str,
    code: &'static str,
    kind: &'static str,
}

fn terraria_versions() -> Vec<TerrariaVersion> {
    [
        ("1.4.6.1", "1461"),
        ("1.4.6", "146"),
        ("1.4.5.8", "1458"),
        ("1.4.5.7", "1457"),
        ("1.4.5.6", "1456"),
        ("1.4.5.5", "1455"),
        ("1.4.5.4", "1454"),
        ("1.4.5.3", "1453"),
        ("1.4.5.2", "1452"),
        ("1.4.5.1", "1451"),
        ("1.4.5.0", "1450"),
        ("1.4.4.9", "1449"),
        ("1.4.4.8.1", "14481"),
        ("1.4.4.8", "1448"),
        ("1.4.4.7", "1447"),
        ("1.4.4.6", "1446"),
        ("1.4.4.5", "1445"),
        ("1.4.4.4", "1444"),
        ("1.4.4.3", "1443"),
        ("1.4.4.2", "1442"),
        ("1.4.4.1", "1441"),
        ("1.4.4", "144"),
        ("1.4.3.6", "1436"),
        ("1.4.3.5", "1435"),
        ("1.4.3.4", "1434"),
        ("1.4.3.3", "1433"),
        ("1.4.3.2", "1432"),
        ("1.4.3.1", "1431"),
        ("1.4.3", "143"),
        ("1.4.2.3", "1423"),
        ("1.1.2", "112"),
        ("1.0.6.1", "1061"),
    ]
    .into_iter()
    .map(|(id, code)| TerrariaVersion {
        id,
        code,
        kind: if id.starts_with("1.4") {
            "release"
        } else {
            "legacy"
        },
    })
    .collect()
}

async fn terraria_versions_endpoint() -> Json<Vec<TerrariaVersion>> {
    Json(terraria_versions())
}

async fn minecraft_versions() -> Result<Json<Value>, ApiErr> {
    let client = reqwest::Client::new();
    let manifest: Value = client
        .get("https://launchermeta.mojang.com/mc/game/version_manifest.json")
        .header("User-Agent", format!("ShadowPainel/{APP_VERSION}"))
        .send()
        .await
        .map_err(|e| {
            err(
                StatusCode::BAD_GATEWAY,
                format!("Falha ao consultar versões: {e}"),
            )
        })?
        .error_for_status()
        .map_err(|e| {
            err(
                StatusCode::BAD_GATEWAY,
                format!("Mojang retornou erro: {e}"),
            )
        })?
        .json()
        .await
        .map_err(|e| {
            err(
                StatusCode::BAD_GATEWAY,
                format!("Manifesto de versões inválido: {e}"),
            )
        })?;
    let versions: Vec<MinecraftVersion> = manifest["versions"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| {
            Some(MinecraftVersion {
                id: v["id"].as_str()?.to_string(),
                kind: v["type"].as_str().unwrap_or("release").to_string(),
                release_time: v["releaseTime"].as_str().unwrap_or("").to_string(),
            })
        })
        .collect();
    Ok(Json(
        json!({"latest": manifest["latest"], "versions": versions}),
    ))
}

#[derive(Deserialize)]
struct CreateServerRequest {
    server_name: String,
    #[serde(default = "default_server_kind")]
    kind: String,
    version: String,
    loader: String,
    #[serde(default)]
    base_loader: String,
    server_dir: String,
    memory_limit_gb: u64,
    #[serde(default)]
    terraria_executable: Option<String>,
    #[serde(default)]
    use_steam: bool,
}

async fn save_download(client: &reqwest::Client, url: &str, path: &Path) -> Result<(), ApiErr> {
    if let Some(parent) = path.parent() {
        tokio::fs::create_dir_all(parent).await.map_err(|e| {
            err(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Falha ao criar pasta: {e}"),
            )
        })?;
    }
    let mut response = client
        .get(url)
        .header("User-Agent", format!("ShadowPainel/{APP_VERSION}"))
        .send()
        .await
        .map_err(|e| err(StatusCode::BAD_GATEWAY, format!("Falha no download: {e}")))?
        .error_for_status()
        .map_err(|e| err(StatusCode::BAD_GATEWAY, format!("Download rejeitado: {e}")))?;
    let filename = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("download");
    let temporary = path.with_file_name(format!(".{filename}.part"));
    let _ = tokio::fs::remove_file(&temporary).await;
    let mut file = tokio::fs::File::create(&temporary).await.map_err(|e| {
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Falha ao criar {}: {e}", temporary.display()),
        )
    })?;
    while let Some(chunk) = response.chunk().await.map_err(|e| {
        err(
            StatusCode::BAD_GATEWAY,
            format!("Falha ao ler download: {e}"),
        )
    })? {
        file.write_all(&chunk).await.map_err(|e| {
            err(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Falha ao salvar {}: {e}", temporary.display()),
            )
        })?;
    }
    file.flush().await.map_err(|e| {
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Falha ao finalizar {}: {e}", temporary.display()),
        )
    })?;
    drop(file);
    #[cfg(windows)]
    let _ = tokio::fs::remove_file(path).await;
    tokio::fs::rename(&temporary, path).await.map_err(|e| {
        let _ = std::fs::remove_file(&temporary);
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Falha ao concluir o download {}: {e}", path.display()),
        )
    })
}

async fn fabric_loader_version(client: &reqwest::Client, mc: &str) -> Result<String, ApiErr> {
    let loaders: Vec<Value> = client
        .get(format!("https://meta.fabricmc.net/v2/versions/loader/{mc}"))
        .header("User-Agent", format!("ShadowPainel/{APP_VERSION}"))
        .send()
        .await
        .map_err(|e| err(StatusCode::BAD_GATEWAY, format!("Fabric: {e}")))?
        .error_for_status()
        .map_err(|e| {
            err(
                StatusCode::BAD_GATEWAY,
                format!("Fabric retornou erro: {e}"),
            )
        })?
        .json()
        .await
        .map_err(|e| err(StatusCode::BAD_GATEWAY, format!("Fabric JSON: {e}")))?;
    loaders
        .first()
        .and_then(|v| v["loader"]["version"].as_str())
        .map(str::to_owned)
        .ok_or_else(|| {
            err(
                StatusCode::NOT_FOUND,
                format!("Fabric não possui loader para Minecraft {mc}."),
            )
        })
}

async fn install_fabric(
    client: &reqwest::Client,
    dir: &Path,
    mc: &str,
    loader: Option<&str>,
) -> Result<(), ApiErr> {
    let loader = match loader.filter(|v| !v.trim().is_empty()) {
        Some(value) => value.to_string(),
        None => fabric_loader_version(client, mc).await?,
    };
    let installers: Vec<Value> = client
        .get("https://meta.fabricmc.net/v2/versions/installer")
        .header("User-Agent", format!("ShadowPainel/{APP_VERSION}"))
        .send()
        .await
        .map_err(|e| err(StatusCode::BAD_GATEWAY, format!("Instalador Fabric: {e}")))?
        .error_for_status()
        .map_err(|e| {
            err(
                StatusCode::BAD_GATEWAY,
                format!("Fabric retornou erro: {e}"),
            )
        })?
        .json()
        .await
        .map_err(|e| {
            err(
                StatusCode::BAD_GATEWAY,
                format!("Instalador Fabric JSON: {e}"),
            )
        })?;
    let installer_version = installers
        .first()
        .and_then(|v| v["version"].as_str())
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "Instalador Fabric não encontrado."))?;
    let url = format!(
        "https://meta.fabricmc.net/v2/versions/loader/{mc}/{loader}/{installer_version}/server/jar"
    );
    save_download(client, &url, &dir.join("fabric-server-launch.jar")).await
}

async fn run_installer(
    java: &str,
    dir: &Path,
    installer: &Path,
    args: &[&str],
) -> Result<(), ApiErr> {
    let mut command = Command::new(java);
    command
        .current_dir(dir)
        .arg("-jar")
        .arg(installer)
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let output = tokio::time::timeout(PACK_INSTALL_TIMEOUT, command.output())
        .await
        .map_err(|_| {
            err(
                StatusCode::GATEWAY_TIMEOUT,
                "O instalador do modloader demorou demais e foi interrompido.",
            )
        })?
        .map_err(|e| {
            err(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Falha ao executar o instalador: {e}"),
            )
        })?;
    if output.status.success() {
        return Ok(());
    }
    let mut log = String::from_utf8_lossy(&output.stdout).into_owned();
    log.push_str(&String::from_utf8_lossy(&output.stderr));
    let log: String = log
        .chars()
        .rev()
        .take(1600)
        .collect::<String>()
        .chars()
        .rev()
        .collect();
    Err(err(
        StatusCode::BAD_GATEWAY,
        format!("O instalador falhou. Saída:\n{log}"),
    ))
}

async fn forge_promotion_version(client: &reqwest::Client, mc: &str) -> Result<String, ApiErr> {
    let promotions: Value = client
        .get("https://files.minecraftforge.net/net/minecraftforge/forge/promotions_slim.json")
        .header("User-Agent", format!("ShadowPainel/{APP_VERSION}"))
        .send()
        .await
        .map_err(|e| err(StatusCode::BAD_GATEWAY, format!("Forge: {e}")))?
        .error_for_status()
        .map_err(|e| err(StatusCode::BAD_GATEWAY, format!("Forge retornou erro: {e}")))?
        .json()
        .await
        .map_err(|e| err(StatusCode::BAD_GATEWAY, format!("Forge JSON: {e}")))?;
    let promos = &promotions["promos"];
    promos[&format!("{mc}-recommended")]
        .as_str()
        .or_else(|| promos[&format!("{mc}-latest")].as_str())
        .map(str::to_owned)
        .ok_or_else(|| {
            err(
                StatusCode::NOT_FOUND,
                format!("O Forge não possui uma versão compatível com Minecraft {mc}."),
            )
        })
}

async fn install_forge(
    client: &reqwest::Client,
    java: &str,
    dir: &Path,
    mc: &str,
    loader: Option<&str>,
) -> Result<(), ApiErr> {
    let loader = match loader.filter(|value| !value.trim().is_empty()) {
        Some(value) => value.trim().to_owned(),
        None => forge_promotion_version(client, mc).await?,
    };
    let url = format!(
        "https://maven.minecraftforge.net/net/minecraftforge/forge/{mc}-{loader}/forge-{mc}-{loader}-installer.jar"
    );
    let installer = dir.join(".shadowpainel-forge-installer.jar");
    save_download(client, &url, &installer).await?;
    let result = run_installer(java, dir, &installer, &["--installServer"]).await;
    let _ = tokio::fs::remove_file(&installer).await;
    result
}

async fn install_neoforge(
    client: &reqwest::Client,
    java: &str,
    dir: &Path,
    loader: &str,
) -> Result<(), ApiErr> {
    let url = format!(
        "https://maven.neoforged.net/releases/net/neoforged/neoforge/{loader}/neoforge-{loader}-installer.jar"
    );
    let installer = dir.join(".shadowpainel-neoforge-installer.jar");
    save_download(client, &url, &installer).await?;
    let result = run_installer(java, dir, &installer, &["--installServer"]).await;
    let _ = tokio::fs::remove_file(&installer).await;
    result
}

async fn install_quilt(
    client: &reqwest::Client,
    java: &str,
    dir: &Path,
    mc: &str,
    loader: Option<&str>,
) -> Result<(), ApiErr> {
    let installers: Vec<Value> = client
        .get("https://meta.quiltmc.org/v3/versions/installer")
        .header("User-Agent", format!("ShadowPainel/{APP_VERSION}"))
        .send()
        .await
        .map_err(|e| err(StatusCode::BAD_GATEWAY, format!("Instalador Quilt: {e}")))?
        .error_for_status()
        .map_err(|e| err(StatusCode::BAD_GATEWAY, format!("Quilt retornou erro: {e}")))?
        .json()
        .await
        .map_err(|e| {
            err(
                StatusCode::BAD_GATEWAY,
                format!("Instalador Quilt JSON: {e}"),
            )
        })?;
    let url = installers
        .first()
        .and_then(|v| v["url"].as_str())
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "Instalador Quilt não encontrado."))?;
    let installer = dir.join(".shadowpainel-quilt-installer.jar");
    save_download(client, url, &installer).await?;
    let installdir = format!("--install-dir={}", dir.display());
    let mut args = vec!["install", "server", mc, "--download-server", &installdir];
    if let Some(loader) = loader.filter(|v| !v.trim().is_empty()) {
        args.insert(3, loader);
    }
    let result = run_installer(java, dir, &installer, &args).await;
    let _ = tokio::fs::remove_file(&installer).await;
    result?;
    if detect_launch(dir).is_none() {
        return Err(err(
            StatusCode::BAD_GATEWAY,
            "O instalador do Quilt terminou sem gerar um servidor inicializável.",
        ));
    }
    Ok(())
}

async fn install_vanilla(client: &reqwest::Client, dir: &Path, mc: &str) -> Result<(), ApiErr> {
    let manifest: Value = client
        .get("https://launchermeta.mojang.com/mc/game/version_manifest.json")
        .header("User-Agent", format!("ShadowPainel/{APP_VERSION}"))
        .send()
        .await
        .map_err(|e| err(StatusCode::BAD_GATEWAY, format!("Mojang: {e}")))?
        .error_for_status()
        .map_err(|e| {
            err(
                StatusCode::BAD_GATEWAY,
                format!("Mojang retornou erro: {e}"),
            )
        })?
        .json()
        .await
        .map_err(|e| err(StatusCode::BAD_GATEWAY, format!("Manifesto Mojang: {e}")))?;
    let metadata_url = manifest["versions"]
        .as_array()
        .and_then(|list| list.iter().find(|v| v["id"] == mc))
        .and_then(|v| v["url"].as_str())
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "Versão Minecraft não encontrada."))?;
    let metadata: Value = client
        .get(metadata_url)
        .header("User-Agent", format!("ShadowPainel/{APP_VERSION}"))
        .send()
        .await
        .map_err(|e| err(StatusCode::BAD_GATEWAY, format!("Mojang: {e}")))?
        .error_for_status()
        .map_err(|e| {
            err(
                StatusCode::BAD_GATEWAY,
                format!("Mojang retornou erro: {e}"),
            )
        })?
        .json()
        .await
        .map_err(|e| err(StatusCode::BAD_GATEWAY, format!("Metadados Mojang: {e}")))?;
    let url = metadata["downloads"]["server"]["url"]
        .as_str()
        .ok_or_else(|| {
            err(
                StatusCode::NOT_FOUND,
                "Esta versão não oferece server.jar oficial.",
            )
        })?;
    save_download(client, url, &dir.join("server.jar")).await
}

async fn install_paper(
    client: &reqwest::Client,
    dir: &Path,
    mc: &str,
    kind: &str,
) -> Result<(), ApiErr> {
    let url = if kind == "paper" {
        let build: Value = client
            .get(format!(
                "https://fill.papermc.io/v3/projects/paper/versions/{mc}/builds/latest"
            ))
            .header("User-Agent", format!("ShadowPainel/{APP_VERSION}"))
            .send()
            .await
            .map_err(|e| err(StatusCode::BAD_GATEWAY, format!("Paper: {e}")))?
            .error_for_status()
            .map_err(|e| err(StatusCode::BAD_GATEWAY, format!("Paper retornou erro: {e}")))?
            .json()
            .await
            .map_err(|e| err(StatusCode::BAD_GATEWAY, format!("Paper JSON: {e}")))?;
        build["downloads"]["server:default"]["url"]
            .as_str()
            .ok_or_else(|| err(StatusCode::NOT_FOUND, "Build Paper não encontrada."))?
            .to_string()
    } else {
        let builds: Value = client
            .get(format!("https://api.purpurmc.org/v2/purpur/{mc}"))
            .header("User-Agent", format!("ShadowPainel/{APP_VERSION}"))
            .send()
            .await
            .map_err(|e| err(StatusCode::BAD_GATEWAY, format!("Purpur: {e}")))?
            .error_for_status()
            .map_err(|e| {
                err(
                    StatusCode::BAD_GATEWAY,
                    format!("Purpur retornou erro: {e}"),
                )
            })?
            .json()
            .await
            .map_err(|e| err(StatusCode::BAD_GATEWAY, format!("Purpur JSON: {e}")))?;
        let build = builds["builds"]["latest"]
            .as_str()
            .or_else(|| {
                builds["builds"]["all"]
                    .as_array()
                    .and_then(|b| b.last())
                    .and_then(Value::as_str)
            })
            .ok_or_else(|| err(StatusCode::NOT_FOUND, "Build Purpur não encontrada."))?;
        format!("https://api.purpurmc.org/v2/purpur/{mc}/{build}/download")
    };
    save_download(client, &url, &dir.join("server.jar")).await
}

#[derive(Serialize)]
struct ServerTypeOption {
    id: String,
    name: String,
    description: String,
    icon_url: String,
}

fn mcjars_server_types() -> Vec<ServerTypeOption> {
    [
        ("vanilla", "Vanilla", "Servidor oficial do Minecraft"),
        ("paper", "Paper", "Plugins e alto desempenho"),
        (
            "pufferfish",
            "Pufferfish",
            "Paper otimizado para desempenho",
        ),
        ("spigot", "Spigot", "Servidor Bukkit/Spigot"),
        ("folia", "Folia", "Paper para regiões independentes"),
        ("purpur", "Purpur", "Paper com configurações avançadas"),
        ("waterfall", "Waterfall", "Proxy compatível com BungeeCord"),
        ("velocity", "Velocity", "Proxy moderno para redes"),
        ("fabric", "Fabric", "Loader leve para mods"),
        ("bungeecord", "BungeeCord", "Proxy clássico para redes"),
        ("quilt", "Quilt", "Loader compatível com mods Fabric"),
        ("forge", "Forge", "Loader tradicional para mods"),
        ("neoforge", "NeoForge", "Loader moderno para mods"),
        ("mohist", "Mohist", "Forge com suporte a plugins"),
        ("arclight", "Arclight", "Forge/Fabric com suporte a plugins"),
        ("sponge", "Sponge", "API para mods e plugins"),
        ("leaves", "Leaves", "Fork de Paper focado em desempenho"),
        ("canvas", "Canvas", "Servidor experimental"),
        ("aspaper", "ASPaper", "Fork compatível com Paper"),
        (
            "legacy_fabric",
            "Legacy Fabric",
            "Fabric para versões antigas",
        ),
        ("loohp_limbo", "LooHP Limbo", "Servidor limbo"),
        ("nanolimbo", "NanoLimbo", "Servidor limbo leve"),
        ("divinemc", "DivineMC", "Fork otimizado de Minecraft"),
        ("magma", "Magma", "Forge com suporte a plugins"),
        ("leaf", "Leaf", "Fork de Paper"),
        (
            "velocity_ctd",
            "Velocity CTD",
            "Build alternativa do Velocity",
        ),
        ("youer", "Youer", "Servidor compatível com múltiplas APIs"),
        ("pluto", "Pluto", "Servidor experimental"),
    ]
    .into_iter()
    .map(|(id, name, description)| ServerTypeOption {
        id: id.into(),
        name: name.into(),
        description: description.into(),
        icon_url: format!("https://s3.mcjars.app/icons/{id}.png"),
    })
    .collect()
}

async fn server_types() -> Json<Value> {
    Json(json!({"types": mcjars_server_types()}))
}

async fn install_mcjars(
    client: &reqwest::Client,
    dir: &Path,
    mc: &str,
    loader: &str,
) -> Result<(), ApiErr> {
    let kind = mcjars_type(loader)
        .ok_or_else(|| err(StatusCode::BAD_REQUEST, "Tipo de servidor MCJars inválido."))?;
    let data: Value = client
        .get(format!("{MCJARS_API}/{kind}"))
        .header("User-Agent", format!("ShadowPainel/{APP_VERSION}"))
        .send()
        .await
        .map_err(|e| err(StatusCode::BAD_GATEWAY, format!("MCJars: {e}")))?
        .error_for_status()
        .map_err(|e| {
            err(
                StatusCode::BAD_GATEWAY,
                format!("MCJars retornou erro: {e}"),
            )
        })?
        .json()
        .await
        .map_err(|e| {
            err(
                StatusCode::BAD_GATEWAY,
                format!("MCJars JSON inválido: {e}"),
            )
        })?;
    let actions = data["builds"][mc]["latest"]["installation"]
        .as_array()
        .and_then(|groups| groups.first())
        .and_then(Value::as_array)
        .ok_or_else(|| {
            err(
                StatusCode::NOT_FOUND,
                format!("MCJars não possui uma build {kind} para Minecraft {mc}."),
            )
        })?;
    for action in actions {
        match action["type"].as_str().unwrap_or_default() {
            "download" => {
                let url = action["url"].as_str().ok_or_else(|| {
                    err(StatusCode::BAD_GATEWAY, "Ação de download MCJars sem URL.")
                })?;
                let file = action["file"].as_str().unwrap_or("server.jar");
                let target = safe_pack_path(dir, file).ok_or_else(|| {
                    err(StatusCode::BAD_GATEWAY, "Nome de arquivo MCJars inválido.")
                })?;
                save_download(client, url, &target).await?;
            }
            "unzip" => {
                let file = action["file"].as_str().unwrap_or("mcvapi.server.jar.zip");
                let archive = safe_pack_path(dir, file)
                    .ok_or_else(|| err(StatusCode::BAD_GATEWAY, "Arquivo ZIP MCJars inválido."))?;
                let location = action["location"].as_str().unwrap_or(".");
                let destination = if location == "." {
                    dir.to_path_buf()
                } else {
                    safe_pack_path(dir, location).ok_or_else(|| {
                        err(StatusCode::BAD_GATEWAY, "Destino ZIP MCJars inválido.")
                    })?
                };
                extract_zip(&archive, &destination, Vec::new()).await?;
            }
            "remove" => {
                if let Some(location) = action["location"].as_str() {
                    if let Some(path) = safe_pack_path(dir, location) {
                        if path.is_dir() {
                            let _ = tokio::fs::remove_dir_all(path).await;
                        } else {
                            let _ = tokio::fs::remove_file(path).await;
                        }
                    }
                }
            }
            _ => {}
        }
    }
    if detect_launch(dir).is_none() {
        return Err(err(
            StatusCode::BAD_GATEWAY,
            format!("A instalação MCJars {kind} terminou sem gerar um servidor inicializável."),
        ));
    }
    Ok(())
}

fn terraria_download_url(code: &str) -> String {
    format!("https://terraria.org/api/download/pc-dedicated-server/terraria-server-{code}.zip")
}

fn terraria_prefix(code: &str) -> String {
    let platform = if cfg!(windows) {
        "Windows"
    } else if cfg!(target_os = "macos") {
        "Mac"
    } else {
        "Linux"
    };
    format!("{code}/{platform}/")
}

async fn install_terraria_vanilla(
    client: &reqwest::Client,
    dir: &Path,
    version_code: &str,
) -> Result<(), ApiErr> {
    let archive = dir.join(".shadowpainel-terraria.zip");
    let url = terraria_download_url(version_code);
    save_download(client, &url, &archive).await?;
    let result = extract_zip(&archive, dir, vec![terraria_prefix(version_code)]).await;
    let _ = tokio::fs::remove_file(&archive).await;
    result?;
    for name in [
        "TerrariaServer.exe",
        "TerrariaServer.bin.x86_64",
        "TerrariaServer.bin.osx",
        "Terraria Server.app/Contents/MacOS/TerrariaServer.bin.osx",
    ] {
        let path = dir.join(name);
        if path.is_file() {
            make_executable(&path).await;
        }
    }
    if detect_launch(dir).is_none() {
        return Err(err(
            StatusCode::BAD_GATEWAY,
            terraria_launcher_error("terraria-vanilla"),
        ));
    }
    Ok(())
}

async fn install_terraria_tmodloader(client: &reqwest::Client, dir: &Path) -> Result<(), ApiErr> {
    let release: Value = client
        .get("https://api.github.com/repos/tModLoader/tModLoader/releases/latest")
        .header("User-Agent", format!("ShadowPainel/{APP_VERSION}"))
        .send()
        .await
        .map_err(|e| err(StatusCode::BAD_GATEWAY, format!("tModLoader: {e}")))?
        .error_for_status()
        .map_err(|e| {
            err(
                StatusCode::BAD_GATEWAY,
                format!("Release tModLoader rejeitado: {e}"),
            )
        })?
        .json()
        .await
        .map_err(|e| {
            err(
                StatusCode::BAD_GATEWAY,
                format!("JSON tModLoader inválido: {e}"),
            )
        })?;
    let url = release["assets"]
        .as_array()
        .and_then(|assets| {
            assets
                .iter()
                .find(|a| a["name"].as_str() == Some("tModLoader.zip"))
        })
        .and_then(|a| a["browser_download_url"].as_str())
        .ok_or_else(|| {
            err(
                StatusCode::NOT_FOUND,
                "O release tModLoader não possui tModLoader.zip.",
            )
        })?;
    let archive = dir.join(".shadowpainel-tmodloader.zip");
    save_download(client, url, &archive).await?;
    let result = extract_zip(&archive, dir, Vec::new()).await;
    let _ = tokio::fs::remove_file(&archive).await;
    result?;
    for name in [
        "start-tModLoaderServer.sh",
        "tModLoaderServer",
        "start-tModLoaderServer.bat",
    ] {
        let path = dir.join(name);
        if path.is_file() {
            make_executable(&path).await;
        }
    }
    if detect_launch(dir).is_none() {
        return Err(err(
            StatusCode::BAD_GATEWAY,
            terraria_launcher_error("terraria-tmodloader"),
        ));
    }
    Ok(())
}

fn terraria_version_code(version: &str) -> Option<&'static str> {
    terraria_versions()
        .into_iter()
        .find(|item| item.id == version.trim())
        .map(|item| item.code)
}

fn copy_tree_blocking(source: &Path, destination: &Path) -> Result<(), String> {
    fs::create_dir_all(destination).map_err(|e| e.to_string())?;
    for entry in fs::read_dir(source).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let from = entry.path();
        let name = entry.file_name();
        let name_text = name.to_string_lossy().to_lowercase();
        if from.is_dir()
            && [
                "worlds",
                "players",
                "logs",
                "backups",
                "config",
                "mods",
                "modsources",
            ]
            .iter()
            .any(|skip| name_text == *skip)
        {
            continue;
        }
        let to = destination.join(&name);
        if from.is_dir() {
            copy_tree_blocking(&from, &to)?;
        } else if from.is_file() {
            fs::copy(&from, &to).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

async fn copy_terraria_install(source: &Path, destination: &Path) -> Result<(), ApiErr> {
    let root = source
        .ancestors()
        .find(|path| {
            path.extension()
                .and_then(|v| v.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("app"))
        })
        .map(Path::to_path_buf)
        .unwrap_or_else(|| source.parent().unwrap_or(source).to_path_buf());
    let target = if root
        .extension()
        .and_then(|v| v.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("app"))
    {
        destination.join(root.file_name().unwrap_or_default())
    } else {
        destination.to_path_buf()
    };
    tokio::task::spawn_blocking(move || copy_tree_blocking(&root, &target))
        .await
        .map_err(|e| {
            err(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Falha ao copiar arquivos Terraria: {e}"),
            )
        })?
        .map_err(|e| {
            err(
                StatusCode::BAD_REQUEST,
                format!("Falha ao copiar arquivos Terraria: {e}"),
            )
        })
}

async fn install_terraria(
    client: &reqwest::Client,
    dir: &Path,
    loader: &str,
    version: &str,
    selected_executable: Option<&str>,
    use_steam: bool,
) -> Result<(), ApiErr> {
    if use_steam {
        let (source, _) = (if loader == "terraria-tmodloader" {
            steam_game_dir("1281930", &["tModLoader", "tModLoader"])
        } else {
            steam_game_dir("105600", &["Terraria", "terraria"])
        })
        .ok_or_else(|| {
            err(
                StatusCode::NOT_FOUND,
                "Não encontrei esta instalação na Steam.",
            )
        })?;
        let target = dir.to_path_buf();
        tokio::task::spawn_blocking(move || copy_directory_contents(&source, &target))
            .await
            .map_err(|e| {
                err(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    format!("Cópia Steam interrompida: {e}"),
                )
            })?
            .map_err(|e| {
                err(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    format!("Falha ao copiar arquivos da Steam: {e}"),
                )
            })?;
        if detect_launch(dir).is_none() {
            return Err(err(
                StatusCode::BAD_GATEWAY,
                terraria_launcher_error(loader),
            ));
        }
        return Ok(());
    }
    let version_code = terraria_version_code(version).ok_or_else(|| {
        err(
            StatusCode::BAD_REQUEST,
            "Versão Terraria não disponível no catálogo oficial.",
        )
    })?;
    if loader == "terraria-tmodloader" {
        install_terraria_tmodloader(client, dir).await?;
    } else {
        install_terraria_vanilla(client, dir, version_code).await?;
    }
    if let Some(source) = selected_executable.map(str::trim).filter(|v| !v.is_empty()) {
        let source = PathBuf::from(source);
        if !source.is_file() {
            return Err(err(
                StatusCode::BAD_REQUEST,
                "O executável Terraria selecionado não existe.",
            ));
        }
        copy_terraria_install(&source, dir).await?;
        for candidate in terraria_native_candidates() {
            let path = dir.join(candidate);
            if path.is_file() {
                make_executable(&path).await;
            }
        }
    }
    Ok(())
}

fn copy_directory_contents(source: &Path, target: &Path) -> std::io::Result<()> {
    fs::create_dir_all(target)?;
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let source_path = entry.path();
        let target_path = target.join(entry.file_name());
        if source_path.is_dir() {
            copy_directory_contents(&source_path, &target_path)?;
        } else if source_path.is_file() {
            fs::copy(source_path, target_path)?;
        }
    }
    Ok(())
}

async fn install_loader(
    client: &reqwest::Client,
    java: &str,
    dir: &Path,
    mc: &str,
    loader: &str,
    loader_version: Option<&str>,
) -> Result<(), ApiErr> {
    if mcjars_type(loader).is_some() {
        return install_mcjars(client, dir, mc, loader).await;
    }
    match loader {
        "fabric" => install_fabric(client, dir, mc, loader_version).await,
        "quilt" => install_quilt(client, java, dir, mc, loader_version).await,
        "forge" => install_forge(client, java, dir, mc, loader_version).await,
        "neoforge" => {
            let version = loader_version.unwrap_or_default().trim();
            if version.is_empty() {
                return Err(err(
                    StatusCode::BAD_REQUEST,
                    "A versão do NeoForge não foi informada.",
                ));
            }
            install_neoforge(client, java, dir, version).await
        }
        "paper" | "purpur" => install_paper(client, dir, mc, loader).await,
        _ => install_vanilla(client, dir, mc).await,
    }
}

async fn create_server(
    State(app): State<AppState>,
    Json(req): Json<CreateServerRequest>,
) -> ApiResult {
    if req.server_name.trim().is_empty()
        || req.version.trim().is_empty()
        || req.server_dir.trim().is_empty()
    {
        return Err(err(
            StatusCode::BAD_REQUEST,
            "Nome, versão e pasta são obrigatórios.",
        ));
    }
    if req.kind != "minecraft" && req.kind != "terraria" {
        return Err(err(
            StatusCode::BAD_REQUEST,
            "Plataforma de servidor não suportada.",
        ));
    }
    if req.kind == "terraria"
        && !matches!(
            req.loader.as_str(),
            "terraria-vanilla" | "terraria-tmodloader"
        )
    {
        return Err(err(StatusCode::BAD_REQUEST, "Tipo Terraria inválido."));
    }
    if req.kind == "minecraft" && !valid_loader(&req.loader) {
        return Err(err(
            StatusCode::BAD_REQUEST,
            "Tipo de servidor não suportado.",
        ));
    }
    if req.kind == "minecraft"
        && !matches!(req.base_loader.trim(), "" | "fabric" | "forge" | "neoforge")
    {
        return Err(err(
            StatusCode::BAD_REQUEST,
            "Loader-base inválido. Use Fabric, Forge ou NeoForge.",
        ));
    }
    if !(1..=64).contains(&req.memory_limit_gb) {
        return Err(err(
            StatusCode::BAD_REQUEST,
            "Memória deve ficar entre 1 e 64 GB.",
        ));
    }
    let dir = expand(&req.server_dir);
    tokio::fs::create_dir_all(&dir).await.map_err(|e| {
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Falha ao criar pasta: {e}"),
        )
    })?;
    if detect_launch(&dir).is_some() || dir.join("server.properties").is_file() {
        return Err(err(
            StatusCode::CONFLICT,
            "Esta pasta já possui uma instalação de servidor.",
        ));
    }

    {
        let i = app.0.lock().await;
        if i.status != Status::Offline || i.installing {
            return Err(err(
                StatusCode::CONFLICT,
                "Pare o servidor e aguarde instalações antes de criar outro.",
            ));
        }
    }
    let java_path = if req.kind == "terraria" {
        String::new()
    } else {
        ensure_java_for_version(&app, req.version.trim()).await?
    };
    {
        let mut i = app.0.lock().await;
        if i.status != Status::Offline || i.installing {
            return Err(err(
                StatusCode::CONFLICT,
                "Pare o servidor e aguarde instalações antes de criar outro.",
            ));
        }
        i.installing = true;
    }

    let client = reqwest::Client::new();
    let result = if req.kind == "terraria" {
        install_terraria(
            &client,
            &dir,
            req.loader.trim(),
            req.version.trim(),
            req.terraria_executable.as_deref(),
            req.use_steam,
        )
        .await
    } else {
        install_loader(
            &client,
            &java_path,
            &dir,
            req.version.trim(),
            req.loader.trim(),
            None,
        )
        .await
    };

    let mut i = app.0.lock().await;
    i.installing = false;
    result.inspect_err(|_| {
        i.push(
            "Falha ao instalar o servidor. Veja os detalhes no aviso.",
            "error",
        );
    })?;
    i.cfg.server_name = req.server_name.trim().into();
    i.cfg.kind = req.kind.trim().into();
    i.cfg.version = req.version.trim().into();
    i.cfg.loader = req.loader.trim().into();
    i.cfg.base_loader = req.base_loader.trim().to_string();
    i.cfg.server_dir = req.server_dir.trim().into();
    i.cfg.memory_limit_gb = req.memory_limit_gb;
    i.persist().await.map_err(|e| {
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Falha ao salvar configuração: {e}"),
        )
    })?;
    i.push(
        format!("Servidor {} {} instalado.", req.loader, req.version),
        "success",
    );
    Ok(Json(view(&mut i)))
}

// ───────────────────────── Conteúdo ─────────────────────────

#[derive(Deserialize)]
struct ContentQuery {
    kind: Option<String>,
}

fn content_dir(base: &std::path::Path, kind: &str) -> Option<PathBuf> {
    match kind {
        "mods" if base.join("Mods").is_dir() => Some(base.join("Mods")),
        "mods" | "plugins" | "datapacks" => Some(base.join(kind)),
        _ => None,
    }
}

#[derive(Serialize)]
struct ContentItem {
    filename: String,
    size: u64,
    title: Option<String>,
    kind: String,
    project_id: Option<String>,
    version_number: Option<String>,
    icon_url: Option<String>,
    installed_version: Option<String>,
    source: Option<String>,
}

#[derive(Serialize, Deserialize, Clone)]
struct InstalledContent {
    project_id: String,
    kind: String,
    filename: String,
    version_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    version_number: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    icon_url: Option<String>,
    #[serde(default = "default_content_source")]
    source: String,
}

fn default_content_source() -> String {
    "modrinth".into()
}

fn default_install_dependencies() -> bool {
    true
}

fn content_source(source: Option<&str>) -> Result<&'static str, ApiErr> {
    match source.unwrap_or("modrinth").trim().to_lowercase().as_str() {
        "modrinth" | "" => Ok("modrinth"),
        "curseforge" | "curse" | "cf" => Ok("curseforge"),
        _ => Err(err(
            StatusCode::BAD_REQUEST,
            "Fonte de conteúdo inválida (use modrinth ou curseforge).",
        )),
    }
}

fn valid_project_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
}

fn value_id(value: &Value) -> Option<String> {
    value
        .as_str()
        .map(str::to_owned)
        .or_else(|| value.as_i64().map(|id| id.to_string()))
        .or_else(|| value.as_u64().map(|id| id.to_string()))
}

fn content_manifest(base: &std::path::Path) -> PathBuf {
    base.join(".shadowpainel-content.json")
}
async fn read_installed_content(base: &std::path::Path) -> Vec<InstalledContent> {
    tokio::fs::read(content_manifest(base))
        .await
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

async fn synchronized_installed_content(base: &Path) -> Vec<InstalledContent> {
    let items = read_installed_content(base).await;
    let mut valid = Vec::with_capacity(items.len());
    let mut changed = false;
    for item in &items {
        let exists = if let Some(dir) = content_dir(base, &item.kind) {
            tokio::fs::metadata(dir.join(&item.filename))
                .await
                .map(|meta| meta.is_file())
                .unwrap_or(false)
        } else {
            false
        };
        if exists {
            valid.push(item.clone());
        } else {
            changed = true;
        }
    }
    if changed {
        let _ = write_installed_content(base, &valid).await;
    }
    valid
}
async fn enrich_installed_content(
    client: &reqwest::Client,
    items: &mut [InstalledContent],
) -> bool {
    let mut changed = false;
    let project_ids: Vec<String> = items
        .iter()
        .filter(|item| {
            item.source == "modrinth" && (item.title.is_none() || item.icon_url.is_none())
        })
        .map(|item| item.project_id.clone())
        .filter(|id| !id.is_empty())
        .collect::<std::collections::HashSet<_>>()
        .into_iter()
        .collect();

    if !project_ids.is_empty() {
        if let Ok(ids) = serde_json::to_string(&project_ids) {
            let url = format!(
                "https://api.modrinth.com/v2/projects?ids={}",
                urlencoding::encode(&ids)
            );
            if let Ok(response) = client
                .get(url)
                .header("User-Agent", format!("ShadowPainel/{APP_VERSION}"))
                .send()
                .await
            {
                if let Ok(projects) = response.json::<Vec<Value>>().await {
                    let by_id: HashMap<String, Value> = projects
                        .into_iter()
                        .filter_map(|project| {
                            Some((project.get("id")?.as_str()?.to_string(), project))
                        })
                        .collect();
                    for item in items.iter_mut() {
                        if let Some(project) = by_id.get(&item.project_id) {
                            let title = project
                                .get("title")
                                .and_then(Value::as_str)
                                .map(str::to_owned);
                            let icon = project
                                .get("icon_url")
                                .and_then(Value::as_str)
                                .map(str::to_owned);
                            if item.title != title || item.icon_url != icon {
                                item.title = title;
                                item.icon_url = icon;
                                changed = true;
                            }
                        }
                    }
                }
            }
        }
    }

    let version_ids: Vec<String> = items
        .iter()
        .filter(|item| item.source == "modrinth" && item.version_number.is_none())
        .map(|item| item.version_id.clone())
        .filter(|id| !id.is_empty())
        .collect::<std::collections::HashSet<_>>()
        .into_iter()
        .collect();
    if !version_ids.is_empty() {
        if let Ok(ids) = serde_json::to_string(&version_ids) {
            let url = format!(
                "https://api.modrinth.com/v2/versions?ids={}",
                urlencoding::encode(&ids)
            );
            if let Ok(response) = client
                .get(url)
                .header("User-Agent", format!("ShadowPainel/{APP_VERSION}"))
                .send()
                .await
            {
                if let Ok(versions) = response.json::<Vec<Value>>().await {
                    let by_id: HashMap<String, Value> = versions
                        .into_iter()
                        .filter_map(|version| {
                            Some((version.get("id")?.as_str()?.to_string(), version))
                        })
                        .collect();
                    for item in items.iter_mut() {
                        if let Some(version) = by_id.get(&item.version_id) {
                            let number = version
                                .get("version_number")
                                .and_then(Value::as_str)
                                .map(str::to_owned);
                            if item.version_number != number {
                                item.version_number = number;
                                changed = true;
                            }
                        }
                    }
                }
            }
        }
    }
    changed
}

async fn write_installed_content(
    base: &std::path::Path,
    items: &[InstalledContent],
) -> Result<(), ApiErr> {
    let bytes = serde_json::to_vec_pretty(items).map_err(|e| {
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Falha ao preparar catálogo: {e}"),
        )
    })?;
    tokio::fs::write(content_manifest(base), bytes)
        .await
        .map_err(|e| {
            err(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Falha ao salvar catálogo: {e}"),
            )
        })
}

async fn list_content(
    State(app): State<AppState>,
    axum::extract::Query(query): axum::extract::Query<ContentQuery>,
) -> Result<Json<Value>, ApiErr> {
    let kind = query.kind.unwrap_or_else(|| "mods".into());
    let i = app.0.lock().await;
    let base = expand(&i.cfg.server_dir);
    let dir = content_dir(&base, &kind)
        .ok_or_else(|| err(StatusCode::BAD_REQUEST, "Tipo de conteúdo inválido."))?;
    drop(i);
    tokio::fs::create_dir_all(&dir).await.map_err(|e| {
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Falha na pasta: {e}"),
        )
    })?;
    let mut entries = tokio::fs::read_dir(&dir).await.map_err(|e| {
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Falha ao listar conteúdo: {e}"),
        )
    })?;
    let mut installed = synchronized_installed_content(&base).await;
    let client = reqwest::Client::new();
    if enrich_installed_content(&client, &mut installed).await {
        let _ = write_installed_content(&base, &installed).await;
    }
    let metadata: HashMap<String, InstalledContent> = installed
        .into_iter()
        .filter(|item| item.kind == kind)
        .map(|item| (item.filename.clone(), item))
        .collect();
    let mut items = Vec::new();

    while let Some(entry) = entries.next_entry().await.map_err(|e| {
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Falha ao ler conteúdo: {e}"),
        )
    })? {
        let Some(file_meta) = entry.metadata().await.ok().filter(|m| m.is_file()) else {
            continue;
        };
        let filename = entry.file_name().to_string_lossy().into_owned();
        if filename.starts_with('.') {
            continue;
        }
        let stored = metadata.get(&filename);
        let version_number = stored
            .and_then(|item| item.version_number.clone())
            .or_else(|| Some(filename.trim_end_matches(".jar").to_string()));

        items.push(ContentItem {
            filename,
            size: file_meta.len(),
            title: stored.and_then(|item| item.title.clone()),
            kind: kind.clone(),
            project_id: stored.map(|item| item.project_id.clone()),
            version_number: version_number.clone(),
            icon_url: stored.and_then(|item| item.icon_url.clone()),
            installed_version: version_number,
            source: stored.map(|item| item.source.clone()),
        });
    }
    items.sort_by_key(|a| a.filename.to_lowercase());
    Ok(Json(json!({"items": items})))
}

#[derive(Deserialize)]
struct ContentUploadQuery {
    kind: String,
    filename: String,
}

async fn upload_content(
    State(app): State<AppState>,
    axum::extract::Query(query): axum::extract::Query<ContentUploadQuery>,
    body: Body,
) -> Result<Json<Value>, ApiErr> {
    let filename = Path::new(&query.filename)
        .file_name()
        .and_then(|item| item.to_str())
        .filter(|item| *item == query.filename && !item.is_empty())
        .ok_or_else(|| err(StatusCode::BAD_REQUEST, "Nome de arquivo inválido."))?;
    let kind = query.kind.trim().to_ascii_lowercase();
    let (base, status, is_terraria) = {
        let i = app.0.lock().await;
        (
            expand(&i.cfg.server_dir),
            i.status,
            i.cfg.kind == "terraria",
        )
    };
    if status != Status::Offline {
        return Err(err(
            StatusCode::CONFLICT,
            "Pare o servidor antes de adicionar mods.",
        ));
    }
    if kind != "mods" {
        return Err(err(
            StatusCode::BAD_REQUEST,
            "O upload local está disponível para mods.",
        ));
    }
    let extension = Path::new(filename)
        .extension()
        .and_then(|item| item.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let valid = if is_terraria {
        extension == "tmod" || filename == "install.txt" || filename == "enabled.json"
    } else {
        extension == "jar" || extension == "zip"
    };
    if !valid {
        return Err(err(
            StatusCode::BAD_REQUEST,
            if is_terraria {
                "Terraria aceita arquivos .tmod, install.txt ou enabled.json."
            } else {
                "Minecraft aceita arquivos .jar ou .zip nesta área."
            },
        ));
    }
    let dir = content_dir(&base, "mods").ok_or_else(|| {
        err(
            StatusCode::BAD_REQUEST,
            "A pasta de mods do Terraria não pôde ser determinada.",
        )
    })?;
    tokio::fs::create_dir_all(&dir).await.map_err(|e| {
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Falha ao preparar Mods: {e}"),
        )
    })?;
    let target = dir.join(filename);
    let bytes = save_upload(body, &target, 512 * 1024 * 1024).await?;
    Ok(Json(
        json!({"ok": true, "filename": filename, "size": bytes}),
    ))
}

#[derive(Deserialize)]
struct ContentDeleteRequest {
    kind: String,
    filenames: Vec<String>,
}

async fn delete_content(
    State(app): State<AppState>,
    Json(req): Json<ContentDeleteRequest>,
) -> Result<Json<Value>, ApiErr> {
    let (base, status) = {
        let i = app.0.lock().await;
        (expand(&i.cfg.server_dir), i.status)
    };
    if status != Status::Offline {
        return Err(err(
            StatusCode::CONFLICT,
            "Pare o servidor antes de remover conteúdo.",
        ));
    }
    let dir = content_dir(&base, &req.kind)
        .ok_or_else(|| err(StatusCode::BAD_REQUEST, "Tipo de conteúdo inválido."))?;

    let mut deleted = Vec::new();
    let mut errors = Vec::new();
    let token = new_trash_token();
    let trash_dir = trash_root(&base)
        .join("content")
        .join(&token)
        .join(&req.kind);
    tokio::fs::create_dir_all(&trash_dir).await.map_err(|e| {
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Falha ao preparar a lixeira: {e}"),
        )
    })?;

    for filename in req.filenames {
        let safe_name = std::path::Path::new(&filename)
            .file_name()
            .and_then(|x| x.to_str())
            .filter(|x| *x == filename && !x.is_empty());

        if let Some(name) = safe_name {
            let path = dir.join(name);
            if path.exists() {
                if let Err(e) = tokio::fs::rename(&path, trash_dir.join(name)).await {
                    errors.push(format!("{name}: {e}"));
                } else {
                    deleted.push(name.to_string());
                }
            } else {
                errors.push(format!("{name}: não encontrado"));
            }
        } else {
            errors.push(format!("{filename}: nome inválido"));
        }
    }

    if deleted.is_empty() {
        let _ = tokio::fs::remove_dir_all(trash_root(&base).join("content").join(&token)).await;
        return Ok(Json(
            json!({"ok": false, "deleted": deleted, "errors": errors}),
        ));
    }

    let mut installed = read_installed_content(&base).await;
    let removed: Vec<InstalledContent> = installed
        .iter()
        .filter(|item| item.kind == req.kind && deleted.contains(&item.filename))
        .cloned()
        .collect();
    installed.retain(|x| {
        !deleted
            .iter()
            .any(|name| x.kind == req.kind && x.filename == *name)
    });
    write_installed_content(&base, &installed).await?;
    let removed_bytes = serde_json::to_vec_pretty(&removed).map_err(|e| {
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Falha ao preparar a lixeira: {e}"),
        )
    })?;
    tokio::fs::write(
        trash_root(&base)
            .join("content")
            .join(&token)
            .join("removed.json"),
        removed_bytes,
    )
    .await
    .map_err(|e| {
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Falha ao preparar a lixeira: {e}"),
        )
    })?;
    Ok(Json(
        json!({"ok": true, "deleted": deleted, "errors": errors, "undo_token": token}),
    ))
}

#[derive(Deserialize)]
struct ContentSearchRequest {
    query: String,
    kind: String,
    loader: String,
    version: String,
    category: Option<String>,
    #[serde(default)]
    source: Option<String>,
    #[serde(default)]
    offset: usize,
    #[serde(default = "default_content_limit")]
    limit: usize,
}

fn default_content_limit() -> usize {
    12
}

fn cf_search_hit(item: &Value, installed: bool) -> Value {
    let id = item.get("id").and_then(value_id).unwrap_or_default();
    let author = item
        .get("authors")
        .and_then(Value::as_array)
        .and_then(|authors| authors.first())
        .and_then(|author| author.get("name"))
        .and_then(Value::as_str)
        .map(str::to_owned);
    let icon = item
        .get("logo")
        .and_then(|logo| logo.get("thumbnailUrl").or_else(|| logo.get("url")))
        .and_then(Value::as_str)
        .map(str::to_owned);
    let latest = item
        .get("latestFilesIndexes")
        .and_then(Value::as_array)
        .and_then(|files| files.first());
    let version_number = latest
        .and_then(|file| file.get("filename"))
        .and_then(Value::as_str)
        .map(str::to_owned);
    let game_versions: Vec<String> = item
        .get("latestFilesIndexes")
        .and_then(Value::as_array)
        .map(|files| {
            files
                .iter()
                .filter_map(|file| file.get("gameVersion").and_then(Value::as_str))
                .map(str::to_owned)
                .collect::<std::collections::HashSet<_>>()
                .into_iter()
                .collect()
        })
        .unwrap_or_default();
    json!({
        "project_id": id,
        "title": item.get("name").and_then(Value::as_str).unwrap_or("Projeto CurseForge"),
        "description": item.get("summary").and_then(Value::as_str).unwrap_or_default(),
        "icon_url": icon,
        "downloads": item.get("downloadCount").and_then(Value::as_u64).unwrap_or(0),
        "author": author,
        "version_number": version_number,
        "game_versions": game_versions,
        "url": item.get("links").and_then(|links| links.get("websiteUrl")).and_then(Value::as_str),
        "installed": installed,
        "source": "curseforge",
    })
}

fn cf_version_item(file: &Value, loader: &str) -> Value {
    let game_versions: Vec<&str> = file
        .get("gameVersions")
        .and_then(Value::as_array)
        .map(|versions| {
            versions
                .iter()
                .filter_map(Value::as_str)
                .filter(|version| version.starts_with(|c: char| c.is_ascii_digit()))
                .collect()
        })
        .unwrap_or_default();
    json!({
        "id": file.get("id").and_then(value_id).unwrap_or_default(),
        "version_number": file.get("displayName").and_then(Value::as_str)
            .or_else(|| file.get("fileName").and_then(Value::as_str))
            .unwrap_or("Versão"),
        "filename": file.get("fileName").and_then(Value::as_str),
        "game_versions": game_versions,
        "loaders": [loader],
        "date_published": file.get("fileDate").and_then(Value::as_str),
        "downloads": file.get("downloadCount").and_then(Value::as_u64).unwrap_or(0),
        "source": "curseforge",
    })
}

async fn cf_file_metadata(
    cf: &CurseForge,
    project_id: &str,
    file_id: &str,
) -> Result<Value, ApiErr> {
    let data = cf
        .get(
            &format!("/mods/{project_id}/files/{file_id}"),
            &[("gameId", CF_GAME_ID.to_string())],
        )
        .await?;
    data.get("data").cloned().ok_or_else(|| {
        err(
            StatusCode::BAD_GATEWAY,
            "CurseForge não retornou o arquivo.",
        )
    })
}

async fn cf_file_download_url(
    cf: &CurseForge,
    project_id: &str,
    file_id: &str,
) -> Result<String, ApiErr> {
    let data = cf
        .get(
            &format!("/mods/{project_id}/files/{file_id}/download-url"),
            &[("gameId", CF_GAME_ID.to_string())],
        )
        .await?;
    data.get("data")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .filter(|url| url.starts_with("http"))
        .ok_or_else(|| {
            err(
                StatusCode::NOT_FOUND,
                "O autor desativou o download deste arquivo no CurseForge.",
            )
        })
}

async fn search_curseforge_content(
    app: &AppState,
    req: &ContentSearchRequest,
) -> Result<Json<Value>, ApiErr> {
    let class_id = content_class_id(&req.kind)?;
    let (base, key) = {
        let i = app.0.lock().await;
        (expand(&i.cfg.server_dir), i.cfg.curseforge_api_key.clone())
    };
    let client = reqwest::Client::new();
    let cf = CurseForge::new(&client, &key);
    let limit = req.limit.clamp(1, 24);
    let mut query: Vec<(&str, String)> = vec![
        ("gameId", CF_GAME_ID.to_string()),
        ("classId", class_id.to_string()),
        ("index", req.offset.to_string()),
        ("pageSize", limit.to_string()),
        ("sortField", "2".into()),
        ("sortOrder", "desc".into()),
    ];
    if !req.query.trim().is_empty() {
        query.push(("searchFilter", req.query.trim().to_string()));
    }
    if !req.version.trim().is_empty() {
        query.push(("gameVersion", req.version.trim().to_string()));
    }
    if req.kind == "mods" {
        let loader = content_loader(&req.kind, &req.loader);
        if let Some(loader_type) = cf_loader_type(&loader) {
            query.push(("modLoaderType", loader_type.to_string()));
        }
    }
    if let Some(category) = req
        .category
        .as_deref()
        .filter(|category| *category != "all")
        .and_then(|category| category.parse::<u32>().ok())
    {
        query.push(("categoryId", category.to_string()));
    }

    let data = cf.get("/mods/search", &query).await?;
    let installed: std::collections::HashSet<String> = synchronized_installed_content(&base)
        .await
        .into_iter()
        .filter(|item| item.kind == req.kind && item.source == "curseforge")
        .map(|item| item.project_id)
        .collect();
    let hits: Vec<Value> = data["data"]
        .as_array()
        .map(|items| {
            items
                .iter()
                .map(|item| {
                    let id = item.get("id").and_then(value_id).unwrap_or_default();
                    cf_search_hit(item, installed.contains(&id))
                })
                .collect()
        })
        .unwrap_or_default();
    let total = data
        .get("pagination")
        .and_then(|pagination| pagination.get("totalCount"))
        .cloned()
        .unwrap_or(json!(0));
    Ok(Json(json!({
        "hits": hits,
        "source": "curseforge",
        "total_hits": total,
        "offset": req.offset,
        "limit": limit,
    })))
}

async fn search_content(
    State(app): State<AppState>,
    Json(req): Json<ContentSearchRequest>,
) -> Result<Json<Value>, ApiErr> {
    let source = content_source(req.source.as_deref())?;
    if source == "curseforge" {
        return search_curseforge_content(&app, &req).await;
    }

    let project_type = match req.kind.as_str() {
        "plugins" => "plugin",
        "datapacks" => "datapack",
        _ => "mod",
    };
    let loader_facet = if req.kind == "mods" && req.loader != "vanilla" {
        format!(r#",["categories:{}"]"#, req.loader)
    } else {
        String::new()
    };

    let category_facet = match req.category {
        Some(cat) if !cat.is_empty() && cat != "all" => format!(r#",["categories:{}"]"#, cat),
        _ => String::new(),
    };
    let version_facet = if req.version.trim().is_empty() {
        String::new()
    } else {
        format!(r#",["versions:{}"]"#, req.version)
    };

    let facets = format!(
        r#"[["project_type:{}"]{}{}{}]"#,
        project_type, version_facet, loader_facet, category_facet
    );

    let limit = req.limit.clamp(1, 24);
    let url = format!(
        "https://api.modrinth.com/v2/search?query={}&facets={}&limit={}&offset={}",
        urlencoding::encode(&req.query),
        urlencoding::encode(&facets),
        limit,
        req.offset
    );

    let mut data: Value = reqwest::Client::new()
        .get(url)
        .header("User-Agent", format!("ShadowPainel/{APP_VERSION}"))
        .send()
        .await
        .map_err(|e| err(StatusCode::BAD_GATEWAY, format!("Falha na busca: {e}")))?
        .error_for_status()
        .map_err(|e| {
            err(
                StatusCode::BAD_GATEWAY,
                format!("Modrinth retornou erro: {e}"),
            )
        })?
        .json()
        .await
        .map_err(|e| err(StatusCode::BAD_GATEWAY, format!("Resposta inválida: {e}")))?;
    let base = {
        let i = app.0.lock().await;
        expand(&i.cfg.server_dir)
    };
    let installed: std::collections::HashSet<String> = synchronized_installed_content(&base)
        .await
        .into_iter()
        .filter(|x| x.kind == req.kind && x.source == "modrinth")
        .map(|x| x.project_id)
        .collect();
    data["source"] = Value::String("modrinth".into());
    if let Some(hits) = data.get_mut("hits").and_then(Value::as_array_mut) {
        for hit in hits {
            let id = hit
                .get("project_id")
                .and_then(Value::as_str)
                .unwrap_or_default();
            hit["installed"] = Value::Bool(installed.contains(id));
            hit["source"] = Value::String("modrinth".into());
        }
    }
    Ok(Json(data))
}

async fn modrinth_versions(
    client: &reqwest::Client,
    project_id: &str,
    loader: &str,
    version: &str,
) -> Result<Vec<Value>, ApiErr> {
    let mut request = client
        .get(format!(
            "https://api.modrinth.com/v2/project/{}/version",
            urlencoding::encode(project_id)
        ))
        .header("User-Agent", format!("ShadowPainel/{APP_VERSION}"));
    if !loader.trim().is_empty() {
        request = request.query(&[("loaders", json!([loader]).to_string())]);
    }
    if !version.trim().is_empty() {
        request = request.query(&[("game_versions", json!([version]).to_string())]);
    }
    let data: Value = request
        .send()
        .await
        .map_err(|e| {
            err(
                StatusCode::BAD_GATEWAY,
                format!("Falha ao buscar versões: {e}"),
            )
        })?
        .error_for_status()
        .map_err(|e| {
            err(
                StatusCode::BAD_GATEWAY,
                format!("Modrinth retornou erro: {e}"),
            )
        })?
        .json()
        .await
        .map_err(|e| err(StatusCode::BAD_GATEWAY, format!("Resposta inválida: {e}")))?;
    let mut versions = match data {
        Value::Array(items) => items,
        item => vec![item],
    };
    for item in &mut versions {
        item["source"] = Value::String("modrinth".into());
    }
    Ok(versions)
}

#[derive(Deserialize)]
struct ContentVersionsQuery {
    query: String,
    #[serde(default)]
    kind: String,
    #[serde(default)]
    loader: String,
    #[serde(default)]
    version: String,
    #[serde(default)]
    source: Option<String>,
}

async fn get_content_versions(
    State(app): State<AppState>,
    axum::extract::Query(query): axum::extract::Query<ContentVersionsQuery>,
) -> Result<Json<Value>, ApiErr> {
    let source = content_source(query.source.as_deref())?;
    if !valid_project_id(&query.query) {
        return Err(err(StatusCode::BAD_REQUEST, "Projeto inválido."));
    }
    if source == "curseforge" {
        if query.kind == "datapacks" {
            return Err(err(
                StatusCode::BAD_REQUEST,
                "O CurseForge não possui catálogo de datapacks.",
            ));
        }
        let key = app.0.lock().await.cfg.curseforge_api_key.clone();
        let client = reqwest::Client::new();
        let cf = CurseForge::new(&client, &key);
        let loader = content_loader(&query.kind, &query.loader);
        let mut params: Vec<(&str, String)> = vec![("pageSize", "50".into())];
        if !query.version.trim().is_empty() {
            params.push(("gameVersion", query.version.trim().to_string()));
        }
        if let Some(loader_type) = cf_loader_type(&loader) {
            params.push(("modLoaderType", loader_type.to_string()));
        }
        let data = cf
            .get(&format!("/mods/{}/files", query.query), &params)
            .await?;
        let items: Vec<Value> = data["data"]
            .as_array()
            .map(|files| {
                files
                    .iter()
                    .map(|file| cf_version_item(file, &loader))
                    .collect()
            })
            .unwrap_or_default();
        return Ok(Json(Value::Array(items)));
    }

    let loader = content_loader(&query.kind, &query.loader);
    let versions = modrinth_versions(
        &reqwest::Client::new(),
        &query.query,
        &loader,
        &query.version,
    )
    .await?;
    Ok(Json(Value::Array(versions)))
}

#[derive(Deserialize, Clone)]
struct ContentInstallRequest {
    project_id: String,
    kind: String,
    loader: String,
    version: String,
    version_id: Option<String>,
    #[serde(default)]
    source: Option<String>,
    #[serde(default = "default_install_dependencies")]
    install_dependencies: bool,
}

async fn remember_content(base: &Path, record: InstalledContent) -> Result<(), ApiErr> {
    let mut installed = read_installed_content(base).await;
    installed.retain(|item| {
        !(item.kind == record.kind
            && item.filename == record.filename
            && item.source == record.source)
    });
    installed.push(record);
    write_installed_content(base, &installed).await?;
    Ok(())
}

async fn install_modrinth_content(
    client: &reqwest::Client,
    dir: &Path,
    req: &ContentInstallRequest,
) -> Result<InstalledContent, ApiErr> {
    let version = if let Some(version_id) = req.version_id.as_deref().filter(|id| !id.is_empty()) {
        let data: Value = client
            .get(format!(
                "https://api.modrinth.com/v2/version/{}",
                urlencoding::encode(version_id)
            ))
            .header("User-Agent", format!("ShadowPainel/{APP_VERSION}"))
            .send()
            .await
            .map_err(|e| {
                err(
                    StatusCode::BAD_GATEWAY,
                    format!("Falha ao consultar versão: {e}"),
                )
            })?
            .error_for_status()
            .map_err(|e| {
                err(
                    StatusCode::BAD_GATEWAY,
                    format!("Modrinth retornou erro: {e}"),
                )
            })?
            .json()
            .await
            .map_err(|e| err(StatusCode::BAD_GATEWAY, format!("Resposta inválida: {e}")))?;
        Some(data)
    } else {
        modrinth_versions(
            client,
            &req.project_id,
            &content_loader(&req.kind, &req.loader),
            &req.version,
        )
        .await?
        .into_iter()
        .next()
    };
    let version = version.ok_or_else(|| {
        err(
            StatusCode::NOT_FOUND,
            "Nenhuma versão compatível encontrada.",
        )
    })?;

    let file = version["files"]
        .as_array()
        .and_then(|files| {
            files
                .iter()
                .find(|file| file["primary"].as_bool().unwrap_or(false))
                .or_else(|| files.first())
        })
        .ok_or_else(|| {
            err(
                StatusCode::NOT_FOUND,
                "Nenhum arquivo compatível encontrado.",
            )
        })?;
    let filename = file["filename"]
        .as_str()
        .ok_or_else(|| err(StatusCode::BAD_GATEWAY, "Nome de arquivo ausente."))?;
    let safe = safe_filename(filename)
        .ok_or_else(|| err(StatusCode::BAD_REQUEST, "Nome de arquivo inválido."))?;
    let download = file["url"]
        .as_str()
        .ok_or_else(|| err(StatusCode::BAD_GATEWAY, "URL de download ausente."))?;
    save_download(client, download, &dir.join(safe)).await?;

    Ok(InstalledContent {
        project_id: req.project_id.clone(),
        kind: req.kind.clone(),
        filename: safe.to_string(),
        version_id: version["id"]
            .as_str()
            .map(str::to_owned)
            .or_else(|| req.version_id.clone())
            .unwrap_or_default(),
        title: None,
        version_number: version["version_number"].as_str().map(str::to_owned),
        icon_url: None,
        source: "modrinth".into(),
    })
}

async fn install_curseforge_content(
    cf: &CurseForge,
    client: &reqwest::Client,
    dir: &Path,
    req: &ContentInstallRequest,
) -> Result<InstalledContent, ApiErr> {
    if req.kind == "datapacks" {
        return Err(err(
            StatusCode::BAD_REQUEST,
            "O CurseForge não possui catálogo de datapacks.",
        ));
    }
    let loader = content_loader(&req.kind, &req.loader);
    let file = if let Some(file_id) = req.version_id.as_deref().filter(|id| !id.is_empty()) {
        cf_file_metadata(cf, &req.project_id, file_id).await?
    } else {
        let mut params: Vec<(&str, String)> = vec![("pageSize", "50".into())];
        if !req.version.trim().is_empty() {
            params.push(("gameVersion", req.version.trim().to_string()));
        }
        if let Some(loader_type) = cf_loader_type(&loader) {
            params.push(("modLoaderType", loader_type.to_string()));
        }
        let data = cf
            .get(&format!("/mods/{}/files", req.project_id), &params)
            .await?;
        data["data"]
            .as_array()
            .and_then(|files| files.first())
            .cloned()
            .ok_or_else(|| {
                err(
                    StatusCode::NOT_FOUND,
                    "Nenhum arquivo compatível encontrado.",
                )
            })?
    };
    let file_id = file.get("id").and_then(value_id).ok_or_else(|| {
        err(
            StatusCode::BAD_GATEWAY,
            "CurseForge não retornou o arquivo.",
        )
    })?;
    let filename = file["fileName"]
        .as_str()
        .ok_or_else(|| err(StatusCode::BAD_GATEWAY, "Nome de arquivo ausente."))?;
    let safe = safe_filename(filename)
        .ok_or_else(|| err(StatusCode::BAD_REQUEST, "Nome de arquivo inválido."))?;
    let download = match cf_file_download_url(cf, &req.project_id, &file_id).await {
        Ok(url) => url,
        Err(error) => file["downloadUrl"]
            .as_str()
            .map(str::to_owned)
            .ok_or(error)?,
    };
    save_download(client, &download, &dir.join(safe)).await?;

    let project = cf
        .get(&format!("/mods/{}", req.project_id), &[])
        .await
        .ok()
        .and_then(|data| data.get("data").cloned());
    Ok(InstalledContent {
        project_id: req.project_id.clone(),
        kind: req.kind.clone(),
        filename: safe.to_string(),
        version_id: file_id,
        title: project
            .as_ref()
            .and_then(|project| project.get("name"))
            .and_then(Value::as_str)
            .map(str::to_owned),
        version_number: file["displayName"].as_str().map(str::to_owned),
        icon_url: project
            .as_ref()
            .and_then(|project| project.get("logo"))
            .and_then(|logo| logo.get("thumbnailUrl").or_else(|| logo.get("url")))
            .and_then(Value::as_str)
            .map(str::to_owned),
        source: "curseforge".into(),
    })
}

async fn required_modrinth_dependencies(version: &Value) -> Vec<String> {
    version
        .get("dependencies")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|dep| dep.get("dependency_type").and_then(Value::as_str) == Some("required"))
        .filter_map(|dep| {
            dep.get("project_id")
                .and_then(Value::as_str)
                .map(str::to_owned)
        })
        .filter(|id| valid_project_id(id))
        .collect()
}

async fn required_curseforge_dependencies(
    _cf: &CurseForge,
    project_id: &str,
    file: &Value,
) -> Vec<String> {
    file.get("dependencies")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|dep| dep.get("relationType").and_then(Value::as_u64) == Some(3))
        .filter_map(|dep| dep.get("modId").and_then(value_id))
        .filter(|id| valid_project_id(id))
        .filter(|id| id != project_id)
        .collect()
}

#[async_recursion::async_recursion]
async fn install_content_tree(
    client: &reqwest::Client,
    cf: Option<&CurseForge>,
    base: &Path,
    req: ContentInstallRequest,
    visited: &mut std::collections::HashSet<String>,
    installed: &mut Vec<InstalledContent>,
) -> Result<Vec<String>, ApiErr> {
    let source = content_source(req.source.as_deref())?;
    let key = format!("{source}:{}:{}", req.kind, req.project_id);
    if !visited.insert(key) {
        return Ok(Vec::new());
    }
    let dir = content_dir(base, &req.kind)
        .ok_or_else(|| err(StatusCode::BAD_REQUEST, "Tipo de conteúdo inválido."))?;
    let dependencies;
    let record = if source == "modrinth" {
        let version = if let Some(id) = req.version_id.as_deref().filter(|id| !id.is_empty()) {
            client
                .get(format!(
                    "https://api.modrinth.com/v2/version/{}",
                    urlencoding::encode(id)
                ))
                .header("User-Agent", format!("ShadowPainel/{APP_VERSION}"))
                .send()
                .await
                .map_err(|e| {
                    err(
                        StatusCode::BAD_GATEWAY,
                        format!("Falha ao consultar dependência: {e}"),
                    )
                })?
                .error_for_status()
                .map_err(|e| {
                    err(
                        StatusCode::BAD_GATEWAY,
                        format!("Modrinth retornou erro: {e}"),
                    )
                })?
                .json::<Value>()
                .await
                .map_err(|e| err(StatusCode::BAD_GATEWAY, format!("Resposta inválida: {e}")))?
        } else {
            modrinth_versions(
                client,
                &req.project_id,
                &content_loader(&req.kind, &req.loader),
                &req.version,
            )
            .await?
            .into_iter()
            .next()
            .ok_or_else(|| {
                err(
                    StatusCode::NOT_FOUND,
                    "Nenhuma versão compatível encontrada.",
                )
            })?
        };
        dependencies = required_modrinth_dependencies(&version).await;
        install_modrinth_content(
            client,
            &dir,
            &(ContentInstallRequest {
                version_id: version.get("id").and_then(Value::as_str).map(str::to_owned),
                ..req.clone()
            }),
        )
        .await?
    } else {
        let cf =
            cf.ok_or_else(|| err(StatusCode::BAD_GATEWAY, "Cliente CurseForge indisponível."))?;
        if req.kind == "datapacks" {
            return Err(err(
                StatusCode::BAD_REQUEST,
                "O CurseForge não possui catálogo de datapacks.",
            ));
        }
        let loader = content_loader(&req.kind, &req.loader);
        let file = if let Some(id) = req.version_id.as_deref().filter(|id| !id.is_empty()) {
            cf_file_metadata(cf, &req.project_id, id).await?
        } else {
            let mut params = vec![
                ("pageSize", "50".to_string()),
                ("gameVersion", req.version.clone()),
            ];
            if let Some(loader_type) = cf_loader_type(&loader) {
                params.push(("modLoaderType", loader_type.to_string()));
            }
            cf.get(&format!("/mods/{}/files", req.project_id), &params)
                .await?["data"]
                .as_array()
                .and_then(|a| a.first())
                .cloned()
                .ok_or_else(|| {
                    err(
                        StatusCode::NOT_FOUND,
                        "Nenhum arquivo compatível encontrado.",
                    )
                })?
        };
        dependencies = required_curseforge_dependencies(cf, &req.project_id, &file).await;
        install_curseforge_content(
            cf,
            client,
            &dir,
            &(ContentInstallRequest {
                version_id: file.get("id").and_then(value_id),
                ..req.clone()
            }),
        )
        .await?
    };
    let filename = record.filename.clone();
    remember_content(base, record.clone()).await?;
    installed.push(record);
    let mut result = vec![filename];
    if req.install_dependencies {
        for dep in dependencies {
            let dep_req = ContentInstallRequest {
                project_id: dep,
                kind: req.kind.clone(),
                loader: req.loader.clone(),
                version: req.version.clone(),
                version_id: None,
                source: Some(source.into()),
                install_dependencies: true,
            };
            result
                .extend(install_content_tree(client, cf, base, dep_req, visited, installed).await?);
        }
    }
    Ok(result)
}

#[derive(Deserialize)]
struct ContentUpdatesRequest {
    kind: String,
    version: String,
}

async fn content_updates(
    State(app): State<AppState>,
    axum::extract::Query(query): axum::extract::Query<ContentUpdatesRequest>,
) -> Result<Json<Value>, ApiErr> {
    let (base, key, server_loader, base_loader) = {
        let i = app.0.lock().await;
        (
            expand(&i.cfg.server_dir),
            i.cfg.curseforge_api_key.clone(),
            i.cfg.loader.clone(),
            i.cfg.base_loader.clone(),
        )
    };
    let loader = content_loader(
        &query.kind,
        &effective_base_loader(&server_loader, &base_loader),
    );
    let installed = synchronized_installed_content(&base)
        .await
        .into_iter()
        .filter(|x| x.kind == query.kind)
        .collect::<Vec<_>>();
    let client = reqwest::Client::new();
    let cf = CurseForge::new(&client, &key);
    let mut updates = Vec::new();
    for item in installed {
        let latest = if item.source == "curseforge" {
            let mut params = vec![
                ("pageSize", "50".to_string()),
                ("gameVersion", query.version.clone()),
            ];
            if let Some(loader_type) = cf_loader_type(&loader) {
                params.push(("modLoaderType", loader_type.to_string()));
            }
            cf.get(&format!("/mods/{}/files", item.project_id), &params)
                .await
                .ok()
                .and_then(|d| d["data"].as_array().and_then(|a| a.first()).cloned())
                .map(|f| {
                    (
                        value_id(f.get("id").unwrap_or(&Value::Null)).unwrap_or_default(),
                        f.get("displayName")
                            .and_then(Value::as_str)
                            .unwrap_or("nova")
                            .to_string(),
                    )
                })
        } else {
            modrinth_versions(&client, &item.project_id, &loader, &query.version)
                .await
                .ok()
                .and_then(|v| v.first().cloned())
                .map(|v| {
                    (
                        v["id"].as_str().unwrap_or_default().to_string(),
                        v["version_number"].as_str().unwrap_or("nova").to_string(),
                    )
                })
        };
        if let Some((version_id, latest_version)) = latest {
            if version_id != item.version_id {
                updates.push(
                    json!({"key":format!("{}:{}:{}", item.source, item.kind, item.project_id), "project_id":item.project_id, "kind":item.kind, "filename":item.filename, "title":item.title, "source":item.source, "current_version":item.version_number.unwrap_or(item.version_id), "latest_version":latest_version, "version_id":version_id, "dependency":false})
                );
            }
        }
    }
    Ok(Json(json!({"updates":updates})))
}

#[derive(Deserialize)]
struct ContentUpdateInstallRequest {
    kind: String,
    loader: String,
    version: String,
    selected: Vec<Value>,
}

async fn install_content_updates(
    State(app): State<AppState>,
    Json(req): Json<ContentUpdateInstallRequest>,
) -> Result<Json<Value>, ApiErr> {
    let (base, key, status) = {
        let i = app.0.lock().await;
        (
            expand(&i.cfg.server_dir),
            i.cfg.curseforge_api_key.clone(),
            i.status,
        )
    };
    if status != Status::Offline {
        return Err(err(
            StatusCode::CONFLICT,
            "Pare o servidor antes de atualizar conteúdo.",
        ));
    }
    automatic_backup(&app, "antes-de-atualizar-conteudo").await?;
    let client = reqwest::Client::new();
    let cf = CurseForge::new(&client, &key);
    let mut done = Vec::new();
    for item in req.selected {
        let Some(project_id) = item.get("project_id").and_then(Value::as_str) else {
            continue;
        };
        let request = ContentInstallRequest {
            project_id: project_id.into(),
            kind: req.kind.clone(),
            loader: req.loader.clone(),
            version: req.version.clone(),
            version_id: item
                .get("version_id")
                .and_then(Value::as_str)
                .map(str::to_owned),
            source: item
                .get("source")
                .and_then(Value::as_str)
                .map(str::to_owned),
            install_dependencies: false,
        };
        let source = content_source(request.source.as_deref())?;
        let dir = content_dir(&base, &req.kind)
            .ok_or_else(|| err(StatusCode::BAD_REQUEST, "Tipo de conteúdo inválido."))?;
        let record = if source == "curseforge" {
            install_curseforge_content(&cf, &client, &dir, &request).await?
        } else {
            install_modrinth_content(&client, &dir, &request).await?
        };
        remember_content(&base, record.clone()).await?;
        done.push(record.filename);
    }
    Ok(Json(
        json!({"message":format!("{} item(ns) atualizado(s).", done.len()), "updated":done}),
    ))
}

async fn install_content(
    State(app): State<AppState>,
    Json(req): Json<ContentInstallRequest>,
) -> Result<Json<Value>, ApiErr> {
    let _source = content_source(req.source.as_deref())?;
    if !valid_project_id(&req.project_id) {
        return Err(err(StatusCode::BAD_REQUEST, "Projeto inválido."));
    }
    let (base, key, server_loader, base_loader) = {
        let i = app.0.lock().await;
        if i.installing {
            return Err(err(
                StatusCode::CONFLICT,
                "Aguarde a instalação em andamento antes de adicionar conteúdo.",
            ));
        }
        if i.status != Status::Offline {
            return Err(err(
                StatusCode::CONFLICT,
                "Pare o servidor antes de instalar conteúdo. Isso evita arquivos corrompidos.",
            ));
        }
        let base = expand(&i.cfg.server_dir);
        (
            base,
            i.cfg.curseforge_api_key.clone(),
            i.cfg.loader.clone(),
            i.cfg.base_loader.clone(),
        )
    };
    let mut req = req;
    validate_content_target(&req.kind, &server_loader, &base_loader)?;
    req.loader = content_loader(
        &req.kind,
        &effective_base_loader(&server_loader, &base_loader),
    );
    let dir = content_dir(&base, &req.kind)
        .ok_or_else(|| err(StatusCode::BAD_REQUEST, "Tipo de conteúdo inválido."))?;
    tokio::fs::create_dir_all(&dir).await.map_err(|e| {
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Falha na pasta: {e}"),
        )
    })?;
    automatic_backup(&app, &format!("antes-de-{}", req.kind)).await?;
    let client = reqwest::Client::new();
    let cf = CurseForge::new(&client, &key);
    let mut visited = std::collections::HashSet::new();
    let mut installed = Vec::new();
    install_content_tree(&client, Some(&cf), &base, req, &mut visited, &mut installed).await?;
    Ok(Json(
        json!({"ok": true, "installed": installed.iter().map(|x| &x.filename).collect::<Vec<_>>(), "count": installed.len()}),
    ))
}

// ───────────────────────── CurseForge ─────────────────────────

async fn curseforge_status(State(app): State<AppState>) -> Json<Value> {
    let key = app.0.lock().await.cfg.curseforge_api_key.clone();
    let client = reqwest::Client::new();
    let cf = CurseForge::new(&client, &key);
    let probe = cf
        .get(
            "/mods/search",
            &[
                ("gameId", CF_GAME_ID.to_string()),
                ("classId", CF_CLASS_MODS.to_string()),
                ("pageSize", "1".into()),
            ],
        )
        .await;
    let (ok, message) = match probe {
        Ok(_) => (
            true,
            if cf.mode() == "oficial" {
                "Chave oficial validada. O catálogo usa a API do CurseForge.".to_string()
            } else {
                "Usando o proxy público api.curse.tools (sem chave oficial).".to_string()
            },
        ),
        Err((_, Json(value))) => (
            false,
            value
                .get("error")
                .and_then(Value::as_str)
                .unwrap_or("CurseForge indisponível no momento.")
                .to_string(),
        ),
    };
    Json(json!({
        "mode": cf.mode(),
        "configured": cf.key.is_some(),
        "ok": ok,
        "message": message,
    }))
}

#[derive(Deserialize)]
struct CurseForgeConfigRequest {
    api_key: String,
}

async fn save_curseforge_config(
    State(app): State<AppState>,
    Json(req): Json<CurseForgeConfigRequest>,
) -> ApiResult {
    let key = req.api_key.trim().to_string();
    if key.chars().any(char::is_control) {
        return Err(err(
            StatusCode::BAD_REQUEST,
            "A chave do CurseForge contém caracteres inválidos.",
        ));
    }
    if !key.is_empty() {
        let client = reqwest::Client::new();
        let cf = CurseForge::new(&client, &key);
        if let Err((_, Json(value))) = cf
            .get(
                "/mods/search",
                &[
                    ("gameId", CF_GAME_ID.to_string()),
                    ("classId", CF_CLASS_MODS.to_string()),
                    ("pageSize", "1".into()),
                ],
            )
            .await
        {
            let detail = value
                .get("error")
                .and_then(Value::as_str)
                .unwrap_or("chave recusada");
            return Err(err(
                StatusCode::BAD_REQUEST,
                format!("Não foi possível validar a chave: {detail}"),
            ));
        }
    }
    let mut i = app.0.lock().await;
    i.cfg.curseforge_api_key = key.clone();
    i.persist().await.map_err(|e| {
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Falha ao salvar a chave: {e}"),
        )
    })?;
    i.push(
        if key.is_empty() {
            "CurseForge: usando o proxy público."
        } else {
            "CurseForge: chave oficial validada e salva."
        },
        "success",
    );
    Ok(Json(view(&mut i)))
}

// ───────────────────────── Modpacks ─────────────────────────

#[derive(Deserialize)]
struct ModpackSearchRequest {
    #[serde(default)]
    query: String,
    #[serde(default)]
    source: Option<String>,
    #[serde(default)]
    version: String,
    #[serde(default)]
    loader: String,
    #[serde(default)]
    offset: usize,
    #[serde(default = "default_content_limit")]
    limit: usize,
}

async fn search_modpacks(
    State(app): State<AppState>,
    Json(req): Json<ModpackSearchRequest>,
) -> Result<Json<Value>, ApiErr> {
    let source = content_source(req.source.as_deref())?;
    let limit = req.limit.clamp(1, 24);
    let client = reqwest::Client::new();
    if source == "curseforge" {
        let key = app.0.lock().await.cfg.curseforge_api_key.clone();
        let cf = CurseForge::new(&client, &key);
        let mut query: Vec<(&str, String)> = vec![
            ("gameId", CF_GAME_ID.to_string()),
            ("classId", CF_CLASS_MODPACKS.to_string()),
            ("index", req.offset.to_string()),
            ("pageSize", limit.to_string()),
            ("sortField", "2".into()),
            ("sortOrder", "desc".into()),
        ];
        if !req.query.trim().is_empty() {
            query.push(("searchFilter", req.query.trim().to_string()));
        }
        if !req.version.trim().is_empty() {
            query.push(("gameVersion", req.version.trim().to_string()));
        }
        if let Some(loader_type) = cf_loader_type(&req.loader) {
            query.push(("modLoaderType", loader_type.to_string()));
        }
        let data = cf.get("/mods/search", &query).await?;
        let hits: Vec<Value> = data["data"]
            .as_array()
            .map(|items| {
                items
                    .iter()
                    .map(|item| cf_search_hit(item, false))
                    .collect()
            })
            .unwrap_or_default();
        let total = data
            .get("pagination")
            .and_then(|pagination| pagination.get("totalCount"))
            .cloned()
            .unwrap_or(json!(0));
        return Ok(Json(json!({
            "hits": hits,
            "source": "curseforge",
            "total_hits": total,
            "offset": req.offset,
            "limit": limit,
        })));
    }

    let mut facets = vec![json!(["project_type:modpack"])];
    if !req.version.trim().is_empty() {
        facets.push(json!(format!("versions:{}", req.version.trim())));
    }
    if !req.loader.trim().is_empty() && req.loader != "vanilla" {
        facets.push(json!(format!("categories:{}", req.loader.trim())));
    }
    let data: Value = client
        .get("https://api.modrinth.com/v2/search")
        .header("User-Agent", format!("ShadowPainel/{APP_VERSION}"))
        .query(&[
            ("query", req.query.trim().to_string()),
            (
                "facets",
                serde_json::to_string(&facets).unwrap_or_else(|_| "[]".into()),
            ),
            ("limit", limit.to_string()),
            ("offset", req.offset.to_string()),
        ])
        .send()
        .await
        .map_err(|e| err(StatusCode::BAD_GATEWAY, format!("Falha na busca: {e}")))?
        .error_for_status()
        .map_err(|e| {
            err(
                StatusCode::BAD_GATEWAY,
                format!("Modrinth retornou erro: {e}"),
            )
        })?
        .json()
        .await
        .map_err(|e| err(StatusCode::BAD_GATEWAY, format!("Resposta inválida: {e}")))?;
    let mut data = data;
    data["source"] = Value::String("modrinth".into());
    if let Some(hits) = data.get_mut("hits").and_then(Value::as_array_mut) {
        for hit in hits {
            hit["source"] = Value::String("modrinth".into());
        }
    }
    Ok(Json(data))
}

#[derive(Deserialize)]
struct ModpackVersionsQuery {
    project_id: String,
    #[serde(default)]
    source: Option<String>,
    #[serde(default)]
    version: String,
    #[serde(default)]
    loader: String,
}

async fn modpack_versions(
    State(app): State<AppState>,
    axum::extract::Query(query): axum::extract::Query<ModpackVersionsQuery>,
) -> Result<Json<Value>, ApiErr> {
    let source = content_source(query.source.as_deref())?;
    if !valid_project_id(&query.project_id) {
        return Err(err(StatusCode::BAD_REQUEST, "Projeto inválido."));
    }
    let client = reqwest::Client::new();
    if source == "curseforge" {
        let key = app.0.lock().await.cfg.curseforge_api_key.clone();
        let cf = CurseForge::new(&client, &key);
        let mut params: Vec<(&str, String)> = vec![("pageSize", "50".into())];
        if !query.version.trim().is_empty() {
            params.push(("gameVersion", query.version.trim().to_string()));
        }
        if let Some(loader_type) = cf_loader_type(&query.loader) {
            params.push(("modLoaderType", loader_type.to_string()));
        }
        let data = cf
            .get(&format!("/mods/{}/files", query.project_id), &params)
            .await?;
        let loader = if query.loader.trim().is_empty() {
            "modpack"
        } else {
            query.loader.trim()
        };
        let items: Vec<Value> = data["data"]
            .as_array()
            .map(|files| {
                files
                    .iter()
                    .map(|file| cf_version_item(file, loader))
                    .collect()
            })
            .unwrap_or_default();
        return Ok(Json(Value::Array(items)));
    }
    let loader = if query.loader == "vanilla" || query.loader.trim().is_empty() {
        ""
    } else {
        query.loader.trim()
    };
    let versions = modrinth_versions(&client, &query.project_id, loader, &query.version).await?;
    Ok(Json(Value::Array(versions)))
}

struct ModpackPlan {
    minecraft: String,
    loader: String,
    loader_version: Option<String>,
    mrpack_files: Vec<(String, String)>,
    curseforge_files: Vec<(String, String)>,
}

impl ModpackPlan {
    fn empty(minecraft: String, loader: String, loader_version: Option<String>) -> Self {
        Self {
            minecraft,
            loader,
            loader_version,
            mrpack_files: Vec::new(),
            curseforge_files: Vec::new(),
        }
    }
}

fn parse_mrpack(index: &Value) -> Result<ModpackPlan, ApiErr> {
    let dependencies = index.get("dependencies").ok_or_else(|| {
        err(
            StatusCode::BAD_GATEWAY,
            "O modpack não possui a lista de dependências.",
        )
    })?;
    let minecraft = dependencies
        .get("minecraft")
        .and_then(Value::as_str)
        .ok_or_else(|| {
            err(
                StatusCode::BAD_GATEWAY,
                "O modpack não informa a versão do Minecraft.",
            )
        })?;
    let mut loader = "vanilla".to_string();
    let mut loader_version = None;
    for (key, name) in [
        ("fabric-loader", "fabric"),
        ("quilt-loader", "quilt"),
        ("forge", "forge"),
        ("neoforge", "neoforge"),
    ] {
        if let Some(version) = dependencies.get(key).and_then(Value::as_str) {
            loader = name.into();
            loader_version = Some(version.to_string());
            break;
        }
    }
    let mut plan = ModpackPlan::empty(minecraft.to_string(), loader, loader_version);
    for file in index
        .get("files")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default()
    {
        if file
            .pointer("/env/server")
            .and_then(Value::as_str)
            .is_some_and(|env| env == "unsupported")
        {
            continue;
        }
        let path = file["path"].as_str().ok_or_else(|| {
            err(
                StatusCode::BAD_GATEWAY,
                "O modpack contém um arquivo sem caminho.",
            )
        })?;
        if safe_pack_path(Path::new("."), path).is_none() {
            continue;
        }
        let url = file["downloads"]
            .as_array()
            .and_then(|downloads| downloads.first())
            .and_then(Value::as_str)
            .ok_or_else(|| {
                err(
                    StatusCode::BAD_GATEWAY,
                    format!("O arquivo {path} não possui download."),
                )
            })?;
        plan.mrpack_files.push((path.to_string(), url.to_string()));
    }
    Ok(plan)
}

fn parse_curseforge_manifest(manifest: &Value) -> Result<ModpackPlan, ApiErr> {
    let minecraft = manifest
        .pointer("/minecraft/version")
        .and_then(Value::as_str)
        .ok_or_else(|| {
            err(
                StatusCode::BAD_GATEWAY,
                "O modpack não informa a versão do Minecraft.",
            )
        })?;
    let loaders = manifest
        .pointer("/minecraft/modLoaders")
        .and_then(Value::as_array)
        .ok_or_else(|| {
            err(
                StatusCode::BAD_GATEWAY,
                "O modpack não informa o modloader.",
            )
        })?;
    let loader_id = loaders
        .iter()
        .find(|loader| loader["primary"].as_bool().unwrap_or(false))
        .or_else(|| loaders.first())
        .and_then(|loader| loader["id"].as_str())
        .ok_or_else(|| {
            err(
                StatusCode::BAD_GATEWAY,
                "O modpack não informa o modloader.",
            )
        })?;
    let (loader, loader_version) = split_loader_id(loader_id).ok_or_else(|| {
        err(
            StatusCode::BAD_GATEWAY,
            format!("Modloader desconhecido: {loader_id}"),
        )
    })?;
    let mut plan = ModpackPlan::empty(minecraft.to_string(), loader, Some(loader_version));
    for file in manifest
        .get("files")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default()
    {
        let project_id = file
            .get("projectID")
            .and_then(value_id)
            .ok_or_else(|| err(StatusCode::BAD_GATEWAY, "Mod sem projectID."))?;
        let file_id = file
            .get("fileID")
            .and_then(value_id)
            .ok_or_else(|| err(StatusCode::BAD_GATEWAY, "Mod sem fileID."))?;
        plan.curseforge_files.push((project_id, file_id));
    }
    Ok(plan)
}

async fn read_zip_json(path: &Path, entry: &str) -> Result<Option<Value>, ApiErr> {
    let path = path.to_path_buf();
    let entry = entry.to_string();
    let bytes = tokio::task::spawn_blocking(move || -> Result<Option<Vec<u8>>, String> {
        let file = fs::File::open(&path).map_err(|e| e.to_string())?;
        let mut archive = ZipArchive::new(file).map_err(|e| e.to_string())?;
        let mut entry = match archive.by_name(&entry) {
            Ok(entry) => entry,
            Err(zip::result::ZipError::FileNotFound) => {
                return Ok(None);
            }
            Err(e) => {
                return Err(e.to_string());
            }
        };
        let mut bytes = Vec::new();
        entry.read_to_end(&mut bytes).map_err(|e| e.to_string())?;
        Ok(Some(bytes))
    })
    .await
    .map_err(|e| {
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Falha ao ler o pacote: {e}"),
        )
    })?
    .map_err(|e| err(StatusCode::BAD_GATEWAY, format!("Pacote inválido: {e}")))?;
    match bytes {
        Some(bytes) => serde_json::from_slice(&bytes).map(Some).map_err(|e| {
            err(
                StatusCode::BAD_GATEWAY,
                format!("JSON do pacote inválido: {e}"),
            )
        }),
        None => Ok(None),
    }
}

fn extract_zip_blocking(
    zip_path: PathBuf,
    destination: PathBuf,
    prefixes: Vec<String>,
) -> Result<usize, String> {
    let file = fs::File::open(&zip_path).map_err(|e| e.to_string())?;
    let mut archive = ZipArchive::new(file).map_err(|e| e.to_string())?;
    let mut extracted = 0;
    for index in 0..archive.len() {
        let mut entry = match archive.by_index(index) {
            Ok(entry) => entry,
            Err(_) => {
                continue;
            }
        };
        if entry.is_dir() {
            continue;
        }
        let name = entry.name().to_string();
        let relative = if prefixes.is_empty() {
            Some(name.as_str())
        } else {
            prefixes.iter().find_map(|prefix| name.strip_prefix(prefix))
        };
        let Some(relative) = relative.map(|value| value.trim_start_matches('/')) else {
            continue;
        };
        if relative.is_empty()
            || relative.starts_with("backups/")
            || relative.starts_with(".shadowpainel")
        {
            continue;
        }
        let Some(path) = safe_pack_path(&destination, relative) else {
            continue;
        };
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let mut output = fs::File::create(&path).map_err(|e| e.to_string())?;
        std::io::copy(&mut entry, &mut output).map_err(|e| e.to_string())?;
        extracted += 1;
    }
    Ok(extracted)
}

async fn extract_zip(
    zip_path: &Path,
    destination: &Path,
    prefixes: Vec<String>,
) -> Result<usize, ApiErr> {
    let zip_path = zip_path.to_path_buf();
    let destination = destination.to_path_buf();
    tokio::task::spawn_blocking(move || extract_zip_blocking(zip_path, destination, prefixes))
        .await
        .map_err(|e| {
            err(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Falha ao extrair o pacote: {e}"),
            )
        })?
        .map_err(|e| {
            err(
                StatusCode::BAD_GATEWAY,
                format!("Falha ao extrair o pacote: {e}"),
            )
        })
}

fn merge_tree_blocking(source: &Path, destination: &Path) -> Result<(), String> {
    fs::create_dir_all(destination).map_err(|e| e.to_string())?;
    for entry in fs::read_dir(source).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let from = entry.path();
        let to = destination.join(entry.file_name());
        if entry.file_type().map_err(|e| e.to_string())?.is_dir() {
            merge_tree_blocking(&from, &to)?;
            continue;
        }
        if to.exists() {
            if to.is_dir() {
                fs::remove_dir_all(&to).map_err(|e| e.to_string())?;
            } else {
                fs::remove_file(&to).map_err(|e| e.to_string())?;
            }
        }
        if fs::rename(&from, &to).is_err() {
            fs::copy(&from, &to).map_err(|e| e.to_string())?;
            let _ = fs::remove_file(&from);
        }
    }
    Ok(())
}

async fn merge_tree(source: &Path, destination: &Path) -> Result<(), ApiErr> {
    let source = source.to_path_buf();
    let destination = destination.to_path_buf();
    tokio::task::spawn_blocking(move || merge_tree_blocking(&source, &destination))
        .await
        .map_err(|e| {
            err(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Falha ao mover arquivos do modpack: {e}"),
            )
        })?
        .map_err(|e| {
            err(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Falha ao mover arquivos do modpack: {e}"),
            )
        })
}

async fn install_log(app: &AppState, text: impl Into<String>) {
    let mut i = app.0.lock().await;
    i.push(text, "info");
}

fn api_error_text(error: ApiErr) -> String {
    let (_, Json(value)) = error;
    value
        .get("error")
        .and_then(Value::as_str)
        .unwrap_or("erro desconhecido")
        .to_string()
}

async fn download_modrinth_files(
    client: &reqwest::Client,
    destination: &Path,
    files: Vec<(String, String)>,
) -> Result<usize, ApiErr> {
    if files.is_empty() {
        return Ok(0);
    }
    let semaphore = Arc::new(Semaphore::new(PACK_DOWNLOAD_CONCURRENCY));
    let mut tasks = JoinSet::new();
    let total = files.len();
    for (relative, url) in files {
        let client = client.clone();
        let destination = destination.to_path_buf();
        let semaphore = semaphore.clone();
        tasks.spawn(async move {
            let _permit = semaphore.acquire_owned().await.map_err(|_| {
                err(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "Fila de downloads interrompida.",
                )
            })?;
            let path = safe_pack_path(&destination, &relative).ok_or_else(|| {
                err(
                    StatusCode::BAD_GATEWAY,
                    format!("Caminho inválido no modpack: {relative}"),
                )
            })?;
            save_download(&client, &url, &path).await
        });
    }
    while let Some(result) = tasks.join_next().await {
        result.map_err(|e| {
            err(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Falha em um download do modpack: {e}"),
            )
        })??;
    }
    Ok(total)
}

async fn download_curseforge_files(
    cf: &CurseForge,
    client: &reqwest::Client,
    destination: &Path,
    files: Vec<(String, String)>,
) -> Result<usize, ApiErr> {
    if files.is_empty() {
        return Ok(0);
    }
    let semaphore = Arc::new(Semaphore::new(PACK_DOWNLOAD_CONCURRENCY));
    let mut tasks = JoinSet::new();
    let total = files.len();
    for (project_id, file_id) in files {
        let cf = cf.clone();
        let client = client.clone();
        let destination = destination.join("mods");
        let semaphore = semaphore.clone();
        tasks.spawn(async move {
            let _permit = semaphore.acquire_owned().await.map_err(|_| {
                err(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "Fila de downloads interrompida.",
                )
            })?;
            let meta = cf_file_metadata(&cf, &project_id, &file_id).await?;
            let filename = meta["fileName"]
                .as_str()
                .ok_or_else(|| err(StatusCode::BAD_GATEWAY, "Arquivo sem nome."))?;
            let safe = safe_filename(filename)
                .ok_or_else(|| err(StatusCode::BAD_GATEWAY, "Nome de arquivo inválido."))?;
            let url = match cf_file_download_url(&cf, &project_id, &file_id).await {
                Ok(url) => url,
                Err(error) => meta["downloadUrl"]
                    .as_str()
                    .map(str::to_owned)
                    .ok_or(error)?,
            };
            save_download(&client, &url, &destination.join(safe)).await
        });
    }
    while let Some(result) = tasks.join_next().await {
        result.map_err(|e| {
            err(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Falha em um download do modpack: {e}"),
            )
        })??;
    }
    Ok(total)
}

async fn cf_latest_modpack_file(
    cf: &CurseForge,
    project_id: &str,
    version_id: Option<&str>,
) -> Result<Value, ApiErr> {
    if let Some(version_id) = version_id.filter(|id| !id.is_empty()) {
        return cf_file_metadata(cf, project_id, version_id).await;
    }
    let data = cf
        .get(
            &format!("/mods/{project_id}/files"),
            &[("pageSize", "50".into())],
        )
        .await?;
    data["data"]
        .as_array()
        .and_then(|files| {
            files.iter().max_by(|left, right| {
                left.get("fileDate")
                    .and_then(Value::as_str)
                    .cmp(&right.get("fileDate").and_then(Value::as_str))
            })
        })
        .cloned()
        .ok_or_else(|| {
            err(
                StatusCode::NOT_FOUND,
                "O modpack não possui arquivos disponíveis.",
            )
        })
}

struct ModpackInstallRef<'a> {
    source: &'a str,
    project_id: &'a str,
    version_id: Option<&'a str>,
    curseforge_key: &'a str,
    accept_eula: bool,
}

async fn install_modpack_inner(
    app: &AppState,
    client: &reqwest::Client,
    base: &Path,
    install: ModpackInstallRef<'_>,
) -> Result<(String, String), ApiErr> {
    let ModpackInstallRef {
        source,
        project_id,
        version_id,
        curseforge_key,
        accept_eula,
    } = install;
    let staging = base.join(".shadowpainel-pack-staging");
    let pack_path = base.join(".shadowpainel-pack.zip");
    let server_pack_path = base.join(".shadowpainel-pack-server.zip");
    let _ = tokio::fs::remove_file(&pack_path).await;
    let _ = tokio::fs::remove_file(&server_pack_path).await;
    let _ = tokio::fs::remove_dir_all(&staging).await;
    tokio::fs::create_dir_all(&staging).await.map_err(|e| {
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Falha ao preparar a instalação: {e}"),
        )
    })?;

    let outcome = (async {
        let (plan, cf, pack_file) = if source == "curseforge" {
            let cf = CurseForge::new(client, curseforge_key);
            let pack_file = cf_latest_modpack_file(&cf, project_id, version_id).await?;
            let pack_file_id = pack_file
                .get("id")
                .and_then(value_id)
                .ok_or_else(|| err(StatusCode::BAD_GATEWAY, "Arquivo do modpack sem id."))?;
            install_log(app, "Baixando o modpack do CurseForge…").await;
            let pack_url = cf_file_download_url(&cf, project_id, &pack_file_id).await?;
            save_download(client, &pack_url, &pack_path).await?;
            let manifest = read_zip_json(&pack_path, "manifest.json")
                .await?
                .ok_or_else(|| {
                    err(
                        StatusCode::BAD_GATEWAY,
                        "O modpack do CurseForge não contém manifest.json.",
                    )
                })?;
            let plan = parse_curseforge_manifest(&manifest)?;
            (plan, Some(cf), Some(pack_file))
        } else {
            install_log(app, "Baixando o modpack do Modrinth…").await;
            let versions = modrinth_versions(client, project_id, "", "").await?;
            let version = if let Some(version_id) = version_id.filter(|id| !id.is_empty()) {
                versions
                    .into_iter()
                    .find(|version| version["id"].as_str() == Some(version_id))
                    .ok_or_else(|| {
                        err(StatusCode::NOT_FOUND, "Versão do modpack não encontrada.")
                    })?
            } else {
                versions.into_iter().next().ok_or_else(|| {
                    err(
                        StatusCode::NOT_FOUND,
                        "O modpack não possui versões disponíveis.",
                    )
                })?
            };
            let file = version["files"]
                .as_array()
                .and_then(|files| {
                    files
                        .iter()
                        .find(|file| file["primary"].as_bool().unwrap_or(false))
                        .or_else(|| files.first())
                })
                .ok_or_else(|| {
                    err(
                        StatusCode::NOT_FOUND,
                        "O modpack não possui arquivo para download.",
                    )
                })?;
            let url = file["url"]
                .as_str()
                .ok_or_else(|| err(StatusCode::BAD_GATEWAY, "URL do modpack ausente."))?;
            save_download(client, url, &pack_path).await?;
            let index = read_zip_json(&pack_path, "modrinth.index.json")
                .await?
                .ok_or_else(|| {
                    err(
                        StatusCode::BAD_GATEWAY,
                        "O modpack não contém modrinth.index.json.",
                    )
                })?;
            let plan = parse_mrpack(&index)?;
            (plan, None, None)
        };

        install_log(
            app,
            format!("Instalando {} {}…", plan.loader, plan.minecraft),
        )
        .await;

        let mut server_pack_used = false;
        if let (Some(cf), Some(pack_file)) = (cf.as_ref(), pack_file.as_ref()) {
            if let Some(server_pack_id) = pack_file
                .get("serverPackFileId")
                .and_then(value_id)
                .filter(|id| id != "0")
            {
                install_log(app, "Baixando o server pack oficial…").await;
                match cf_file_download_url(cf, project_id, &server_pack_id).await {
                    Ok(url) => match save_download(client, &url, &server_pack_path).await {
                        Ok(()) => {
                            match extract_zip(&server_pack_path, &staging, Vec::new()).await {
                                Ok(count) => {
                                    server_pack_used = true;
                                    install_log(
                                        app,
                                        format!("Server pack extraído ({count} arquivos)."),
                                    )
                                    .await;
                                }
                                Err(error) => {
                                    install_log(
                                        app,
                                        format!(
                                            "Server pack inválido; usando o manifest. {}",
                                            api_error_text(error)
                                        ),
                                    )
                                    .await;
                                }
                            }
                        }
                        Err(error) => {
                            install_log(
                                app,
                                format!(
                                    "Falha ao baixar o server pack; usando o manifest. {}",
                                    api_error_text(error)
                                ),
                            )
                            .await;
                        }
                    },
                    Err(error) => {
                        install_log(
                            app,
                            format!(
                                "Server pack indisponível; usando o manifest. {}",
                                api_error_text(error)
                            ),
                        )
                        .await;
                    }
                }
                let _ = tokio::fs::remove_file(&server_pack_path).await;
            }
        }

        if !server_pack_used {
            install_log(app, "Extraindo overrides do modpack…").await;
            extract_zip(&pack_path, &staging, vec!["overrides/".into()]).await?;
            extract_zip(&pack_path, &staging, vec!["server-overrides/".into()]).await?;
            if let Some(cf) = cf.as_ref() {
                install_log(
                    app,
                    format!(
                        "Baixando {} mods do CurseForge…",
                        plan.curseforge_files.len()
                    ),
                )
                .await;
                download_curseforge_files(cf, client, &staging, plan.curseforge_files).await?;
            } else {
                install_log(
                    app,
                    format!("Baixando {} arquivos do modpack…", plan.mrpack_files.len()),
                )
                .await;
                download_modrinth_files(client, &staging, plan.mrpack_files).await?;
            }
        }

        let _ = tokio::fs::remove_file(&pack_path).await;
        let java_path = ensure_java_for_version(app, &plan.minecraft).await?;
        install_loader(
            client,
            &java_path,
            base,
            &plan.minecraft,
            &plan.loader,
            plan.loader_version.as_deref(),
        )
        .await?;
        merge_tree(&staging, base).await?;
        if accept_eula {
            tokio::fs::write(base.join("eula.txt"), "eula=true\n")
                .await
                .map_err(|e| {
                    err(
                        StatusCode::INTERNAL_SERVER_ERROR,
                        format!("Falha ao aceitar o EULA: {e}"),
                    )
                })?;
        }
        if detect_launch(base).is_none() {
            return Err(err(
                StatusCode::BAD_GATEWAY,
                "A instalação terminou sem gerar um servidor inicializável.",
            ));
        }
        Ok((plan.minecraft, plan.loader))
    })
    .await;

    let _ = tokio::fs::remove_file(&pack_path).await;
    let _ = tokio::fs::remove_file(&server_pack_path).await;
    let _ = tokio::fs::remove_dir_all(&staging).await;
    outcome
}

#[derive(Deserialize)]
struct ModpackInstallRequest {
    #[serde(default)]
    source: Option<String>,
    project_id: String,
    version_id: Option<String>,
    server_name: String,
    server_dir: String,
    memory_limit_gb: u64,
    #[serde(default)]
    accept_eula: bool,
}

async fn install_modpack(
    State(app): State<AppState>,
    Json(req): Json<ModpackInstallRequest>,
) -> ApiResult {
    let source = content_source(req.source.as_deref())?;
    if !valid_project_id(&req.project_id) {
        return Err(err(StatusCode::BAD_REQUEST, "Projeto inválido."));
    }
    if req.server_name.trim().is_empty() || req.server_dir.trim().is_empty() {
        return Err(err(
            StatusCode::BAD_REQUEST,
            "Nome e pasta do servidor são obrigatórios.",
        ));
    }
    if !(1..=64).contains(&req.memory_limit_gb) {
        return Err(err(
            StatusCode::BAD_REQUEST,
            "Memória deve ficar entre 1 e 64 GB.",
        ));
    }
    let base = expand(&req.server_dir);
    tokio::fs::create_dir_all(&base).await.map_err(|e| {
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Falha ao criar a pasta do servidor: {e}"),
        )
    })?;
    if detect_launch(&base).is_some() || base.join("server.properties").is_file() {
        return Err(err(
            StatusCode::CONFLICT,
            "Esta pasta já possui uma instalação de servidor.",
        ));
    }
    let curseforge_key = {
        let mut i = app.0.lock().await;
        if i.status != Status::Offline || i.installing {
            return Err(err(
                StatusCode::CONFLICT,
                "Pare o servidor e aguarde instalações antes de criar outro.",
            ));
        }
        i.installing = true;
        i.cfg.curseforge_api_key.clone()
    };

    let client = reqwest::Client::new();
    let result = install_modpack_inner(
        &app,
        &client,
        &base,
        ModpackInstallRef {
            source,
            project_id: &req.project_id,
            version_id: req.version_id.as_deref(),
            curseforge_key: &curseforge_key,
            accept_eula: req.accept_eula,
        },
    )
    .await;

    let mut i = app.0.lock().await;
    i.installing = false;
    match result {
        Ok((minecraft, loader)) => {
            i.cfg.server_name = req.server_name.trim().to_string();
            i.cfg.version = minecraft;
            i.cfg.loader = loader;
            i.cfg.server_dir = req.server_dir.trim().to_string();
            i.cfg.memory_limit_gb = req.memory_limit_gb;
            let server_dir = i.cfg.server_dir.clone();
            i.persist().await.map_err(|e| {
                err(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    format!("Modpack instalado, mas falhou ao salvar a configuração: {e}"),
                )
            })?;
            let eula_note = if req.accept_eula {
                "EULA aceita."
            } else {
                "Aceite o EULA para iniciar."
            };
            i.push(
                format!("Modpack instalado em {server_dir}. {eula_note}"),
                "success",
            );
            Ok(Json(view(&mut i)))
        }
        Err(error) => {
            i.push(
                "Falha ao instalar o modpack. Os detalhes estão no erro exibido.",
                "error",
            );
            Err(error)
        }
    }
}

// ───────────────────────── Backups ─────────────────────────

#[derive(Serialize)]
struct BackupItem {
    name: String,
    size: u64,
    created: String,
    #[serde(skip)]
    modified: Option<std::time::SystemTime>,
}

fn backups_dir(base: &Path) -> PathBuf {
    base.join("backups")
}

async fn backup_items(base: &Path) -> Result<Vec<BackupItem>, ApiErr> {
    let dir = backups_dir(base);
    tokio::fs::create_dir_all(&dir).await.map_err(|e| {
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Falha ao preparar a pasta de backups: {e}"),
        )
    })?;
    let mut items = Vec::new();
    let mut entries = tokio::fs::read_dir(&dir).await.map_err(|e| {
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Falha ao listar backups: {e}"),
        )
    })?;
    while let Some(entry) = entries.next_entry().await.map_err(|e| {
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Falha ao ler backups: {e}"),
        )
    })? {
        let metadata = match entry.metadata().await {
            Ok(metadata) if metadata.is_file() => metadata,
            _ => {
                continue;
            }
        };
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.ends_with(".zip") {
            continue;
        }
        let modified = metadata.modified().ok();
        let created = modified
            .map(|time| {
                let datetime: DateTime<Local> = time.into();
                datetime.format("%d/%m/%Y %H:%M").to_string()
            })
            .unwrap_or_default();
        items.push(BackupItem {
            name,
            size: metadata.len(),
            created,
            modified,
        });
    }
    items.sort_by_key(|item| std::cmp::Reverse(item.modified));
    Ok(items)
}

async fn list_backups(State(app): State<AppState>) -> Result<Json<Value>, ApiErr> {
    let base = {
        let i = app.0.lock().await;
        expand(&i.cfg.server_dir)
    };
    Ok(Json(json!({"items": backup_items(&base).await?})))
}

fn create_backup_blocking(base: &Path, destination: &Path) -> Result<u64, String> {
    let file = fs::File::create(destination).map_err(|e| e.to_string())?;
    let mut zip = ZipWriter::new(file);
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);

    fn add_path(
        zip: &mut ZipWriter<fs::File>,
        path: &Path,
        relative: &Path,
        options: SimpleFileOptions,
        top_level: bool,
    ) -> Result<(), String> {
        let metadata = fs::symlink_metadata(path).map_err(|e| e.to_string())?;
        if metadata.file_type().is_symlink() {
            return Ok(());
        }
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        if top_level {
            let skip = matches!(
                name.as_str(),
                "backups" | "logs" | "cache" | "libraries" | "versions" | "crash-reports"
            ) || name.starts_with(".shadowpainel")
                || name.ends_with(".jar")
                || name.ends_with(".log")
                || name.ends_with(".log.gz");
            if skip {
                return Ok(());
            }
        }
        if metadata.is_dir() {
            if let Ok(entries) = fs::read_dir(path) {
                for entry in entries.flatten() {
                    add_path(
                        zip,
                        &entry.path(),
                        &relative.join(entry.file_name()),
                        options,
                        false,
                    )?;
                }
            }
            return Ok(());
        }
        if !metadata.is_file() {
            return Ok(());
        }
        let entry_name = relative.to_string_lossy().replace('\\', "/");
        zip.start_file(entry_name, options)
            .map_err(|e| e.to_string())?;
        let mut source = fs::File::open(path).map_err(|e| e.to_string())?;
        std::io::copy(&mut source, zip).map_err(|e| e.to_string())?;
        Ok(())
    }

    for entry in fs::read_dir(base).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        add_path(
            &mut zip,
            &entry.path(),
            Path::new(&entry.file_name()),
            options,
            true,
        )?;
    }
    zip.finish().map_err(|e| e.to_string())?;
    fs::metadata(destination)
        .map(|metadata| metadata.len())
        .map_err(|e| e.to_string())
}

async fn write_backup_file(base: &Path, destination: &Path) -> Result<u64, ApiErr> {
    let base_copy = base.to_path_buf();
    let destination_copy = destination.to_path_buf();
    tokio::task::spawn_blocking(move || create_backup_blocking(&base_copy, &destination_copy))
        .await
        .map_err(|e| {
            err(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Falha ao criar o backup: {e}"),
            )
        })?
        .map_err(|e| {
            err(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Falha ao criar o backup: {e}"),
            )
        })
}

async fn automatic_backup(app: &AppState, reason: &str) -> Result<Option<String>, ApiErr> {
    let (enabled, base, status, installing) = {
        let i = app.0.lock().await;
        (
            i.cfg.auto_backup,
            expand(&i.cfg.server_dir),
            i.status,
            i.installing,
        )
    };
    if !enabled || detect_launch(&base).is_none() {
        return Ok(None);
    }
    if status != Status::Offline || installing {
        return Err(err(
            StatusCode::CONFLICT,
            "Pare o servidor para criar o backup automático antes de instalar.",
        ));
    }
    let dir = backups_dir(&base);
    tokio::fs::create_dir_all(&dir).await.map_err(|e| {
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Falha ao preparar a pasta de backups: {e}"),
        )
    })?;
    if let Ok(mut entries) = tokio::fs::read_dir(&dir).await {
        while let Ok(Some(entry)) = entries.next_entry().await {
            let name = entry.file_name().to_string_lossy().into_owned();
            if !name.starts_with("automatico-") || !name.ends_with(".zip") {
                continue;
            }
            if let Ok(metadata) = entry.metadata().await {
                if metadata
                    .modified()
                    .ok()
                    .and_then(|time| SystemTime::now().duration_since(time).ok())
                    .is_some_and(|age| age < Duration::from_secs(600))
                {
                    return Ok(None);
                }
            }
        }
    }
    let name = format!(
        "automatico-{}-{}.zip",
        safe_filename(reason).unwrap_or("antes-de-instalar"),
        Local::now().format("%Y%m%d-%H%M%S")
    );
    let destination = dir.join(&name);
    write_backup_file(&base, &destination).await?;
    app.0.lock().await.push(
        format!("Backup automático criado antes de instalar: {name}"),
        "success",
    );
    Ok(Some(name))
}

#[derive(Deserialize)]
struct BackupCreateRequest {
    name: Option<String>,
}

async fn create_backup(
    State(app): State<AppState>,
    Json(req): Json<BackupCreateRequest>,
) -> Result<Json<Value>, ApiErr> {
    let base = {
        let i = app.0.lock().await;
        if i.status != Status::Offline || i.installing {
            return Err(err(
                StatusCode::CONFLICT,
                "Pare o servidor e aguarde instalações para criar um backup.",
            ));
        }
        expand(&i.cfg.server_dir)
    };
    let requested = req.name.as_deref().unwrap_or("").trim();
    let name = if requested.is_empty() {
        format!("backup-{}.zip", Local::now().format("%Y%m%d-%H%M%S"))
    } else {
        let name = if requested.ends_with(".zip") {
            requested.to_string()
        } else {
            format!("{requested}.zip")
        };
        safe_filename(&name)
            .ok_or_else(|| err(StatusCode::BAD_REQUEST, "Nome de backup inválido."))?
            .to_string()
    };
    let dir = backups_dir(&base);
    tokio::fs::create_dir_all(&dir).await.map_err(|e| {
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Falha ao preparar a pasta de backups: {e}"),
        )
    })?;
    let destination = dir.join(&name);
    if destination.exists() {
        return Err(err(
            StatusCode::CONFLICT,
            "Já existe um backup com esse nome.",
        ));
    }
    let base_copy = base.clone();
    let destination_copy = destination.clone();
    let size =
        tokio::task::spawn_blocking(move || create_backup_blocking(&base_copy, &destination_copy))
            .await
            .map_err(|e| {
                err(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    format!("Falha ao criar o backup: {e}"),
                )
            })?
            .map_err(|e| {
                err(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    format!("Falha ao criar o backup: {e}"),
                )
            })?;
    let mut i = app.0.lock().await;
    i.push(format!("Backup criado: {name}"), "success");
    drop(i);
    Ok(Json(json!({
        "ok": true,
        "name": name,
        "size": size,
        "items": backup_items(&base).await?,
    })))
}

#[derive(Deserialize)]
struct BackupDeleteRequest {
    name: String,
}

async fn delete_backup(
    State(app): State<AppState>,
    Json(req): Json<BackupDeleteRequest>,
) -> Result<Json<Value>, ApiErr> {
    let base = {
        let i = app.0.lock().await;
        expand(&i.cfg.server_dir)
    };
    let name = safe_filename(req.name.trim())
        .filter(|name| name.ends_with(".zip"))
        .ok_or_else(|| err(StatusCode::BAD_REQUEST, "Backup inválido."))?;
    let path = backups_dir(&base).join(name);
    if !path.is_file() {
        return Err(err(StatusCode::NOT_FOUND, "Backup não encontrado."));
    }
    let token = new_trash_token();
    let trash = trash_root(&base).join("backups").join(&token);
    tokio::fs::create_dir_all(&trash).await.map_err(|e| {
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Falha ao preparar a lixeira: {e}"),
        )
    })?;
    tokio::fs::rename(&path, trash.join(name))
        .await
        .map_err(|e| {
            err(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Falha ao excluir o backup: {e}"),
            )
        })?;
    Ok(Json(json!({"ok": true, "undo_token": token})))
}

#[derive(Deserialize)]
struct TrashRestoreRequest {
    token: String,
}

async fn restore_trash(
    State(app): State<AppState>,
    Json(req): Json<TrashRestoreRequest>,
) -> Result<Json<Value>, ApiErr> {
    if !valid_trash_token(req.token.trim()) {
        return Err(err(StatusCode::BAD_REQUEST, "Ação inválida."));
    }
    let (base, status) = {
        let i = app.0.lock().await;
        (expand(&i.cfg.server_dir), i.status)
    };
    if status != Status::Offline {
        return Err(err(
            StatusCode::CONFLICT,
            "Pare o servidor antes de desfazer uma ação.",
        ));
    }
    let token = req.token.trim();
    let backup_trash = trash_root(&base).join("backups").join(token);
    if backup_trash.is_dir() {
        let mut entries = tokio::fs::read_dir(&backup_trash).await.map_err(|e| {
            err(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Falha ao abrir a lixeira: {e}"),
            )
        })?;
        let mut restored = Vec::new();
        while let Some(entry) = entries.next_entry().await.map_err(|e| {
            err(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Falha ao abrir a lixeira: {e}"),
            )
        })? {
            let name = entry.file_name();
            let destination = backups_dir(&base).join(&name);
            if destination.exists() {
                return Err(err(
                    StatusCode::CONFLICT,
                    "Já existe um arquivo com esse nome. Renomeie-o antes de desfazer.",
                ));
            }
            tokio::fs::rename(entry.path(), destination)
                .await
                .map_err(|e| {
                    err(
                        StatusCode::INTERNAL_SERVER_ERROR,
                        format!("Falha ao restaurar o backup: {e}"),
                    )
                })?;
            restored.push(name.to_string_lossy().into_owned());
        }
        let _ = tokio::fs::remove_dir_all(&backup_trash).await;
        app.0
            .lock()
            .await
            .push("Backup restaurado da lixeira.", "success");
        return Ok(Json(json!({"ok": true, "restored": restored})));
    }

    let content_trash = trash_root(&base).join("content").join(token);
    if !content_trash.is_dir() {
        return Err(err(
            StatusCode::NOT_FOUND,
            "Esta ação já foi desfeita ou expirou.",
        ));
    }
    let removed_path = content_trash.join("removed.json");
    let removed: Vec<InstalledContent> = tokio::fs::read(&removed_path)
        .await
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    let mut kinds = tokio::fs::read_dir(&content_trash).await.map_err(|e| {
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Falha ao abrir a lixeira: {e}"),
        )
    })?;
    let mut restored = Vec::new();
    while let Some(kind_entry) = kinds.next_entry().await.map_err(|e| {
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Falha ao abrir a lixeira: {e}"),
        )
    })? {
        if !kind_entry
            .file_type()
            .await
            .map(|t| t.is_dir())
            .unwrap_or(false)
        {
            continue;
        }
        let kind = kind_entry.file_name().to_string_lossy().into_owned();
        let Some(destination_dir) = content_dir(&base, &kind) else {
            continue;
        };
        tokio::fs::create_dir_all(&destination_dir)
            .await
            .map_err(|e| {
                err(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    format!("Falha ao restaurar conteúdo: {e}"),
                )
            })?;
        let mut files = tokio::fs::read_dir(kind_entry.path()).await.map_err(|e| {
            err(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Falha ao abrir a lixeira: {e}"),
            )
        })?;
        while let Some(file) = files.next_entry().await.map_err(|e| {
            err(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Falha ao abrir a lixeira: {e}"),
            )
        })? {
            let name = file.file_name();
            let destination = destination_dir.join(&name);
            if destination.exists() {
                return Err(err(
                    StatusCode::CONFLICT,
                    format!(
                        "O arquivo {} já existe. Remova-o antes de desfazer.",
                        name.to_string_lossy()
                    ),
                ));
            }
            tokio::fs::rename(file.path(), destination)
                .await
                .map_err(|e| {
                    err(
                        StatusCode::INTERNAL_SERVER_ERROR,
                        format!("Falha ao restaurar conteúdo: {e}"),
                    )
                })?;
            restored.push(name.to_string_lossy().into_owned());
        }
    }
    let mut installed = read_installed_content(&base).await;
    for record in removed {
        if !installed
            .iter()
            .any(|item| item.kind == record.kind && item.filename == record.filename)
        {
            installed.push(record);
        }
    }
    write_installed_content(&base, &installed).await?;
    let _ = tokio::fs::remove_dir_all(&content_trash).await;
    app.0
        .lock()
        .await
        .push("Conteúdo restaurado da lixeira.", "success");
    Ok(Json(json!({"ok": true, "restored": restored})))
}

#[derive(Deserialize)]
struct BackupRestoreRequest {
    name: String,
}

async fn restore_backup(
    State(app): State<AppState>,
    Json(req): Json<BackupRestoreRequest>,
) -> Result<Json<Value>, ApiErr> {
    let (base, auto_backup, status, installing) = {
        let i = app.0.lock().await;
        (
            expand(&i.cfg.server_dir),
            i.cfg.auto_backup,
            i.status,
            i.installing,
        )
    };
    if status != Status::Offline || installing {
        return Err(err(
            StatusCode::CONFLICT,
            "Pare o servidor e aguarde instalações antes de restaurar um backup.",
        ));
    }
    let name = safe_filename(req.name.trim())
        .filter(|name| name.ends_with(".zip"))
        .ok_or_else(|| err(StatusCode::BAD_REQUEST, "Backup inválido."))?;
    let path = backups_dir(&base).join(name);
    if !path.is_file() {
        return Err(err(StatusCode::NOT_FOUND, "Backup não encontrado."));
    }
    if auto_backup {
        let safety = format!(
            "antes-de-restaurar-{}.zip",
            Local::now().format("%Y%m%d-%H%M%S")
        );
        write_backup_file(&base, &backups_dir(&base).join(&safety)).await?;
        app.0
            .lock()
            .await
            .push(format!("Backup de segurança criado: {safety}"), "info");
    }
    extract_zip(&path, &base, vec![]).await?;
    app.0
        .lock()
        .await
        .push(format!("Backup restaurado: {name}"), "success");
    Ok(Json(json!({
        "ok": true,
        "message": "Backup restaurado. Inicie o servidor para conferir.",
        "items": backup_items(&base).await?,
    })))
}

#[derive(Deserialize)]
struct AutoBackupRequest {
    enabled: bool,
}

async fn set_auto_backup(
    State(app): State<AppState>,
    Json(req): Json<AutoBackupRequest>,
) -> ApiResult {
    let mut i = app.0.lock().await;
    i.cfg.auto_backup = req.enabled;
    i.persist().await.map_err(|e| {
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Falha ao salvar configuração: {e}"),
        )
    })?;
    i.push(
        if req.enabled {
            "Backups automáticos ativados antes de instalar conteúdo."
        } else {
            "Backups automáticos desativados."
        },
        "info",
    );
    Ok(Json(view(&mut i)))
}

#[derive(Deserialize)]
struct BackupNameQuery {
    name: String,
}

async fn download_backup(
    State(app): State<AppState>,
    axum::extract::Query(query): axum::extract::Query<BackupNameQuery>,
) -> Result<Response, ApiErr> {
    let base = {
        let i = app.0.lock().await;
        expand(&i.cfg.server_dir)
    };
    let name = safe_filename(query.name.trim())
        .filter(|name| name.ends_with(".zip"))
        .ok_or_else(|| err(StatusCode::BAD_REQUEST, "Backup inválido."))?;
    let path = backups_dir(&base).join(name);
    let bytes = tokio::fs::read(&path)
        .await
        .map_err(|e| err(StatusCode::NOT_FOUND, format!("Backup não encontrado: {e}")))?;
    Response::builder()
        .header(header::CONTENT_TYPE, "application/zip")
        .header(
            header::CONTENT_DISPOSITION,
            format!("attachment; filename=\"{name}\""),
        )
        .body(Body::from(bytes))
        .map_err(|e| {
            err(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Falha ao preparar o backup: {e}"),
            )
        })
}

// ───────────────────────── Infra ─────────────────────────

async fn host_guard(req: Request, next: Next) -> Response {
    let ok = req
        .headers()
        .get(header::HOST)
        .and_then(|h| h.to_str().ok())
        .map(|h| {
            let host = if h.starts_with('[') {
                h.split(']')
                    .next()
                    .map(|s| format!("{s}]"))
                    .unwrap_or_default()
            } else {
                h.split(':').next().unwrap_or("").to_string()
            };
            matches!(host.as_str(), "localhost" | "127.0.0.1" | "[::1]")
        })
        .unwrap_or(false);
    if ok {
        next.run(req).await
    } else {
        (StatusCode::FORBIDDEN, "Host inválido").into_response()
    }
}

fn frontend_dir() -> PathBuf {
    if let Ok(p) = std::env::var("SHADOWPAINEL_FRONTEND_DIR") {
        return p.into();
    }
    let mut c: Vec<PathBuf> = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(d) = exe.parent() {
            c.push(d.join("../frontend/dist"));
            c.push(d.join("../../frontend/dist"));
            c.push(d.join("../../../frontend/dist"));
        }
    }
    c.extend(
        [
            "../frontend/dist",
            "frontend/dist",
            "/usr/share/shadowpainel/frontend",
            "/usr/local/share/shadowpainel/frontend",
        ]
        .map(PathBuf::from),
    );
    c.into_iter()
        .find(|p| p.join("index.html").is_file())
        .unwrap_or_else(|| PathBuf::from("../frontend/dist"))
}

async fn shutdown_server(app: &AppState) {
    {
        let mut i = app.0.lock().await;
        if i.status != Status::Online {
            return;
        }
        i.status = Status::Stopping;
        let _ = send_line(&mut i, "stop").await;
    }
    for _ in 0..20 {
        tokio::time::sleep(Duration::from_millis(500)).await;
        if app.0.lock().await.status == Status::Offline {
            return;
        }
    }
    let sender = {
        let mut i = app.0.lock().await;
        if i.status == Status::Stopping {
            let sender = i.kill_tx.take();
            if sender.is_some() {
                i.push("Encerrando o servidor à força.", "warning");
            }
            sender
        } else {
            None
        }
    };
    if let Some(sender) = sender {
        let _ = sender.send(());
    }
    for _ in 0..20 {
        tokio::time::sleep(Duration::from_millis(250)).await;
        if app.0.lock().await.status == Status::Offline {
            return;
        }
    }
}

async fn shutdown(State(app): State<AppState>) -> Json<Value> {
    let state = app.clone();
    tokio::spawn(async move {
        shutdown_server(&state).await;
        tokio::time::sleep(Duration::from_millis(400)).await;
        std::process::exit(0);
    });
    Json(json!({"ok": true}))
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let cfg_path = config_path();
    let mut cfg = load_config(&cfg_path).await;

    let loaded = load_e4all(&cfg.e4all.minecraft_dir);
    cfg.e4all = loaded;

    let current_dir = expand(&cfg.server_dir);
    if detect_launch(&current_dir).is_some() {
        cfg.loader = infer_loader(&current_dir);
        if let Some(version) = infer_minecraft_version(&current_dir) {
            cfg.version = version;
        }
    }

    let profiles = load_profiles(&cfg_path, &cfg).await;
    let java_major = detect_java_major(&cfg.java_path).await;
    let java_detected = java_major.is_some();
    let app_state = AppState(Arc::new(Mutex::new(Inner::new(
        cfg,
        profiles,
        cfg_path,
        java_detected,
        java_major,
    ))));

    let configured_addr = std::env::var("SHADOWPAINEL_ADDR").ok();
    let requested: SocketAddr = configured_addr
        .as_deref()
        .unwrap_or("127.0.0.1:4173")
        .parse()?;
    let listener = if configured_addr.is_some() {
        tokio::net::TcpListener::bind(requested).await?
    } else {
        let mut selected = None;
        for port in requested.port()..=requested.port().saturating_add(20) {
            if let Ok(l) =
                tokio::net::TcpListener::bind(SocketAddr::new(requested.ip(), port)).await
            {
                selected = Some(l);
                break;
            }
        }
        selected.ok_or_else(|| std::io::Error::other("nenhuma porta disponível"))?
    };
    let addr = listener.local_addr()?;

    let api = Router::new()
        .route("/api/health", get(health))
        .route("/api/state", get(state))
        .route("/api/servers", get(servers))
        .route("/api/servers/switch", post(switch_server))
        .route("/api/servers/start", post(start_parallel))
        .route("/api/servers/stop", post(stop_parallel))
        .route("/api/server/start", post(start))
        .route("/api/server/stop", post(stop))
        .route("/api/server/open-bat", post(open_server_batch))
        .route("/api/server/files", get(server_files))
        .route("/api/server/file/read", post(read_server_file))
        .route("/api/server/file/write", post(write_server_file))
        .route("/api/server/delete", post(delete_server))
        .route("/api/server/download", post(download_server))
        .route("/api/server/eula", post(accept_eula))
        .route(
            "/api/server/properties",
            get(get_server_properties).post(save_server_properties),
        )
        .route("/api/worlds", get(list_worlds))
        .route("/api/worlds/activate", post(activate_world))
        .route("/api/worlds/create", post(create_world))
        .route("/api/worlds/duplicate", post(duplicate_world))
        .route("/api/worlds/rename", post(rename_world))
        .route("/api/worlds/delete", post(delete_world))
        .route("/api/worlds/open-folder", post(open_world_folder))
        .route("/api/worlds/restore", post(restore_world))
        .route("/api/worlds/clean-trash", post(clean_world_trash))
        .route("/api/worlds/backup", post(backup_world))
        .route(
            "/api/worlds/import",
            post(import_world).layer(DefaultBodyLimit::max(2 * 1024 * 1024 * 1024usize)),
        )
        .route("/api/worlds/scan", get(list_worlds_from_trash))
        .route("/api/server/icon", post(save_server_icon))
        .route("/api/server/open-folder", post(open_server_folder))
        .route("/api/server/open-content-folder", post(open_content_folder))
        .route("/api/server/export", post(export_server))
        .route("/api/server/open-export-folder", post(open_export_folder))
        .route("/api/server/import-export", post(import_server_export))
        .route("/api/server/next-port", post(next_port))
        .route("/api/java/ensure", post(java_ensure))
        .route("/api/network/diagnose", get(network_diagnose))
        .route("/api/minecraft/versions", get(minecraft_versions))
        .route("/api/terraria/versions", get(terraria_versions_endpoint))
        .route("/api/terraria/steam", get(terraria_steam))
        .route(
            "/api/terraria/workshop/search",
            post(terraria_workshop_search),
        )
        .route(
            "/api/terraria/workshop/install",
            post(terraria_workshop_install),
        )
        .route("/api/server/types", get(server_types))
        .route("/api/terraria/scan", get(terraria_scan))
        .route(
            "/api/terraria/world-config",
            get(get_terraria_world_config).post(save_terraria_world_config),
        )
        .route("/api/terraria/worlds", get(terraria_worlds))
        .route("/api/server/create", post(create_server))
        .route(
            "/api/server/import-jar",
            post(import_server_jar).layer(DefaultBodyLimit::max(MAX_SERVER_JAR_BYTES)),
        )
        .route("/api/content", get(list_content))
        .route(
            "/api/content/upload",
            post(upload_content).layer(DefaultBodyLimit::max(512 * 1024 * 1024)),
        )
        .route("/api/content/delete", post(delete_content))
        .route("/api/content/search", post(search_content))
        .route("/api/content/versions", get(get_content_versions))
        .route("/api/content/install", post(install_content))
        .route("/api/content/updates", get(content_updates))
        .route("/api/content/update", post(install_content_updates))
        .route("/api/shadowtunnel/status", get(shadowtunnel_status))
        .route("/api/shadowtunnel/create", post(shadowtunnel_create))
        .route("/api/shadowtunnel/connect", post(shadowtunnel_connect))
        .route("/api/playit/status", get(playit_status))
        .route("/api/playit/start", post(playit_start))
        .route("/api/playit/stop", post(playit_stop))
        .route(
            "/api/shadowtunnel/disconnect",
            post(shadowtunnel_disconnect),
        )
        .route("/api/curseforge/status", get(curseforge_status))
        .route("/api/curseforge/config", post(save_curseforge_config))
        .route("/api/modpacks/search", post(search_modpacks))
        .route("/api/modpacks/versions", get(modpack_versions))
        .route("/api/modpacks/install", post(install_modpack))
        .route("/api/backups", get(list_backups))
        .route("/api/backups/create", post(create_backup))
        .route("/api/backups/delete", post(delete_backup))
        .route("/api/backups/download", get(download_backup))
        .route("/api/backups/restore", post(restore_backup))
        .route("/api/backups/auto", post(set_auto_backup))
        .route("/api/trash/restore", post(restore_trash))
        .route("/api/whitelist", get(get_whitelist))
        .route("/api/whitelist/add", post(add_whitelist))
        .route("/api/whitelist/remove", post(remove_whitelist))
        .route("/api/whitelist/toggle", post(toggle_whitelist))
        .route("/api/update/check", get(check_update))
        .route("/api/update/install", post(install_update))
        .route("/api/update/rollback", post(rollback_update))
        .route("/api/shutdown", post(shutdown))
        .route("/api/config", post(save_config))
        .route("/api/e4all/config", post(save_e4all))
        .route("/api/e4all/status", post(e4all_status))
        .route("/api/e4all/load", post(e4all_load))
        .route("/api/e4all/link", post(e4all_link))
        .route("/api/e4all/scan", get(e4all_scan))
        .route("/api/command", post(command))
        .with_state(app_state.clone());

    let mut app =
        api.fallback_service(ServeDir::new(frontend_dir()).append_index_html_on_directories(true));
    if addr.ip().is_loopback() {
        app = app.layer(middleware::from_fn(host_guard));
    }

    let advertised_addr =
        std::env::var("SHADOWPAINEL_PUBLIC_ADDR").unwrap_or_else(|_| addr.to_string());
    println!("ShadowPainel disponível em http://{advertised_addr}");
    use std::io::Write;
    std::io::stdout().flush()?;
    axum::serve(listener, app)
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await?;
    shutdown_server(&app_state).await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::io::Write as _;

    use super::{
        copy_tree_blocking, create_server_export_blocking, extract_e4all_link,
        extract_server_export_blocking, infer_loader, java_major_for_version, looks_like_jar,
        new_trash_token, offline_uuid, parse_java_major, player_event,
        prepare_terraria_server_config, qr_svg, read_server_export_manifest_blocking,
        terraria_download_url, terraria_prefix, terraria_version_code, update_checksum_from_sums,
        validate_server_dir_value, validate_terraria_world_config, version_parts,
        ServerExportManifest, TerrariaWorldConfig,
    };

    #[test]
    fn rejects_placeholder_server_paths() {
        assert!(validate_server_dir_value("\\").is_err());
        assert!(validate_server_dir_value("/").is_err());
        assert!(validate_server_dir_value(".").is_err());
        assert!(validate_server_dir_value("C:\\").is_err());
    }

    #[test]
    fn accepts_specific_windows_server_paths() {
        assert!(validate_server_dir_value("C:\\Servidores\\Terraria").is_ok());
        assert!(validate_server_dir_value("\\\\host\\share\\Terraria").is_ok());
        assert!(validate_server_dir_value("~/Minecraft/MeuServidor").is_ok());
    }

    #[test]
    fn extracts_assigned_e4all_domain() {
        assert_eq!(
            extract_e4all_link("[Render thread/INFO] [e4all]: Domain assigned: abcde.e4mc.link"),
            Some("abcde.e4mc.link".into())
        );
    }

    #[test]
    fn extracts_reassigned_e4all_domain() {
        assert_eq!(
            extract_e4all_link("Domain reassigned: new.e4mc.link (was: old.e4mc.link)"),
            Some("new.e4mc.link".into())
        );
    }

    #[test]
    fn ignores_unrelated_lines() {
        assert_eq!(extract_e4all_link("Domain assigned: exemplo.com"), None);
    }

    #[test]
    fn recognizes_portuguese_and_english_player_events() {
        assert_eq!(player_event("NoteDarckBr entrou."), Some(true));
        assert_eq!(player_event("NoteDarckBr saiu."), Some(false));
        assert_eq!(player_event("NoteDarckBr joined the game"), Some(true));
        assert_eq!(player_event("NoteDarckBr left the game"), Some(false));
        assert_eq!(player_event("Aguardando na porta 7777"), None);
    }

    #[test]
    fn terraria_config_renders_creation_and_existing_world_modes() {
        let root = std::env::temp_dir().join(format!(
            "shadowpainel-terraria-config-{}",
            new_trash_token()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let world = TerrariaWorldConfig {
            name: "Novo mundo".into(),
            size: "large".into(),
            difficulty: "expert".into(),
            seed: "12345".into(),
            ..Default::default()
        };
        let config_path = prepare_terraria_server_config(&root, &world).unwrap();
        let config = std::fs::read_to_string(config_path).unwrap();
        assert!(config.contains("autocreate=3"));
        assert!(config.contains("worldname=Novo mundo"));
        assert!(config.contains("difficulty=1"));

        let worlds = root.join("Worlds");
        std::fs::write(worlds.join("ShadowPainel.wld"), b"world").unwrap();
        let config_path = prepare_terraria_server_config(&root, &world).unwrap();
        let config = std::fs::read_to_string(config_path).unwrap();
        assert!(config.contains("world="));
        assert!(!config.contains("autocreate="));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn terraria_defaults_and_validation_are_stable() {
        let defaults = TerrariaWorldConfig::default();
        assert_eq!(defaults.size, "small");
        assert_eq!(defaults.difficulty, "classic");
        let mut invalid = defaults;
        invalid.size = "gigantic".into();
        assert!(validate_terraria_world_config(&invalid).is_err());
    }

    #[test]
    fn qr_svg_contains_payload_modules() {
        let svg = qr_svg("https://abc.e4mc.link").expect("qr");
        assert!(svg.starts_with("<svg"));
        assert!(svg.contains("shape-rendering=\"crispEdges\""));
        assert!(svg.contains("<path d=\"M"));
    }

    #[test]
    fn offline_uuid_is_v3_and_deterministic() {
        let uuid = offline_uuid("Notch");
        assert_eq!(uuid, offline_uuid("Notch"));
        assert_eq!(&uuid[14..15], "3");
        assert!(matches!(&uuid[19..20], "8" | "9" | "a" | "b"));
        assert_eq!(uuid.len(), 36);
    }

    #[test]
    fn picks_java_for_minecraft_versions() {
        assert_eq!(java_major_for_version("26.1"), 25);
        assert_eq!(java_major_for_version("26.2"), 25);
        assert_eq!(java_major_for_version("26.3"), 25);
        assert_eq!(java_major_for_version("1.21.11"), 21);
        assert_eq!(java_major_for_version("1.20.5"), 21);
        assert_eq!(java_major_for_version("1.20.4"), 17);
        assert_eq!(java_major_for_version("1.16.5"), 8);
        assert_eq!(java_major_for_version("desconhecida"), 21);
    }

    #[test]
    fn accepts_only_zip_jars() {
        assert!(looks_like_jar(b"PK\x03\x04resto"));
        assert!(!looks_like_jar(b"#!/bin/sh\necho nao"));
        assert!(!looks_like_jar(b""));
    }

    #[test]
    fn detects_arclight_server_jar_instead_of_vanilla() {
        let root =
            std::env::temp_dir().join(format!("shadowpainel-arclight-test-{}", new_trash_token()));
        std::fs::create_dir_all(&root).unwrap();
        let jar_path = root.join("server.jar");
        let file = std::fs::File::create(&jar_path).unwrap();
        let mut jar = zip::ZipWriter::new(file);
        jar.start_file(
            "io/izzel/arclight/server/ArclightMain.class",
            zip::write::SimpleFileOptions::default(),
        )
        .unwrap();
        jar.write_all(b"arclight").unwrap();
        jar.finish().unwrap();

        assert_eq!(infer_loader(&root), "arclight");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn parses_java_versions() {
        assert_eq!(parse_java_major("openjdk version \"1.8.0_402\""), Some(8));
        assert_eq!(parse_java_major("openjdk version \"17.0.10\""), Some(17));
        assert_eq!(parse_java_major("openjdk version \"21.0.4\""), Some(21));
        assert_eq!(parse_java_major("sem número"), None);
    }

    #[test]
    fn compares_update_versions() {
        assert!(version_parts("0.10.0") > version_parts("0.9.9"));
        assert!(version_parts("v0.11.1") > version_parts("0.10.99"));
        assert_eq!(version_parts("0.9.2"), (0, 9, 2));
    }

    #[test]
    fn exports_and_extracts_server_package() {
        let root =
            std::env::temp_dir().join(format!("shadowpainel-export-test-{}", new_trash_token()));
        let source = root.join("source");
        std::fs::create_dir_all(source.join("world")).unwrap();
        std::fs::create_dir_all(source.join("mods")).unwrap();
        std::fs::create_dir_all(source.join("backups")).unwrap();
        std::fs::create_dir_all(source.join("logs")).unwrap();
        std::fs::write(source.join("server.jar"), b"jar").unwrap();
        std::fs::write(source.join("world/level.dat"), b"level").unwrap();
        std::fs::write(source.join("mods/example.jar"), b"mod").unwrap();
        std::fs::write(source.join(".shadowpainel-content.json"), b"{}").unwrap();
        std::fs::write(source.join("backups/antigo.zip"), b"backup").unwrap();
        std::fs::write(source.join("logs/latest.log"), b"log").unwrap();
        std::fs::write(source.join(".shadowpainel-packantigo.tmp"), b"temp").unwrap();

        let zip_path = root.join("export.zip");
        let manifest = ServerExportManifest {
            format: 1,
            app_version: "0.9.2".into(),
            exported_at: "2026-11-07 12:00:00".into(),
            server_name: "Teste".into(),
            version: "1.21.1".into(),
            loader: "fabric".into(),
            memory_limit_gb: 4,
        };
        let size = create_server_export_blocking(&source, &zip_path, &manifest).unwrap();
        assert!(size > 0);
        let loaded = read_server_export_manifest_blocking(zip_path.clone()).unwrap();
        assert_eq!(loaded.server_name, "Teste");
        assert_eq!(loaded.loader, "fabric");

        let destination = root.join("imported");
        let count = extract_server_export_blocking(zip_path, destination.clone()).unwrap();
        assert!(count >= 4);
        assert!(destination.join("server.jar").is_file());
        assert!(destination.join("world/level.dat").is_file());
        assert!(destination.join("mods/example.jar").is_file());
        assert!(destination.join(".shadowpainel-content.json").is_file());
        assert!(!destination.join("backups").exists());
        assert!(!destination.join("logs").exists());
        assert!(!destination.join(".shadowpainel-packantigo.tmp").exists());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn extraction_ignores_zip_slip_paths() {
        let root =
            std::env::temp_dir().join(format!("shadowpainel-zip-slip-test-{}", new_trash_token()));
        std::fs::create_dir_all(&root).unwrap();
        let zip_path = root.join("malicioso.zip");
        let file = std::fs::File::create(&zip_path).unwrap();
        let mut zip = zip::ZipWriter::new(file);
        zip.start_file("../escape.txt", zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(b"escape").unwrap();
        zip.finish().unwrap();

        let destination = root.join("destino");
        let count = extract_server_export_blocking(zip_path, destination.clone()).unwrap();
        assert_eq!(count, 0);
        assert!(!root.join("escape.txt").exists());
        assert!(!destination.join("escape.txt").exists());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn terraria_versions_build_official_download_paths() {
        assert_eq!(terraria_version_code("1.4.6.1"), Some("1461"));
        assert!(terraria_version_code("9.9.9").is_none());
        assert_eq!(
            terraria_download_url("1461"),
            "https://terraria.org/api/download/pc-dedicated-server/terraria-server-1461.zip"
        );
        let prefix = terraria_prefix("1461");
        assert!(prefix.starts_with("1461/"));
        assert!(
            prefix.ends_with("/Linux/")
                || prefix.ends_with("/Windows/")
                || prefix.ends_with("/Mac/")
        );
    }

    #[test]
    fn copies_terraria_runtime_without_moving_source_or_user_data() {
        let root = std::env::temp_dir().join(format!(
            "shadowpainel-terraria-copy-test-{}",
            new_trash_token()
        ));
        let source = root.join("Steam/Terraria");
        let destination = root.join("server");
        std::fs::create_dir_all(source.join("Worlds")).unwrap();
        std::fs::create_dir_all(source.join("Libraries/Nested")).unwrap();
        std::fs::write(source.join("TerrariaServer.bin.x86_64"), b"launcher").unwrap();
        std::fs::write(source.join("Libraries/Nested/runtime.dll"), b"runtime").unwrap();
        std::fs::write(source.join("Worlds/private.wld"), b"world").unwrap();
        copy_tree_blocking(&source, &destination).unwrap();
        assert!(source.join("TerrariaServer.bin.x86_64").is_file());
        assert!(source.join("Libraries/Nested/runtime.dll").is_file());
        assert!(destination.join("TerrariaServer.bin.x86_64").is_file());
        assert!(destination.join("Libraries/Nested/runtime.dll").is_file());
        assert!(!destination.join("Worlds").exists());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn picks_checksum_from_sums_file() {
        let sums = "aaa111  ShadowPainel-0.9.0.AppImage\nbbb222  outro.zip\n";
        assert_eq!(
            update_checksum_from_sums(sums, "ShadowPainel-0.9.0.AppImage"),
            Some("aaa111".into())
        );
        assert_eq!(update_checksum_from_sums(sums, "sumiu"), None);
    }
}
