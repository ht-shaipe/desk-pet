//! 密码保险箱命令：本地 AES-256-GCM 混淆加密存储、加密导入/导出备份、
//! Chrome CSV 导入、复制密码自动清剪贴板（不进剪贴板历史）。

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::OnceLock;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use deskpet_store::{
    PasswordEntry, VaultCrypto, build_export, generate_key, parse_chrome_csv, parse_export,
};
use tauri::{AppHandle, Manager};

use crate::state::AppState;

/// 导入文件大小上限：16MB（含 Chrome CSV 与加密备份）。
const IMPORT_MAX_BYTES: u64 = 16 * 1024 * 1024;
/// vault.key 缓存：首次密码命令时 load-or-create，进程内共享。
static VAULT_KEY: OnceLock<[u8; 32]> = OnceLock::new();

fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// load-or-create `app_data_dir/vault.key`（32 字节随机密钥，AES-256）。
/// 首次运行生成并写盘，此后进程内缓存。诚实定位：密钥与 DB 同机同目录，
/// 本地存储是防君子不防小人的轻量混淆；真加密只发生在导出文件。
fn vault_key(app: &AppHandle) -> Result<[u8; 32], String> {
    if let Some(key) = VAULT_KEY.get() {
        return Ok(*key);
    }
    let dir = crate::paths::data_dir(app)?;
    let path = dir.join("vault.key");
    let key = match std::fs::read(&path) {
        Ok(bytes) if bytes.len() == 32 => {
            let mut key = [0u8; 32];
            key.copy_from_slice(&bytes);
            key
        }
        _ => {
            let key = generate_key();
            std::fs::write(&path, key).map_err(|e| e.to_string())?;
            key
        }
    };
    let _ = VAULT_KEY.set(key);
    Ok(key)
}

/// 解密额外敏感字段（secret_fields_enc → secrets map）。
/// 空串返回空 map；解密/解析失败打日志返回空 map（不阻断其余条目）。
fn decrypt_secret_fields(crypto: &VaultCrypto, entry: &PasswordEntry) -> BTreeMap<String, String> {
    if entry.secret_fields_enc.is_empty() {
        return BTreeMap::new();
    }
    match crypto.decrypt(&entry.secret_fields_enc) {
        Ok(json) => serde_json::from_str(&json).unwrap_or_else(|err| {
            eprintln!(
                "[passwords] secrets json corrupt for {}: {err}",
                entry.title
            );
            BTreeMap::new()
        }),
        Err(err) => {
            eprintln!(
                "[passwords] secrets decrypt failed for {}: {err}",
                entry.title
            );
            BTreeMap::new()
        }
    }
}

/// secrets map 序列化 + 加密（空 map 返回空串）。
fn encrypt_secret_fields(
    crypto: &VaultCrypto,
    secrets: &BTreeMap<String, String>,
) -> Result<String, String> {
    if secrets.is_empty() {
        return Ok(String::new());
    }
    let json = serde_json::to_string(secrets).map_err(|e| e.to_string())?;
    crypto.encrypt(&json).map_err(|e| e.to_string())
}

/// 全部密码条目（password / secrets 字段填充解密后的明文，仅供前端展示/编辑）。
#[tauri::command]
pub fn list_passwords(app: AppHandle) -> Result<Vec<PasswordEntry>, String> {
    let crypto = VaultCrypto::new(vault_key(&app)?);
    let state = app.state::<AppState>();
    let store = state.store.lock().unwrap();
    let mut entries = store.list_password_entries().map_err(|e| e.to_string())?;
    drop(store);
    for entry in &mut entries {
        if entry.password_enc.is_empty() {
            continue;
        }
        match crypto.decrypt(&entry.password_enc) {
            Ok(plain) => entry.password = plain,
            Err(err) => eprintln!("[passwords] decrypt failed for {}: {err}", entry.title),
        }
        entry.secrets = decrypt_secret_fields(&crypto, entry);
    }
    Ok(entries)
}

