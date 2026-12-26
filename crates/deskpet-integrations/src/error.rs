use thiserror::Error;

/// 集成客户端对外统一返回的错误。
#[derive(Debug, Error)]
pub enum IntegrationError {
    #[error("HTTP 请求失败：{0}")]
    Http(#[from] reqwest::Error),
    #[error("服务端返回错误（{code}）：{message}")]
    Api { code: i64, message: String },
    #[error("服务端返回了无法识别的响应")]
    InvalidResponse,
    #[error("HTTP 请求失败，状态码：{status}")]
    HttpStatus { status: u16 },
    #[error("请求参数无效：{0}")]
    InvalidInput(String),
    #[error("当前飞书操作要求用户身份授权；tenant_access_token 不支持此操作")]
    UserAuthorizationRequired,
    #[error("本地访问凭证缓存锁异常")]
    CredentialCachePoisoned,
}

pub type Result<T> = std::result::Result<T, IntegrationError>;
