#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::{
    env,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};

use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
use crust_core::{
    authenticator::{Account, Authenticator, Ownership},
    foundation::events::Event,
    launcher::{Launch, LaunchOptions, LoaderKind},
};
use reqwest::{
    multipart::{Form, Part},
    Client,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, Manager, State};
use tokio::sync::oneshot;

const USER_AGENT: &str = "NovaClient/0.3.0";

#[derive(Default)]
struct AppState {
    account: Mutex<Option<Account>>,
    sign_in_seq: AtomicU64,
    sign_in_cancel: Mutex<Option<oneshot::Sender<()>>>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct AccountView {
    name: String,
    uuid: String,
    can_play: bool,
    skins: Vec<Value>,
    capes: Vec<Value>,
}

impl From<&Account> for AccountView {
    fn from(a: &Account) -> Self {
        let p = serde_json::to_value(&a.profile).unwrap_or_else(|_| json!({}));
        Self {
            name: a.name.clone(),
            uuid: a.uuid.clone(),
            can_play: matches!(a.meta.ownership, Ownership::Owned | Ownership::GamePass),
            skins: p
                .get("skins")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default(),
            capes: p
                .get("capes")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default(),
        }
    }
}

#[derive(Serialize)]
struct GameVersion {
    id: String,
    release_time: String,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct LoginCode {
    user_code: String,
    url: String,
    verification_uri: String,
    message: String,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct LaunchProgress {
    phase: String,
    message: String,
    downloaded: u64,
    total: u64,
    percent: Option<u8>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct GameExited {
    code: Option<i32>,
    success: bool,
}

#[derive(Debug, Deserialize)]
struct ModrinthFile {
    filename: String,
    url: String,
    #[serde(default)]
    primary: bool,
}

#[derive(Debug, Deserialize)]
struct ModrinthVersion {
    files: Vec<ModrinthFile>,
}

#[derive(Debug, Deserialize)]
struct ModrinthSearchResponse {
    hits: Vec<ModrinthHit>,
}

#[derive(Debug, Deserialize)]
struct ModrinthHit {
    project_id: String,
    slug: String,
    title: String,
    description: String,
    downloads: u64,
    icon_url: Option<String>,
    project_type: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ModSearchResult {
    project_id: String,
    slug: String,
    title: String,
    description: String,
    downloads: u64,
    icon_url: Option<String>,
    project_type: String,
}

#[derive(Debug, Deserialize)]
struct ModrinthInstallVersion {
    files: Vec<ModrinthFile>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ServerStatus {
    online: bool,
    host: String,
    version: Option<String>,
    players_online: Option<u64>,
    players_max: Option<u64>,
    motd: Option<String>,
    latency_ms: Option<u64>,
}

fn http_client(timeout_secs: u64) -> Result<Client, String> {
    Client::builder()
        .timeout(Duration::from_secs(timeout_secs))
        .user_agent(USER_AGENT)
        .build()
        .map_err(|e| e.to_string())
}

fn validate_version(v: &str) -> Result<(), String> {
    if v.is_empty()
        || v.len() > 80
        || v.starts_with('.')
        || v.starts_with('-')
        || v.contains("..")
        || !v
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '+'))
    {
        return Err("Invalid Minecraft version identifier.".into());
    }
    Ok(())
}

fn validate_server_address(address: &str) -> Result<&str, String> {
    let a = address.trim();
    if a.is_empty()
        || a.len() > 253
        || a.starts_with('-')
        || !a
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':' | '_'))
    {
        return Err("Enter a valid server hostname or IP.".into());
    }
    Ok(a)
}

fn validate_jar_filename(filename: &str) -> Result<String, String> {
    let name = Path::new(filename)
        .file_name()
        .and_then(|v| v.to_str())
        .ok_or("Invalid filename")?;
    if name != filename
        || name.contains("..")
        || name.contains('/')
        || name.contains('\\')
        || !name.to_ascii_lowercase().ends_with(".jar")
    {
        return Err("Choose a valid .jar file.".into());
    }
    Ok(name.to_owned())
}

fn validate_https_url(url: &str) -> Result<(), String> {
    if !url.starts_with("https://") {
        return Err("Refusing to download from a non-HTTPS URL.".into());
    }
    Ok(())
}

fn validate_memory(v: &str) -> Result<&'static str, String> {
    match v {
        "1536M" => Ok("1536M"),
        "2G" => Ok("2G"),
        "2560M" => Ok("2560M"),
        _ => Err("Unsupported memory preset.".into()),
    }
}

fn uses_quick_play(version: &str) -> bool {
    let parse_mc = |segment: &str| -> Option<(u64, u64)> {
        let mut parts = segment.split('.');
        let major = parts.next()?.parse::<u64>().ok()?;
        let minor = parts.next().and_then(|s| s.parse::<u64>().ok()).unwrap_or(0);
        Some((major, minor))
    };

    // Prefer the trailing version-like segment for loader IDs such as
    // "fabric-loader-0.16.9-1.21.1" so the loader's 0.x version is ignored.
    let mut candidate = None;
    for segment in version.split(['-', '_', '+']) {
        if let Some((major, minor)) = parse_mc(segment) {
            if major == 1 || (20..=99).contains(&major) {
                candidate = Some((major, minor));
            }
        }
    }
    matches!(candidate, Some((major, _)) if major >= 2)
        || matches!(candidate, Some((1, minor)) if minor >= 20)
}

fn server_launch_args(version: &str, address: &str) -> Result<Vec<String>, String> {
    let a = validate_server_address(address)?;
    if uses_quick_play(version) {
        Ok(vec!["--quickPlayMultiplayer".into(), a.into()])
    } else {
        let (host, port) = a
            .rsplit_once(':')
            .filter(|(_, p)| p.parse::<u16>().is_ok())
            .map(|(h, p)| (h, Some(p)))
            .unwrap_or((a, None));
        let mut args = vec!["--server".into(), host.into()];
        if let Some(p) = port {
            args.push("--port".into());
            args.push(p.into());
        }
        Ok(args)
    }
}

fn progress_percent(downloaded: u64, total: u64) -> Option<u8> {
    if total == 0 {
        return None;
    }
    let pct = (downloaded.saturating_mul(100) / total).min(100);
    Some(pct as u8)
}

fn default_minecraft_root(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(app
        .path()
        .app_data_dir()
        .map_err(|e| e.to_string())?
        .join("minecraft"))
}

fn resolve_mods_dir_from_base(
    root: Option<&Path>,
    default_mc_root: &Path,
    version: &str,
) -> Result<PathBuf, String> {
    let base = match root {
        Some(p) => {
            if !p.is_absolute() {
                return Err("Minecraft folder must be an absolute path.".into());
            }
            p
        }
        None => {
            return Ok(default_mc_root
                .join("instances")
                .join(format!("nova-{version}"))
                .join("mods"));
        }
    };

    if base == default_mc_root {
        Ok(default_mc_root
            .join("instances")
            .join(format!("nova-{version}"))
            .join("mods"))
    } else if base.file_name().and_then(|v| v.to_str()) == Some("mods") {
        Ok(base.to_path_buf())
    } else {
        Ok(base.join("mods"))
    }
}

fn resolve_mods_dir(
    root: Option<String>,
    version: &str,
    app: &AppHandle,
) -> Result<PathBuf, String> {
    let default_root = default_minecraft_root(app)?;
    let custom_path = root
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .map(PathBuf::from);
    resolve_mods_dir_from_base(custom_path.as_deref(), &default_root, version)
}

fn make_authenticator() -> Result<Authenticator, String> {
    match env::var("NOVA_MICROSOFT_CLIENT_ID") {
        Ok(id) if !id.trim().is_empty() => {
            Authenticator::with_client_id(id.trim()).map_err(|e| e.to_string())
        }
        _ => Authenticator::new().map_err(|e| e.to_string()),
    }
}

fn account_snapshot(s: &State<'_, AppState>) -> Result<Account, String> {
    s.account
        .lock()
        .map_err(|_| "Account state unavailable".to_string())?
        .clone()
        .ok_or_else(|| "Sign in with Microsoft before using this feature.".into())
}

async fn ensure_fresh_account(state: &State<'_, AppState>) -> Result<Account, String> {
    let account = account_snapshot(state)?;
    if !account.is_expired() {
        return Ok(account);
    }
    let refreshed = make_authenticator()?
        .refresh(&account)
        .await
        .map_err(|e| e.to_string())?;
    *state
        .account
        .lock()
        .map_err(|_| "Account state unavailable".to_string())? = Some(refreshed.clone());
    Ok(refreshed)
}

async fn refresh_profile(
    app: &AppHandle,
    state: &State<'_, AppState>,
    account: &Account,
) -> Result<AccountView, String> {
    let updated = make_authenticator()?
        .refresh_profile(account)
        .await
        .map_err(|e| e.to_string())?;
    let view = AccountView::from(&updated);
    *state
        .account
        .lock()
        .map_err(|_| "Account state unavailable".to_string())? = Some(updated);
    let _ = app.emit("account-updated", Some(view.clone()));
    Ok(view)
}

fn cancel_pending_sign_in(state: &AppState) {
    state.sign_in_seq.fetch_add(1, Ordering::SeqCst);
    if let Ok(mut guard) = state.sign_in_cancel.lock() {
        if let Some(tx) = guard.take() {
            let _ = tx.send(());
        }
    }
}

#[tauri::command]
async fn get_versions() -> Result<Vec<GameVersion>, String> {
    let r = http_client(15)?
        .get("https://piston-meta.mojang.com/mc/game/version_manifest_v2.json")
        .send()
        .await
        .map_err(|e| e.to_string())?
        .error_for_status()
        .map_err(|e| e.to_string())?;
    let m: Value = r.json().await.map_err(|e| e.to_string())?;
    let latest = m
        .pointer("/latest/release")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let vs = m
        .get("versions")
        .and_then(Value::as_array)
        .ok_or("Mojang version list missing")?;
    let mut out = Vec::new();
    if let Some(v) = vs
        .iter()
        .find(|v| v.get("id").and_then(Value::as_str) == Some(latest.as_str()))
    {
        out.push(GameVersion {
            id: latest.clone(),
            release_time: v
                .get("releaseTime")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .into(),
        });
    }
    for v in vs
        .iter()
        .filter(|v| v.get("type").and_then(Value::as_str) == Some("release"))
    {
        let Some(id) = v.get("id").and_then(Value::as_str) else {
            continue;
        };
        if id == latest {
            continue;
        }
        out.push(GameVersion {
            id: id.into(),
            release_time: v
                .get("releaseTime")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .into(),
        });
        if out.len() >= 35 {
            break;
        }
    }
    if out.is_empty() {
        return Err("No Minecraft releases returned.".into());
    }
    Ok(out)
}

#[tauri::command]
async fn get_local_versions(root: String) -> Result<Vec<GameVersion>, String> {
    let base = PathBuf::from(root.trim());
    if !base.is_absolute() {
        return Err("Minecraft folder must be an absolute path.".into());
    }
    let dir = base.join("versions");
    if !dir.is_dir() {
        return Ok(vec![]);
    }
    let mut out = Vec::new();
    let mut entries = tokio::fs::read_dir(dir).await.map_err(|e| e.to_string())?;
    while let Some(e) = entries.next_entry().await.map_err(|e| e.to_string())? {
        let p = e.path();
        if !p.is_dir() {
            continue;
        }
        let Some(id) = p.file_name().and_then(|v| v.to_str()) else {
            continue;
        };
        if validate_version(id).is_ok()
            && tokio::fs::metadata(p.join(format!("{id}.json")))
                .await
                .is_ok()
        {
            out.push(GameVersion {
                id: id.into(),
                release_time: "Imported local profile".into(),
            });
        }
    }
    out.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(out)
}

#[tauri::command]
async fn get_account(state: State<'_, AppState>) -> Result<Option<AccountView>, String> {
    Ok(state
        .account
        .lock()
        .map_err(|_| "Account state unavailable".to_string())?
        .as_ref()
        .map(AccountView::from))
}

#[tauri::command]
async fn cancel_sign_in(state: State<'_, AppState>) -> Result<(), String> {
    cancel_pending_sign_in(&state);
    Ok(())
}

#[tauri::command]
async fn sign_out(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    cancel_pending_sign_in(&state);
    *state
        .account
        .lock()
        .map_err(|_| "Account state unavailable".to_string())? = None;
    let _ = app.emit("account-updated", Option::<AccountView>::None);
    Ok(())
}

#[tauri::command]
async fn sign_in(app: AppHandle, state: State<'_, AppState>) -> Result<AccountView, String> {
    cancel_pending_sign_in(&state);
    let my_seq = state.sign_in_seq.fetch_add(1, Ordering::SeqCst) + 1;
    let (cancel_tx, mut cancel_rx) = oneshot::channel::<()>();
    *state
        .sign_in_cancel
        .lock()
        .map_err(|_| "Sign-in state unavailable".to_string())? = Some(cancel_tx);

    let authenticator = make_authenticator()?;
    let flow = tokio::select! {
        _ = &mut cancel_rx => {
            return Err("Sign-in cancelled.".into());
        }
        res = authenticator.device_code() => {
            res.map_err(|e| e.to_string())?
        }
    };

    if state.sign_in_seq.load(Ordering::SeqCst) != my_seq {
        return Err("Sign-in cancelled.".into());
    }

    let user_code = flow.user_code().to_owned();
    let verification_uri = flow.verification_uri().to_owned();
    let raw_message = flow.message().trim();
    let message = if raw_message.is_empty() {
        format!("Open {verification_uri} and enter code {user_code}.")
    } else {
        raw_message.to_owned()
    };

    app.emit(
        "login-code",
        LoginCode {
            user_code,
            url: flow.verification_uri_complete(),
            verification_uri,
            message,
        },
    )
    .map_err(|e| e.to_string())?;

    let account = tokio::select! {
        _ = &mut cancel_rx => {
            return Err("Sign-in cancelled.".into());
        }
        res = flow.wait() => {
            res.map_err(|e| format!("Microsoft sign-in failed: {e}"))?
        }
    };

    if state.sign_in_seq.load(Ordering::SeqCst) != my_seq {
        return Err("Sign-in cancelled.".into());
    }
    if let Ok(mut guard) = state.sign_in_cancel.lock() {
        guard.take();
    }

    let view = AccountView::from(&account);
    *state
        .account
        .lock()
        .map_err(|_| "Account state unavailable".to_string())? = Some(account);
    let _ = app.emit("account-updated", Some(view.clone()));
    Ok(view)
}

#[tauri::command]
async fn search_modrinth(
    query: String,
    game_version: String,
    loader: String,
) -> Result<Vec<ModSearchResult>, String> {
    validate_version(&game_version)?;
    if !["fabric", "forge", "neoforge", "quilt"].contains(&loader.as_str()) {
        return Err("Choose Fabric, Forge, NeoForge, or Quilt to search Modrinth mods.".into());
    }
    let q = query.trim();
    if q.is_empty() || q.len() > 100 {
        return Err("Enter a mod name (1–100 characters).".into());
    }
    let facets = json!([
        [format!("versions:{game_version}")],
        [format!("categories:{loader}")],
        ["project_type:mod"]
    ])
    .to_string();
    let r = http_client(15)?
        .get("https://api.modrinth.com/v2/search")
        .query(&[("query", q), ("limit", "20"), ("facets", facets.as_str())])
        .send()
        .await
        .map_err(|e| e.to_string())?
        .error_for_status()
        .map_err(|e| e.to_string())?;
    let data: ModrinthSearchResponse = r.json().await.map_err(|e| e.to_string())?;
    Ok(data
        .hits
        .into_iter()
        .map(|h| ModSearchResult {
            project_id: h.project_id,
            slug: h.slug,
            title: h.title,
            description: h.description,
            downloads: h.downloads,
            icon_url: h.icon_url,
            project_type: h.project_type,
        })
        .collect())
}

#[tauri::command]
async fn install_modrinth_project(
    root: Option<String>,
    version: String,
    loader: String,
    project_id: String,
    app: AppHandle,
) -> Result<String, String> {
    validate_version(&version)?;
    if !["fabric", "forge", "neoforge", "quilt"].contains(&loader.as_str()) {
        return Err("Unsupported mod loader.".into());
    }
    if project_id.len() < 8
        || project_id.len() > 64
        || !project_id.chars().all(|c| c.is_ascii_alphanumeric())
    {
        return Err("Invalid Modrinth project ID.".into());
    }
    let mods = resolve_mods_dir(root, &version, &app)?;
    tokio::fs::create_dir_all(&mods)
        .await
        .map_err(|e| e.to_string())?;
    let c = http_client(120)?;
    let loaders = json!([loader]).to_string();
    let versions = json!([version]).to_string();
    let r = c
        .get(format!("https://api.modrinth.com/v2/project/{project_id}/version"))
        .query(&[("loaders", loaders.as_str()), ("game_versions", versions.as_str())])
        .send()
        .await
        .map_err(|e| e.to_string())?
        .error_for_status()
        .map_err(|e| e.to_string())?;
    let releases: Vec<ModrinthInstallVersion> = r.json().await.map_err(|e| e.to_string())?;
    let first = releases.first().ok_or("No compatible release")?;
    let f = first
        .files
        .iter()
        .find(|f| f.primary)
        .or_else(|| first.files.first())
        .ok_or("No downloadable file")?;
    let name = validate_jar_filename(&f.filename)?;
    validate_https_url(&f.url)?;
    let bytes = c
        .get(&f.url)
        .send()
        .await
        .map_err(|e| e.to_string())?
        .error_for_status()
        .map_err(|e| e.to_string())?
        .bytes()
        .await
        .map_err(|e| e.to_string())?;
    if bytes.len() > 100 * 1024 * 1024 || !bytes.starts_with(b"PK\x03\x04") {
        return Err("Downloaded mod is invalid or too large".into());
    }
    tokio::fs::write(mods.join(&name), bytes)
        .await
        .map_err(|e| e.to_string())?;
    Ok(name)
}

#[tauri::command]
async fn get_server_status(address: String) -> Result<ServerStatus, String> {
    let a = validate_server_address(&address)?;
    let r = http_client(8)?
        .get(format!("https://api.mcsrvstat.us/3/{a}"))
        .send()
        .await
        .map_err(|e| e.to_string())?
        .error_for_status()
        .map_err(|e| e.to_string())?;
    let d: Value = r.json().await.map_err(|e| e.to_string())?;
    let p = d.get("players");
    Ok(ServerStatus {
        online: d.get("online").and_then(Value::as_bool).unwrap_or(false),
        host: a.into(),
        version: d.get("version").and_then(Value::as_str).map(str::to_owned),
        players_online: p.and_then(|v| v.get("online")).and_then(Value::as_u64),
        players_max: p.and_then(|v| v.get("max")).and_then(Value::as_u64),
        motd: d
            .pointer("/motd/clean")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join(" ")
            }),
        latency_ms: None,
    })
}