/// 新增或更新密码条目：明文 password 加密为 password_enc 落库，返回落库条目。
#[tauri::command]
pub fn upsert_password(app: AppHandle, mut entry: PasswordEntry) -> Result<PasswordEntry, String> {
    if entry.title.trim().is_empty() {
        return Err("标题不能为空".into());
    }
    let crypto = VaultCrypto::new(vault_key(&app)?);
    // password 非空 → 重新加密；为空（编辑未改密码）→ 保留前端透传的原密文
    if !entry.password.is_empty() {
        entry.password_enc = crypto.encrypt(&entry.password).map_err(|e| e.to_string())?;
    }
    entry.password.clear();
    // secrets 为全量期望状态：非空 → 序列化+加密；为空 → 清空 secret_fields_enc
    // （与 password 的「空则保留」不同：前端编辑态始终持有 list 返回的完整 secrets）
    entry.secret_fields_enc = encrypt_secret_fields(&crypto, &entry.secrets)?;
    entry.secrets.clear();
    let state = app.state::<AppState>();
    state
        .store
        .lock()
        .unwrap()
        .upsert_password_entry(&entry)
        .map_err(|e| e.to_string())
}

/// 删除密码条目（按 id），返回受影响条数。
#[tauri::command]
pub fn delete_password(app: AppHandle, id: String) -> Result<usize, String> {
    app.state::<AppState>()
        .store
        .lock()
        .unwrap()
        .delete_password_entry(&id)
        .map_err(|e| e.to_string())
}

/// 重命名分类（整组迁移），返回受影响条数。
#[tauri::command]
pub fn rename_password_category(app: AppHandle, old: String, new: String) -> Result<usize, String> {
    if new.trim().is_empty() {
        return Err("分类名不能为空".into());
    }
    app.state::<AppState>()
        .store
        .lock()
        .unwrap()
        .rename_password_category(&old, &new)
        .map_err(|e| e.to_string())
}

/// 删除分类：条目迁回默认分类，返回受影响条数。
#[tauri::command]
pub fn delete_password_category(app: AppHandle, name: String) -> Result<usize, String> {
    app.state::<AppState>()
        .store
        .lock()
        .unwrap()
        .delete_password_category(&name)
        .map_err(|e| e.to_string())
}

/// 复制密码到系统剪贴板：先注册跳过集合（不进剪贴板历史）再复制，
/// ttl_ms 后剪贴板内容未变则自动清空；期间用户复制了其他内容则不清。
#[tauri::command]
pub fn copy_password_secret(app: AppHandle, text: String, ttl_ms: u64) -> Result<(), String> {
    if text.is_empty() {
        return Err("密码为空".into());
    }
    let ttl = ttl_ms.clamp(1_000, 300_000);
    let expires = now_millis() + ttl;
    // ① 必须先注册跳过集合再复制：1s 轮询若抢先于注册，密码会以明文进历史
    app.state::<AppState>()
        .clipboard_secrets
        .lock()
        .unwrap()
        .insert(text.clone(), expires);
    // ② 复制到系统剪贴板
    if let Err(err) = deskpet_os::clipboard::copy_text(&text) {
        app.state::<AppState>()
            .clipboard_secrets
            .lock()
            .unwrap()
            .remove(&text);
        return Err(err.to_string());
    }
    // ③ 到期检查：剪贴板仍是该密码则清空，最后从集合移除
    let secret = text;
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(ttl));
        // panic = abort 下线程内部须容错：读/写剪贴板失败静默放弃，仅清集合
        let unchanged = deskpet_os::clipboard::Clipboard::new()
            .ok()
            .and_then(|mut b| b.read_text().ok())
            .is_some_and(|cur| cur == secret);
        if unchanged && let Err(err) = deskpet_os::clipboard::copy_text("") {
            eprintln!("[passwords] clipboard clear failed: {err}");
        }
        app.state::<AppState>()
            .clipboard_secrets
            .lock()
            .unwrap()
            .remove(&secret);
    });
    Ok(())
}

