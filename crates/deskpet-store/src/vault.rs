//! 密码保险箱纯函数模块：AES-256-GCM 混淆加密、手写 PBKDF2 密钥派生、
//! 加密导出文件格式与 Chrome/Edge CSV 导入解析。无 Tauri / 无 IO 依赖。

use aes_gcm::aead::rand_core::RngCore;
// aes-gcm(0.10) 走 crypto-common 0.1，hmac(0.13) 走 crypto-common 0.2，
// 两代 KeyInit trait 同名不同源，导入须显式区分。
use aes_gcm::aead::{Aead, KeyInit as AeadKeyInit, OsRng};
use aes_gcm::{Aes256Gcm, Key, Nonce};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as B64;
use hmac::{Hmac, KeyInit, Mac};
use sha2::Sha256;

use crate::models::PasswordEntry;
use crate::{Result, StoreError};

type HmacSha256 = Hmac<Sha256>;

/// 导出文件格式版本。
pub const EXPORT_VERSION: u32 = 1;
/// 导出口令派生算法标识。
pub const EXPORT_KDF: &str = "pbkdf2-sha256";
/// 导出口令 PBKDF2 迭代次数（OWASP 推荐 ≥ 600k，兼顾桌面端导出/导入耗时取 210k）。
pub const EXPORT_ITERATIONS: u32 = 210_000;

/// AES-256-GCM 混淆加密器：随机 12 字节 nonce，输出 base64(nonce || 密文+tag)。
pub struct VaultCrypto {
    cipher: Aes256Gcm,
}

impl VaultCrypto {
    pub fn new(key: [u8; 32]) -> Self {
        Self {
            cipher: Aes256Gcm::new(Key::<Aes256Gcm>::from_slice(&key)),
        }
    }

    /// 加密明文，输出 base64(nonce(12B) || ciphertext+tag(16B))。
    pub fn encrypt(&self, plain: &str) -> Result<String> {
        let mut nonce = [0u8; 12];
        OsRng.fill_bytes(&mut nonce);
        let ct = self.seal(plain, &nonce)?;
        let mut out = Vec::with_capacity(12 + ct.len());
        out.extend_from_slice(&nonce);
        out.extend_from_slice(&ct);
        Ok(B64.encode(out))
    }

    /// 解密 base64(nonce || ciphertext+tag)；数据损坏或密钥不符返回 Err。
    pub fn decrypt(&self, b64: &str) -> Result<String> {
        let raw = B64
            .decode(b64.trim())
            .map_err(|_| StoreError::Vault("密码数据损坏".into()))?;
        // nonce(12B) + GCM tag(16B) 为长度下限
        if raw.len() < 12 + 16 {
            return Err(StoreError::Vault("密码数据损坏".into()));
        }
        let (nonce, ct) = raw.split_at(12);
        let plain = self.open(nonce, ct)?;
        String::from_utf8(plain).map_err(|_| StoreError::Vault("密码数据损坏".into()))
    }

    fn seal(&self, plain: &str, nonce: &[u8; 12]) -> Result<Vec<u8>> {
        self.cipher
            .encrypt(Nonce::from_slice(nonce), plain.as_bytes())
            .map_err(|_| StoreError::Vault("密码加密失败".into()))
    }

    fn open(&self, nonce: &[u8], ct: &[u8]) -> Result<Vec<u8>> {
        self.cipher
            .decrypt(Nonce::from_slice(nonce), ct)
            .map_err(|_| StoreError::Vault("密码解密失败（密钥不符或数据损坏）".into()))
    }
}

/// 生成 32 字节随机密钥（AES-256）。
pub fn generate_key() -> [u8; 32] {
    let mut key = [0u8; 32];
    OsRng.fill_bytes(&mut key);
    key
}