async fn install_mod(client: &Client, dir: &Path, slug: &str, version: &str) -> Result<String, String> {
    let loaders = json!(["fabric"]).to_string();
    let versions = json!([version]).to_string();
    let r = client
        .get(format!("https://api.modrinth.com/v2/project/{slug}/version"))
        .query(&[("loaders", loaders.as_str()), ("game_versions", versions.as_str())])
        .send()
        .await
        .map_err(|e| e.to_string())?
        .error_for_status()
        .map_err(|e| e.to_string())?;
    let vs: Vec<ModrinthVersion> = r.json().await.map_err(|e| e.to_string())?;
    let first = vs.first().ok_or("No compatible build")?;
    let f = first
        .files
        .iter()
        .find(|f| f.primary)
        .or_else(|| first.files.first())
        .ok_or("No mod file")?;
    let name = validate_jar_filename(&f.filename)?;
    let target = dir.join(&name);
    if let Ok(meta) = tokio::fs::metadata(&target).await {
        if meta.is_file() && meta.len() > 0 {
            return Ok(format!("{name} (already installed)"));
        }
    }
    validate_https_url(&f.url)?;
    let b = client
        .get(&f.url)
        .send()
        .await
        .map_err(|e| e.to_string())?
        .error_for_status()
        .map_err(|e| e.to_string())?
        .bytes()
        .await
        .map_err(|e| e.to_string())?;
    if b.len() > 100 * 1024 * 1024 || !b.starts_with(b"PK\x03\x04") {
        return Err("Invalid mod archive".into());
    }
    tokio::fs::write(target, b)
        .await
        .map_err(|e| e.to_string())?;
    Ok(name)
}