/// 导出全部密码为加密备份 JSON（口令 PBKDF2 派生 + AES-256-GCM；前端拿不到明文密码）。
#[tauri::command]
pub fn export_passwords(app: AppHandle, passphrase: String) -> Result<String, String> {
    if passphrase.trim().is_empty() {
        return Err("口令不能为空".into());
    }
    let crypto = VaultCrypto::new(vault_key(&app)?);
    let state = app.state::<AppState>();
    let store = state.store.lock().unwrap();
    let mut entries = store.list_password_entries().map_err(|e| e.to_string())?;
    drop(store);
    for entry in &mut entries {
        if !entry.password_enc.is_empty() {
            match crypto.decrypt(&entry.password_enc) {
                Ok(plain) => entry.password = plain,
                Err(err) => eprintln!("[passwords] decrypt failed for {}: {err}", entry.title),
            }
        }
        // 导出文件只存明文：本机密文跨机无效，不带出
        entry.password_enc.clear();
        entry.secrets = decrypt_secret_fields(&crypto, entry);
        entry.secret_fields_enc.clear();
    }
    build_export(&entries, passphrase.trim()).map_err(|e| e.to_string())
}

/// 解析加密备份并导入（正确口令恢复、错误口令报错），返回导入条数。
#[tauri::command]
pub fn import_passwords(
    app: AppHandle,
    content: String,
    passphrase: String,
) -> Result<usize, String> {
    let crypto = VaultCrypto::new(vault_key(&app)?);
    let mut entries = parse_export(&content, passphrase.trim()).map_err(|e| e.to_string())?;
    for entry in &mut entries {
        // 用本机密钥重新加密明文（源机器密钥与本机不同）；保留原 id/时间便于本机恢复覆盖
        entry.password_enc = if entry.password.is_empty() {
            String::new()
        } else {
            crypto.encrypt(&entry.password).map_err(|e| e.to_string())?
        };
        entry.secret_fields_enc = encrypt_secret_fields(&crypto, &entry.secrets)?;
        entry.password.clear();
        entry.secrets.clear();
    }
    let state = app.state::<AppState>();
    state
        .store
        .lock()
        .unwrap()
        .upsert_password_entries_batch(&entries)
        .map_err(|e| e.to_string())
}

/// 导入 Chrome/Edge 导出的密码 CSV（分类记为 "Imported"），返回导入条数。
#[tauri::command]
pub fn import_passwords_csv(app: AppHandle, content: String) -> Result<usize, String> {
    let crypto = VaultCrypto::new(vault_key(&app)?);
    let mut entries = parse_chrome_csv(&content).map_err(|e| e.to_string())?;
    for entry in &mut entries {
        if entry.password.is_empty() {
            continue;
        }
        entry.password_enc = crypto.encrypt(&entry.password).map_err(|e| e.to_string())?;
        entry.password.clear();
    }
    let state = app.state::<AppState>();
    state
        .store
        .lock()
        .unwrap()
        .upsert_password_entries_batch(&entries)
        .map_err(|e| e.to_string())
}

/// 读取用户通过文件对话框选择的导入文件（lenience：仅信任用户主动选择的路径）。
#[tauri::command]
pub fn read_password_import_file(path: String) -> Result<String, String> {
    let p = Path::new(&path);
    let meta = std::fs::metadata(p).map_err(|e| e.to_string())?;
    if meta.len() > IMPORT_MAX_BYTES {
        return Err("导入文件过大".into());
    }
    std::fs::read_to_string(p).map_err(|e| e.to_string())
}

/// 将加密备份写到用户通过保存对话框选择的路径。
#[tauri::command]
pub fn write_password_export_file(path: String, content: String) -> Result<(), String> {
    if let Some(parent) = Path::new(&path).parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    std::fs::write(&path, content).map_err(|e| e.to_string())
}