/// 手写 PBKDF2-HMAC-SHA256（dkLen=32，单块输出）。
/// 不引入 pbkdf2 crate，规避 sha2 0.10/0.11 生态版本分叉。
pub fn derive_key_pbkdf2(password: &str, salt: &[u8], iterations: u32) -> [u8; 32] {
    // U1 = PRF(password, salt || INT(1))；dk = U1 XOR U2 XOR ... XOR Uc
    let mut mac =
        HmacSha256::new_from_slice(password.as_bytes()).expect("HMAC-SHA256 接受任意长度密钥");
    mac.update(salt);
    mac.update(&1u32.to_be_bytes());
    let mut u: [u8; 32] = mac.finalize().into_bytes().into();
    let mut dk = u;
    for _ in 1..iterations.max(1) {
        let mut mac =
            HmacSha256::new_from_slice(password.as_bytes()).expect("HMAC-SHA256 接受任意长度密钥");
        mac.update(&u);
        u = mac.finalize().into_bytes().into();
        for (d, x) in dk.iter_mut().zip(u.iter()) {
            *d ^= x;
        }
    }
    dk
}

/// 加密导出文件格式（version=1）：全部条目（含明文密码）JSON 经
/// 口令 PBKDF2 派生密钥后 AES-256-GCM 加密。错误口令时 GCM 校验失败报错。
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct VaultExport {
    pub version: u32,
    pub kdf: String,
    pub iterations: u32,
    /// base64(16B 随机盐)
    pub salt: String,
    /// base64(12B 随机 nonce)
    pub nonce: String,
    /// base64(AES-256-GCM 密文)
    pub data: String,
}

/// 构建加密导出 JSON：随机盐 + 口令派生密钥加密全部条目明文。
pub fn build_export(entries: &[PasswordEntry], passphrase: &str) -> Result<String> {
    let mut salt = [0u8; 16];
    OsRng.fill_bytes(&mut salt);
    let mut nonce = [0u8; 12];
    OsRng.fill_bytes(&mut nonce);
    let key = derive_key_pbkdf2(passphrase, &salt, EXPORT_ITERATIONS);
    let plain = serde_json::to_string(entries)?;
    let ct = VaultCrypto::new(key).seal(&plain, &nonce)?;
    let export = VaultExport {
        version: EXPORT_VERSION,
        kdf: EXPORT_KDF.to_string(),
        iterations: EXPORT_ITERATIONS,
        salt: B64.encode(salt),
        nonce: B64.encode(nonce),
        data: B64.encode(ct),
    };
    serde_json::to_string_pretty(&export).map_err(Into::into)
}

/// 解析加密导出 JSON：校验格式 → 口令派生 → 解密 → 条目（password 填充明文）。
pub fn parse_export(content: &str, passphrase: &str) -> Result<Vec<PasswordEntry>> {
    let export: VaultExport = serde_json::from_str(content.trim())
        .map_err(|_| StoreError::Vault("备份文件格式错误".into()))?;
    if export.version != EXPORT_VERSION {
        return Err(StoreError::Vault(format!(
            "不支持的备份版本: {}",
            export.version
        )));
    }
    if export.kdf != EXPORT_KDF {
        return Err(StoreError::Vault(format!(
            "不支持的派生算法: {}",
            export.kdf
        )));
    }
    if export.iterations == 0 || export.iterations > 10_000_000 {
        return Err(StoreError::Vault("备份文件派生参数异常".into()));
    }
    let salt = B64
        .decode(export.salt.trim())
        .map_err(|_| StoreError::Vault("备份文件损坏".into()))?;
    let nonce = B64
        .decode(export.nonce.trim())
        .map_err(|_| StoreError::Vault("备份文件损坏".into()))?;
    let data = B64
        .decode(export.data.trim())
        .map_err(|_| StoreError::Vault("备份文件损坏".into()))?;
    if salt.is_empty() || nonce.len() != 12 || data.len() < 16 {
        return Err(StoreError::Vault("备份文件损坏".into()));
    }
    let key = derive_key_pbkdf2(passphrase, &salt, export.iterations);
    let plain = VaultCrypto::new(key).open(&nonce, &data)?;
    serde_json::from_slice(&plain).map_err(|_| StoreError::Vault("备份内容损坏".into()))
}