async fn performance_pack(app: &AppHandle, root: &Path, version: &str) -> Result<(), String> {
    let dir = root.join("mods");
    tokio::fs::create_dir_all(&dir)
        .await
        .map_err(|e| e.to_string())?;
    let c = http_client(120)?;
    let slugs = [
        "fabric-api",
        "sodium",
        "lithium",
        "ferrite-core",
        "immediatelyfast",
        "entityculling",
        "dynamic-fps",
    ];
    let total = slugs.len() as u64;
    for (idx, slug) in slugs.iter().enumerate() {
        let done = (idx + 1) as u64;
        let msg = match install_mod(&c, &dir, slug, version).await {
            Ok(n) => format!("Ready: {n}"),
            Err(e) => format!("Skipped optional mod {slug}: {e}"),
        };
        let _ = app.emit(
            "launcher-progress",
            LaunchProgress {
                phase: "mods".into(),
                message: msg,
                downloaded: done,
                total,
                percent: progress_percent(done, total),
            },
        );
    }
    Ok(())
}

#[tauri::command]
async fn launch_game(
    app: AppHandle,
    state: State<'_, AppState>,
    version: String,
    profile: String,
    memory: String,
    loader: String,
    game_root: Option<String>,
    server_address: Option<String>,
) -> Result<(), String> {
    validate_version(&version)?;
    let memory = validate_memory(&memory)?;
    let kind = match loader.as_str() {
        "vanilla" => None,
        "fabric" => Some(LoaderKind::Fabric),
        "forge" => Some(LoaderKind::Forge),
        "neoforge" => Some(LoaderKind::NeoForge),
        "quilt" => Some(LoaderKind::Quilt),
        "legacyfabric" => Some(LoaderKind::LegacyFabric),
        _ => return Err("Unsupported loader".into()),
    };
    if !["performance", "custom", "vanilla"].contains(&profile.as_str()) {
        return Err("Unknown client profile".into());
    }
    let mut account = account_snapshot(&state)?;
    if !matches!(account.meta.ownership, Ownership::Owned | Ownership::GamePass) {
        return Err("This Microsoft account does not have confirmed Java Edition access.".into());
    }
    if account.is_expired() {
        account = make_authenticator()?
            .refresh(&account)
            .await
            .map_err(|e| e.to_string())?;
        *state
            .account
            .lock()
            .map_err(|_| "Account state unavailable".to_string())? = Some(account.clone());
    }
    let default_root = default_minecraft_root(&app)?;
    let root = match game_root
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
    {
        Some(p) => {
            let p = PathBuf::from(p);
            if !p.is_absolute() {
                return Err("Minecraft folder must be absolute.".into());
            }
            if p.is_file() {
                return Err("Minecraft folder path points to a file, not a directory.".into());
            }
            p
        }
        None => default_root.clone(),
    };
    tokio::fs::create_dir_all(&root)
        .await
        .map_err(|e| e.to_string())?;

    let name = format!("nova-{version}");
    let custom = root != default_root;
    let mut o = LaunchOptions::new(root.to_string_lossy().to_string(), version.clone());
    o.instance = if custom { None } else { Some(name.clone()) };
    o.memory.min = "512M".into();
    o.memory.max = memory.into();
    o.download_concurrency = 3;
    o.screen.width = Some(1280);
    o.screen.height = Some(720);
    if let Some(k) = kind {
        o.loader.kind = Some(k);
        o.loader.build = "latest".into();
        o.loader.enable = true;
    }
    if let Some(a) = server_address
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
    {
        o.game_args.extend(server_launch_args(&version, &a)?);
    }
    if profile == "performance" && loader == "fabric" {
        let p = if custom {
            root.clone()
        } else {
            root.join("instances").join(&name)
        };
        performance_pack(&app, &p, &version).await?;
    }

    let event_app = app.clone();
    let throttle = Arc::new(Mutex::new((Instant::now() - Duration::from_secs(1), None::<u8>, String::new())));
    let launch = Launch::new(o, account)
        .map_err(|e| e.to_string())?
        .with_events(Arc::new(move |e: Event| {
            let payload = match e {
                Event::Progress {
                    downloaded,
                    total,
                    element,
                } => {
                    let percent = progress_percent(downloaded, total);
                    let mut guard = throttle.lock().ok();
                    if let Some(ref mut last) = guard {
                        let now = Instant::now();
                        let same_phase = last.2 == element;
                        let same_pct = last.1 == percent;
                        if same_phase && same_pct && now.duration_since(last.0) < Duration::from_millis(120) {
                            return;
                        }
                        last.0 = now;
                        last.1 = percent;
                        last.2 = element.clone();
                    }
                    LaunchProgress {
                        phase: "download".into(),
                        message: format!("Downloading {element}"),
                        downloaded,
                        total,
                        percent,
                    }
                }
                Event::Check {
                    checked,
                    total,
                    element,
                } => {
                    let percent = progress_percent(checked as u64, total as u64);
                    let mut guard = throttle.lock().ok();
                    if let Some(ref mut last) = guard {
                        let now = Instant::now();
                        if last.2 == "check" && last.1 == percent && now.duration_since(last.0) < Duration::from_millis(120) {
                            return;
                        }
                        last.0 = now;
                        last.1 = percent;
                        last.2 = "check".into();
                    }
                    LaunchProgress {
                        phase: "check".into(),
                        message: format!("Checking {element} ({checked}/{total})"),
                        downloaded: checked as u64,
                        total: total as u64,
                        percent,
                    }
                }
                Event::Extract(s) => LaunchProgress {
                    phase: "extract".into(),
                    message: format!("Extracting {s}"),
                    downloaded: 0,
                    total: 0,
                    percent: None,
                },
                Event::Patch(s) => LaunchProgress {
                    phase: "patch".into(),
                    message: s,
                    downloaded: 0,
                    total: 0,
                    percent: None,
                },
                Event::Error(s) => LaunchProgress {
                    phase: "error".into(),
                    message: format!("Warning: {s}"),
                    downloaded: 0,
                    total: 0,
                    percent: None,
                },
                Event::Speed(_) | Event::Estimated(_) => return,
            };
            let _ = event_app.emit("launcher-progress", payload);
        }));

    let mut child = launch
        .run()
        .await
        .map_err(|e| format!("Minecraft could not start: {e}"))?;
    let _ = app.emit("game-started", ());
    let status = child.wait().await.map_err(|e| e.to_string())?;
    let _ = app.emit(
        "game-exited",
        GameExited {
            code: status.code(),
            success: status.success(),
        },
    );
    if !status.success() {
        return Err(format!("Minecraft exited with status {status}."));
    }
    Ok(())
}

