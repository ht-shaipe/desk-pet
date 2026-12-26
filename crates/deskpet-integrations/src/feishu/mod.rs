//! 飞书开放平台适配器（中国大陆飞书 API）。
//!
//! 使用官方 `open.feishu.cn` 域名和任务 v2 接口；不依赖 Lark 域名或 Lark 专属配置。

mod auth;
mod client;
mod models;

pub use auth::FeishuAuth;
pub use client::{FEISHU_OPEN_API_BASE, FeishuClient};
pub use models::{
    CreateTaskRequest, FeishuTask, FeishuTaskPage, ListTasksOptions, TaskMember, TaskPatch,
    TaskTime,
};