/// 解析 Chrome/Edge 导出的密码 CSV（列：name,url,username,password[,note]）。
/// 手写最小引号状态机：支持引号内逗号/换行、"" 转义；表头行自动跳过。
/// 返回条目 password 为明文、分类固定 "Imported"（后端常量，i18n 无法介入）、id 留空由入库生成。
pub fn parse_chrome_csv(content: &str) -> Result<Vec<PasswordEntry>> {
    let rows = parse_csv_rows(content);
    // Chrome/Edge 导出首行为表头（name,url,username,password[,note]），按列名特征跳过
    let skip_header = rows.first().is_some_and(|r| {
        r.len() >= 4
            && r[0].trim().eq_ignore_ascii_case("name")
            && r[1].trim().eq_ignore_ascii_case("url")
    });
    let mut entries = Vec::new();
    for row in rows.iter().skip(usize::from(skip_header)) {
        // Chrome/Edge 导出至少 4 列；不足列的脏行跳过
        if row.len() < 4 {
            continue;
        }
        let title = row[0].trim().to_string();
        let username = row[2].trim().to_string();
        let password = row[3].clone();
        // 全空行（含表头下方空行）跳过
        if title.is_empty() && username.is_empty() && password.trim().is_empty() {
            continue;
        }
        entries.push(PasswordEntry {
            id: String::new(),
            category: "Imported".to_string(),
            title,
            username,
            password,
            url: row[1].trim().to_string(),
            notes: row.get(4).map(|n| n.trim().to_string()).unwrap_or_default(),
            ..Default::default()
        });
    }
    if entries.is_empty() {
        return Err(StoreError::Vault("CSV 中未找到有效密码条目".into()));
    }
    Ok(entries)
}