#[tauri::command]
async fn list_mods(
    root: Option<String>,
    version: String,
    app: AppHandle,
) -> Result<Vec<String>, String> {
    validate_version(&version)?;
    let dir = resolve_mods_dir(root, &version, &app)?;
    if !dir.is_dir() {
        return Ok(vec![]);
    }
    let mut out = Vec::new();
    let mut it = tokio::fs::read_dir(dir).await.map_err(|e| e.to_string())?;
    while let Some(e) = it.next_entry().await.map_err(|e| e.to_string())? {
        let p = e.path();
        if p.is_file()
            && p.extension()
                .and_then(|v| v.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("jar"))
        {
            if let Some(n) = p.file_name().and_then(|v| v.to_str()) {
                out.push(n.into());
            }
        }
    }
    out.sort();
    Ok(out)
}

#[tauri::command]
async fn add_mod_file(
    root: Option<String>,
    version: String,
    filename: String,
    jar_base64: String,
    app: AppHandle,
) -> Result<String, String> {
    validate_version(&version)?;
    let name = validate_jar_filename(&filename)?;
    if jar_base64.len() > 80_000_000 {
        return Err("Mod exceeds upload limit".into());
    }
    let bytes = BASE64
        .decode(jar_base64.as_bytes())
        .map_err(|_| "Invalid mod data")?;
    if !bytes.starts_with(b"PK\x03\x04") {
        return Err("File is not a valid JAR archive".into());
    }
    let dir = resolve_mods_dir(root, &version, &app)?;
    tokio::fs::create_dir_all(&dir)
        .await
        .map_err(|e| e.to_string())?;
    tokio::fs::write(dir.join(&name), bytes)
        .await
        .map_err(|e| e.to_string())?;
    Ok(name)
}

