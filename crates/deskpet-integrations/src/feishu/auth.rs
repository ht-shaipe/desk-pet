use crate::{IntegrationError, Result};

/// 飞书 API 的凭据来源。
///
/// 凭据字段不公开、不实现 `Debug`，避免意外格式化输出 App Secret 或 access token。
pub struct FeishuAuth {
    pub(super) kind: FeishuAuthKind,
}

pub(super) enum FeishuAuthKind {
    App { app_id: String, app_secret: String },
    UserAccessToken(String),
}

impl FeishuAuth {
    /// 使用飞书企业自建应用身份。客户端会在内存中获取并缓存 tenant_access_token。
    pub fn app(app_id: impl Into<String>, app_secret: impl Into<String>) -> Result<Self> {
        let app_id = app_id.into();
        let app_secret = app_secret.into();
        if app_id.trim().is_empty() || app_secret.trim().is_empty() {
            return Err(IntegrationError::InvalidInput(
                "飞书 App ID 和 App Secret 不能为空".into(),
            ));
        }
        Ok(Self {
            kind: FeishuAuthKind::App { app_id, app_secret },
        })
    }

    /// 使用飞书 OAuth 流程取得的 user_access_token。
    ///
    /// 当前 crate 不负责 OAuth 登录页与 refresh_token 持久化；调用方需提供有效 token。
    pub fn user_access_token(token: impl Into<String>) -> Result<Self> {
        let token = token.into();
        if token.trim().is_empty() {
            return Err(IntegrationError::InvalidInput(
                "飞书 user_access_token 不能为空".into(),
            ));
        }
        Ok(Self {
            kind: FeishuAuthKind::UserAccessToken(token),
        })
    }

    pub(super) fn is_user_authorized(&self) -> bool {
        matches!(self.kind, FeishuAuthKind::UserAccessToken(_))
    }
}