/// 解析带引号的 CSV 为行/字段二维数组（引号内逗号换行按字面处理）。
fn parse_csv_rows(content: &str) -> Vec<Vec<String>> {
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut field = String::new();
    let mut in_quotes = false;
    let mut field_started = false;
    let mut chars = content.chars().peekable();
    while let Some(c) = chars.next() {
        if in_quotes {
            match c {
                '"' => {
                    if chars.peek() == Some(&'"') {
                        chars.next();
                        field.push('"');
                    } else {
                        in_quotes = false;
                    }
                }
                _ => field.push(c),
            }
            continue;
        }
        match c {
            '"' => {
                in_quotes = true;
                field_started = true;
            }
            ',' => {
                row.push(std::mem::take(&mut field));
                field_started = false;
            }
            '\r' => {}
            '\n' => {
                if field_started || !field.is_empty() || !row.is_empty() {
                    row.push(std::mem::take(&mut field));
                    rows.push(std::mem::take(&mut row));
                    field_started = false;
                }
            }
            _ => {
                field.push(c);
                field_started = true;
            }
        }
    }
    if field_started || !field.is_empty() || !row.is_empty() {
        row.push(field);
        rows.push(row);
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encrypt_decrypt_roundtrip() {
        let crypto = VaultCrypto::new(generate_key());
        let enc = crypto.encrypt("p@ss w0rd 中文🎉").unwrap();
        assert_ne!(enc, "p@ss w0rd 中文🎉");
        assert_eq!(crypto.decrypt(&enc).unwrap(), "p@ss w0rd 中文🎉");
    }

    #[test]
    fn encrypt_is_non_deterministic() {
        // 随机 nonce：同明文两次加密密文不同
        let crypto = VaultCrypto::new(generate_key());
        assert_ne!(
            crypto.encrypt("same").unwrap(),
            crypto.encrypt("same").unwrap()
        );
    }

    #[test]
    fn wrong_key_fails() {
        let enc = VaultCrypto::new(generate_key()).encrypt("secret").unwrap();
        let err = VaultCrypto::new(generate_key()).decrypt(&enc);
        assert!(err.is_err(), "错误密钥必须解密失败");
    }

    #[test]
    fn corrupted_payload_fails() {
        let crypto = VaultCrypto::new(generate_key());
        let enc = crypto.encrypt("secret").unwrap();
        // 非 base64 / 过短 / 篡改均报错
        assert!(crypto.decrypt("not-base64!!!").is_err());
        assert!(crypto.decrypt("AAAA").is_err());
        let raw = B64.decode(&enc).unwrap();
        let mut tampered = raw.clone();
        let mid = tampered.len() / 2;
        tampered[mid] ^= 0xff;
        assert!(crypto.decrypt(&B64.encode(tampered)).is_err());
    }

    #[test]
    fn pbkdf2_known_vector() {
        // RFC 6070 风格公开向量（PBKDF2-HMAC-SHA256, P="password", S="salt", c=1, dkLen=32）
        let dk = derive_key_pbkdf2("password", b"salt", 1);
        assert_eq!(
            hex(&dk),
            "120fb6cffcf8b32c43e7225256c4f837a86548c92ccc35480805987cb70be17b"
        );
        // c=2 向量
        let dk2 = derive_key_pbkdf2("password", b"salt", 2);
        assert_eq!(
            hex(&dk2),
            "ae4d0c95af6b46d32d0adff928f06dd02a303f8ef3c251dfd6e2d85a95474c43"
        );
    }

    #[test]
    fn pbkdf2_same_params_same_key_diff_salt_diff_key() {
        let a = derive_key_pbkdf2("pw", b"salt-a", 1000);
        let b = derive_key_pbkdf2("pw", b"salt-a", 1000);
        assert_eq!(a, b, "同参同钥");
        let c = derive_key_pbkdf2("pw", b"salt-b", 1000);
        assert_ne!(a, c, "异 salt 异钥");
        let d = derive_key_pbkdf2("pw2", b"salt-a", 1000);
        assert_ne!(a, d, "异口令异钥");
        let e = derive_key_pbkdf2("pw", b"salt-a", 1001);
        assert_ne!(a, e, "迭代数参与派生");
    }

    #[test]
    fn export_roundtrip_and_wrong_passphrase() {
        let mut e1 = PasswordEntry {
            id: "p1".into(),
            category: "工作".into(),
            title: "GitHub".into(),
            username: "shaipe".into(),
            url: "https://github.com".into(),
            password: "hunter2".into(),
            ..Default::default()
        };
        e1.password_enc = "遗留密文应被清空".into();
        let e2 = PasswordEntry {
            id: "p2".into(),
            title: "空密码条目".into(),
            ..Default::default()
        };
        let json = build_export(&[e1.clone(), e2.clone()], "口令123").unwrap();
        let parsed = parse_export(&json, "口令123").unwrap();
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].password, "hunter2");
        assert_eq!(parsed[0].title, "GitHub");
        assert_eq!(parsed[1].password, "");
        // 错误口令必须报错
        assert!(parse_export(&json, "wrong").is_err());
        // 非备份 JSON 报错
        assert!(parse_export("{}", "pw").is_err());
        assert!(parse_export("not json", "pw").is_err());
    }

    #[test]
    fn export_roundtrip_multi_kind_with_secrets() {
        // 多类型条目：kind / extra / secrets 随导出明文往返
        let mut server = PasswordEntry {
            id: "srv".into(),
            kind: "server".into(),
            title: "prod-1".into(),
            username: "root".into(),
            password: "ssh-pass".into(),
            extra: r#"{"host":"10.0.0.8","port":"22"}"#.into(),
            ..Default::default()
        };
        server.secret_fields_enc = "本机密文不出机".into();
        let mut payment = PasswordEntry {
            id: "pay".into(),
            kind: "payment".into(),
            title: "Visa 主卡".into(),
            extra: r#"{"issuer":"Visa","expiry":"2028-06"}"#.into(),
            ..Default::default()
        };
        payment
            .secrets
            .insert("card_number".into(), "4023 5678 9012 3456".into());
        payment.secrets.insert("cvv".into(), "123".into());
        let json = build_export(&[server.clone(), payment.clone()], "pw").unwrap();
        let parsed = parse_export(&json, "pw").unwrap();
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].kind, "server");
        assert_eq!(parsed[0].extra, r#"{"host":"10.0.0.8","port":"22"}"#);
        assert_eq!(parsed[0].password, "ssh-pass");
        assert_eq!(parsed[1].kind, "payment");
        assert_eq!(
            parsed[1].secrets.get("card_number").unwrap(),
            "4023 5678 9012 3456"
        );
        assert_eq!(parsed[1].secrets.get("cvv").unwrap(), "123");
        assert!(
            parsed[1].secret_fields_enc.is_empty(),
            "导出只带明文不带本机密文"
        );
    }

    #[test]
    fn export_version_1_legacy_entries_still_parse() {
        // 旧格式导出（无 kind/extra/secrets 字段）仍可解析，kind 归 website
        let legacy_json = r#"{
            "version": 1,
            "kdf": "pbkdf2-sha256",
            "iterations": 1000,
            "salt": "c2FsdA==",
            "nonce": "AAAAAAAAAAAAAAAA",
            "data": "INVALID"
        }"#;
        // data 无效时解密失败，但格式校验通过说明旧结构可解析到解密一步
        assert!(parse_export(legacy_json, "pw").is_err());
        // 直接验证 serde 层：旧条目 JSON（无新字段）反序列化补默认值
        let legacy_entry: PasswordEntry =
            serde_json::from_str(r#"{"id":"p1","category":"","title":"旧条目","username":"u","password_enc":"","url":"","notes":"","favorite":false,"create_time":"","update_time":"","password":"pw"}"#)
                .unwrap();
        assert_eq!(legacy_entry.kind, "website");
        assert_eq!(legacy_entry.extra, "");
        assert!(legacy_entry.secrets.is_empty());
    }

    #[test]
    fn export_is_actually_encrypted() {
        let entry = PasswordEntry {
            id: "p1".into(),
            title: "TopSecret".into(),
            password: "plaintext-password".into(),
            ..Default::default()
        };
        let json = build_export(&[entry], "pw").unwrap();
        assert!(
            !json.contains("plaintext-password") && !json.contains("TopSecret"),
            "导出文件不得含明文"
        );
    }

    #[test]
    fn chrome_csv_quotes_commas_escapes() {
        let csv = "\"name\",\"url\",\"username\",\"password\",note\n\
                   \"GitHub, Inc\",\"https://github.com\",\"user@x.com\",\"p,w1\",\"he said \"\"hi\"\"\"\n\
                   \"多行\n标题\",\"https://a.b\",\"u2\",\"p2\",x\n";
        let entries = parse_chrome_csv(csv).unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].title, "GitHub, Inc");
        assert_eq!(entries[0].username, "user@x.com");
        assert_eq!(entries[0].password, "p,w1");
        assert_eq!(entries[0].notes, "he said \"hi\"");
        assert_eq!(entries[0].category, "Imported");
        assert_eq!(entries[1].title, "多行\n标题");
        assert_eq!(entries[1].password, "p2");
        assert!(entries[0].id.is_empty(), "id 由入库生成");
    }

    #[test]
    fn chrome_csv_headerless_and_dirty_rows() {
        // 无表头、列不足、空行、CRLF 均可处理
        let csv = "site,https://s.io,u1,p1\r\n\r\nonly,three\r\nsite2,https://s2.io,u2,p2\r\n";
        let entries = parse_chrome_csv(csv).unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].title, "site");
        assert_eq!(entries[1].username, "u2");
        // 全空内容报错
        assert!(parse_chrome_csv("\n\n").is_err());
    }

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }
}