#[tauri::command]
async fn remove_mod(
    root: Option<String>,
    version: String,
    filename: String,
    app: AppHandle,
) -> Result<(), String> {
    validate_version(&version)?;
    let name = validate_jar_filename(&filename)?;
    let dir = resolve_mods_dir(root, &version, &app)?;
    tokio::fs::remove_file(dir.join(name))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn upload_skin(
    app: AppHandle,
    state: State<'_, AppState>,
    png_base64: String,
    variant: String,
) -> Result<AccountView, String> {
    if variant != "classic" && variant != "slim" {
        return Err("Choose Classic or Slim skin model".into());
    }
    if png_base64.len() > 700_000 {
        return Err("Skin PNG must be below 512 KB".into());
    }
    let bytes = BASE64
        .decode(png_base64.as_bytes())
        .map_err(|_| "Invalid skin data")?;
    if !bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Err("File is not PNG".into());
    }
    let a = ensure_fresh_account(&state).await?;
    let part = Part::bytes(bytes)
        .file_name("nova-skin.png")
        .mime_str("image/png")
        .map_err(|e| e.to_string())?;
    let form = Form::new().text("variant", variant).part("file", part);
    let r = http_client(30)?
        .post("https://api.minecraftservices.com/minecraft/profile/skins")
        .bearer_auth(&a.access_token)
        .multipart(form)
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !r.status().is_success() {
        return Err(format!("Minecraft rejected skin ({})", r.status()));
    }
    refresh_profile(&app, &state, &a).await
}

