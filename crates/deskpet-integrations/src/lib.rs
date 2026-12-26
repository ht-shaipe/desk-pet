//! 外部服务集成边界。
//!
//! 本 crate 不依赖 Tauri、SQLite 或具体 UI。命令层负责凭据来源与本地数据编排，
//! provider 模块负责目标服务的鉴权、HTTP 契约和响应类型。

pub mod error;
pub mod feishu;

pub use error::{IntegrationError, Result};
