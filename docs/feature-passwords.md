# 密码保险箱（Passwords）

面板顶级导航「密码」tab：本地机密信息管理器。条目 CRUD、六种类型（网站/服务器/数据库/支付/
私密笔记/WiFi）、分类、搜索、密码生成器、复制自动清剪贴板、加密导入/导出备份、Chrome/Edge
CSV 导入。

## 功能概述

- **条目管理**：标题、类型、分类、备注、收藏；关键字搜索 + 类型/分类双筛选（前端本地过滤，
  搜索覆盖 extra 字段与备注）。
- **条目类型**（注册表 `src/components/password/kinds.ts`，对话框与列表渲染共用）：

| kind | 字段（🔒=加密存储） |
| --- | --- |
| `website` 网站 | 用户名、密码🔒、URL |
| `server` 服务器 | 主机/IP、端口、用户名、密码🔒 |
| `database` 数据库 | 数据库类型（MySQL/PostgreSQL/Redis/MongoDB/SQL Server/SQLite/Other）、主机、端口、库名、用户名、密码🔒 |
| `payment` 支付 | 平台/发卡行、持卡人、卡号🔒、有效期、CVV🔒 |
| `note` 私密笔记 | 机密内容（恢复码/密钥）🔒、明文正文（备注） |
| `wifi` WiFi | SSID、加密方式（WPA2/WPA3/WPA2-WPA3/WEP/Open）、密码🔒 |

- **类型专属字段存储**：明文字段（host/port/db_name/ssid 等）存 `password_entry.extra`
  （JSON 对象字符串，前端序列化）；敏感字段（卡号/CVV）存 `secret_fields_enc`
  （AES-256-GCM 加密的 JSON 对象，命令层加解密，store 透传密文）。
- **密码生成器**：纯前端组件（`src/components/password/PasswordGenerator.vue`），长度 8–64 可调，
  小写/大写/数字/符号字符集可勾选，可排除易混淆字符（`0O1lI|`），`crypto.getRandomValues`
  拒绝采样保证均匀分布。
- **复制机密**：经专用命令 `copy_password_secret`，**不进入剪贴板历史**；默认 20 秒后若剪贴板
  内容未变则自动清空（期间用户复制了其他内容则不清）。列表掩码显示（卡号仅末 4 位）。
- **备份**：导出/导入为用户口令加密的 JSON（真加密）；Chrome/Edge 导出的密码 CSV 可直接导入
  （分类记为 `Imported`，类型为 `website`）。

## 安全模型（如实说明）

### 本地存储 = 轻量混淆（不是安全加密）

- 敏感字段加密：`password`（→ `password_enc`）与卡号/CVV 等额外敏感字段
  （→ `secret_fields_enc`）均为 AES-256-GCM，密文 `base64(nonce || ciphertext+tag)` 存于
  SQLite `password_entry`。
- 其余字段（标题/用户名/URL/备注/分类/extra 明文字段）**明文存储**，以支持搜索。
- 密钥为首次运行时生成的 32 字节随机数，**明文存于 `app_data_dir/vault.key`**。
- **边界**：密钥与 DB 同机同目录，本机恶意进程或拷贝整机数据可还原机密。这是「防君子不防小人」
  的既定取舍，UI 与文档均如实说明，不得宣传为安全加密存储。

### 导出文件 = 真加密

- 用户输入导出口令 → PBKDF2-HMAC-SHA256（210,000 迭代，16 字节随机盐，手写实现规避
  sha2 0.10/0.11 生态版本分叉）派生密钥 → AES-256-GCM 加密全部条目 JSON。
- 错误口令时 GCM 校验失败，返回明确报错；口令丢失无法恢复。
- 导出格式（`deskpet-store/src/vault.rs` 的 `VaultExport`，version=1）：

```json
{
  "version": 1,
  "kdf": "pbkdf2-sha256",
  "iterations": 210000,
  "salt": "<base64 16B>",
  "nonce": "<base64 12B>",
  "data": "<base64 AES-256-GCM 密文>"
}
```

- 导出文件只存明文机密（本机密文跨机无效，不导出）；导入时用本机密钥重新加密入库。
- **向后兼容**：导出格式 version 保持 1。旧版本备份（无 `kind`/`extra`/`secrets` 字段）导入后
  `kind` 归 `website`；新备份导入旧版本应用则丢弃新字段（serde 忽略未知字段，不报错）。

### upsert 契约（password 与 secrets 语义不同）

- `password`：空 → 保留原密文（show-password 编辑场景，未改密码不重加密）。
- `secrets`：**全量期望状态**。前端编辑态始终持有 `list_passwords` 返回的完整解密 map，
  非空 → 整体重加密覆盖 `secret_fields_enc`；为空 → 清空 `secret_fields_enc`。
  （「清空全部敏感字段」与「未编辑」由前端全量发送区分，无歧义。）

### 剪贴板

- `copy_password_secret(text, ttl_ms)` 流程：① 文本先加入 `AppState.clipboard_secrets`
  （必须先于复制，否则 1s 轮询可能抢先入历史）→ ② 复制到系统剪贴板 → ③ spawn 线程 sleep(ttl)
  后读剪贴板，仍等于该密码则清空，最后从集合移除。
- 剪贴板轮询（`clipboard_cmds.rs::start_poll`）文本捕获命中 `clipboard_secrets` 集合时直接
  `continue`：不进历史、不落库、不广播。轮询**不做**过期清理——到期瞬间剪贴板可能尚未被
  TTL 线程清空，提前摘除会让密码泄露进历史；过期清理由 TTL 线程统一负责。

## CSV 兼容说明

Chrome/Edge「导出密码」生成的 CSV（列：`name,url,username,password[,note]`）可直接导入：

- 手写最小引号状态机解析：支持引号内逗号/换行、`""` 转义、CRLF、表头行自动跳过（按
  `name,url` 列名特征识别，无表头也可）。
- 导入文件限 16MB；分类统一记为 `Imported`（后端常量，i18n 无法介入）。

## 相关代码

| 层 | 位置 |
| --- | --- |
| 加密/派生/CSV/导出格式 | `crates/deskpet-store/src/vault.rs`（纯函数 + 单元测试） |
| 模型 | `crates/deskpet-store/src/models.rs` 的 `PasswordEntry` |
| 存储 | `crates/deskpet-store/src/store.rs`（`password_entry` 表 + CRUD，store 层只读写密文） |
| 命令 | `src-tauri/src/tauri_cmds/password_cmds.rs`（密钥 load-or-create + 全部命令 + secrets 加解密） |
| 剪贴板跳过 | `src-tauri/src/tauri_cmds/clipboard_cmds.rs`（`start_poll`） |
| 前端 | `src/views/Passwords.vue`、`src/components/password/kinds.ts`（类型注册表）、`src/components/password/PasswordGenerator.vue`、`src/api/passwords.ts` |