#[tauri::command]
async fn set_cape(
    app: AppHandle,
    state: State<'_, AppState>,
    cape_id: String,
) -> Result<AccountView, String> {
    if cape_id.is_empty()
        || cape_id.len() > 64
        || !cape_id.chars().all(|c| c.is_ascii_hexdigit() || c == '-')
    {
        return Err("Invalid cape ID".into());
    }
    let a = ensure_fresh_account(&state).await?;
    let p = serde_json::to_value(&a.profile).unwrap_or_else(|_| json!({}));
    if !p
        .get("capes")
        .and_then(Value::as_array)
        .map(|v| {
            v.iter()
                .any(|c| c.get("id").and_then(Value::as_str) == Some(cape_id.as_str()))
        })
        .unwrap_or(false)
    {
        return Err("Cape is not owned by this account".into());
    }
    let r = http_client(30)?
        .put("https://api.minecraftservices.com/minecraft/profile/capes/active")
        .bearer_auth(&a.access_token)
        .json(&json!({ "capeId": cape_id }))
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !r.status().is_success() {
        return Err(format!("Could not equip cape ({})", r.status()));
    }
    refresh_profile(&app, &state, &a).await
}

#[tauri::command]
async fn hide_cape(app: AppHandle, state: State<'_, AppState>) -> Result<AccountView, String> {
    let a = ensure_fresh_account(&state).await?;
    let r = http_client(30)?
        .delete("https://api.minecraftservices.com/minecraft/profile/capes/active")
        .bearer_auth(&a.access_token)
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !r.status().is_success() {
        return Err(format!("Could not hide cape ({})", r.status()));
    }
    refresh_profile(&app, &state, &a).await
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .manage(AppState::default())
        .invoke_handler(tauri::generate_handler![
            get_versions,
            get_local_versions,
            get_account,
            sign_in,
            cancel_sign_in,
            sign_out,
            launch_game,
            list_mods,
            add_mod_file,
            remove_mod,
            upload_skin,
            set_cape,
            hide_cape,
            search_modrinth,
            install_modrinth_project,
            get_server_status
        ])
        .run(tauri::generate_context!())
        .expect("error while running Nova Client");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_versions_consistently() {
        assert!(validate_version("1.21.1").is_ok());
        assert!(validate_version("26.4.1").is_ok());
        assert!(validate_version("1.21.1+fabric").is_ok());
        assert!(validate_version("fabric-loader-0.16.9-1.21.1").is_ok());
        assert!(validate_version("quilt-loader-0.26.0-beta.4-1.21.1-custom").is_ok());
        assert!(validate_version("").is_err());
        assert!(validate_version("..").is_err());
        assert!(validate_version("1.21..1").is_err());
        assert!(validate_version("-flag").is_err());
        assert!(validate_version(".hidden").is_err());
        assert!(validate_version("1.21/../../etc").is_err());
        assert!(validate_version(&"a".repeat(81)).is_err());
    }

    #[test]
    fn validates_server_addresses() {
        assert_eq!(validate_server_address(" play.example.net "), Ok("play.example.net"));
        assert_eq!(validate_server_address("127.0.0.1:25565"), Ok("127.0.0.1:25565"));
        assert!(validate_server_address("").is_err());
        assert!(validate_server_address("--accessToken").is_err());
        assert!(validate_server_address("bad host/path").is_err());
    }

    #[test]
    fn picks_quick_play_or_legacy_server_args() {
        assert_eq!(
            server_launch_args("26.4.1", "play.example.net:25565").unwrap(),
            vec!["--quickPlayMultiplayer", "play.example.net:25565"]
        );
        assert_eq!(
            server_launch_args("1.20", "play.example.net").unwrap(),
            vec!["--quickPlayMultiplayer", "play.example.net"]
        );
        assert_eq!(
            server_launch_args("fabric-loader-0.16.9-1.21.1", "play.example.net").unwrap(),
            vec!["--quickPlayMultiplayer", "play.example.net"]
        );
        assert_eq!(
            server_launch_args("1.19.4", "play.example.net:25565").unwrap(),
            vec!["--server", "play.example.net", "--port", "25565"]
        );
        assert_eq!(
            server_launch_args("1.12.2", "play.example.net").unwrap(),
            vec!["--server", "play.example.net"]
        );
    }

    #[test]
    fn resolves_mods_dir_consistently() {
        let default_root = Path::new("/data/minecraft");
        assert_eq!(
            resolve_mods_dir_from_base(None, default_root, "1.21.1").unwrap(),
            PathBuf::from("/data/minecraft/instances/nova-1.21.1/mods")
        );
        assert_eq!(
            resolve_mods_dir_from_base(Some(default_root), default_root, "1.21.1").unwrap(),
            PathBuf::from("/data/minecraft/instances/nova-1.21.1/mods")
        );
        assert_eq!(
            resolve_mods_dir_from_base(Some(Path::new("/home/u/.minecraft")), default_root, "1.21.1")
                .unwrap(),
            PathBuf::from("/home/u/.minecraft/mods")
        );
        assert_eq!(
            resolve_mods_dir_from_base(
                Some(Path::new("/home/u/.minecraft/mods")),
                default_root,
                "1.21.1"
            )
            .unwrap(),
            PathBuf::from("/home/u/.minecraft/mods")
        );
        assert!(resolve_mods_dir_from_base(Some(Path::new("relative")), default_root, "1.21.1").is_err());
    }

    #[test]
    fn validates_jar_filenames_and_urls() {
        assert_eq!(validate_jar_filename("sodium.jar").unwrap(), "sodium.jar");
        assert_eq!(validate_jar_filename("Sodium.JAR").unwrap(), "Sodium.JAR");
        assert!(validate_jar_filename("../evil.jar").is_err());
        assert!(validate_jar_filename("sub/mod.jar").is_err());
        assert!(validate_jar_filename("mod.zip").is_err());
        assert!(validate_https_url("https://cdn.modrinth.com/a.jar").is_ok());
        assert!(validate_https_url("http://cdn.modrinth.com/a.jar").is_err());
    }

    #[test]
    fn calculates_progress_percent() {
        assert_eq!(progress_percent(0, 0), None);
        assert_eq!(progress_percent(50, 200), Some(25));
        assert_eq!(progress_percent(250, 200), Some(100));
    }
}
