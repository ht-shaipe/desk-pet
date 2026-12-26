use std::{sync::Mutex, time::Duration, time::Instant};

use reqwest::{Client, Method, Response};
use serde::Deserialize;
use serde_json::Value;

use crate::{IntegrationError, Result};

use super::{
    auth::{FeishuAuth, FeishuAuthKind},
    models::{CreateTaskRequest, FeishuTask, FeishuTaskPage, ListTasksOptions, TaskPatch},
};

/// 中国大陆飞书开放平台 API 根地址。
pub const FEISHU_OPEN_API_BASE: &str = "https://open.feishu.cn/open-apis";
const TENANT_TOKEN_PATH: &str = "/auth/v3/tenant_access_token/internal";
const TASKS_PATH: &str = "/task/v2/tasks";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(20);
const TOKEN_REFRESH_MARGIN: Duration = Duration::from_secs(60);

/// 飞书任务 v2 API 客户端。
///
/// 客户端只负责网络协议，不持久化凭据；`tenant_access_token` 只缓存在进程内存，
/// `user_access_token` 由调用方按 OAuth 生命周期注入。HTTP 重定向关闭，避免授权头被转发。
pub struct FeishuClient {
    http: Client,
    auth: FeishuAuth,
    tenant_token: Mutex<Option<CachedToken>>,
}

struct CachedToken {
    value: String,
    refresh_after: Instant,
}

impl FeishuClient {
    pub fn new(auth: FeishuAuth) -> Result<Self> {
        let http = Client::builder()
            .timeout(REQUEST_TIMEOUT)
            .redirect(reqwest::redirect::Policy::none())
            .build()?;
        Ok(Self {
            http,
            auth,
            tenant_token: Mutex::new(None),
        })
    }

    /// 创建任务。飞书创建接口请求字段直接位于 JSON 顶层。
    pub async fn create_task(&self, request: &CreateTaskRequest) -> Result<FeishuTask> {
        request.validate()?;
        let response = self
            .authorized_request(Method::POST, format!("{TASKS_PATH}?user_id_type=open_id"))
            .await?
            .json(request)
            .send()
            .await?;
        let data = parse_data(response).await?;
        let task = data.get("task").cloned().unwrap_or(data);
        serde_json::from_value(task).map_err(|_| IntegrationError::InvalidResponse)
    }

    /// 获取任务详情。
    pub async fn get_task(&self, task_guid: &str) -> Result<FeishuTask> {
        validate_task_guid(task_guid)?;
        let response = self
            .authorized_request(
                Method::GET,
                format!("{TASKS_PATH}/{task_guid}?user_id_type=open_id"),
            )
            .await?
            .send()
            .await?;
        let data = parse_data(response).await?;
        let task = data.get("task").cloned().unwrap_or(data);
        serde_json::from_value(task).map_err(|_| IntegrationError::InvalidResponse)
    }

    /// 列取当前用户「我负责的」任务。飞书该列表接口要求 user_access_token。
    pub async fn list_tasks(&self, options: &ListTasksOptions) -> Result<FeishuTaskPage> {
        if !self.auth.is_user_authorized() {
            return Err(IntegrationError::UserAuthorizationRequired);
        }
        if let Some(page_size) = options.page_size
            && !(1..=100).contains(&page_size)
        {
            return Err(IntegrationError::InvalidInput(
                "page_size 必须在 1–100 之间".into(),
            ));
        }

        let token = self.access_token().await?;
        let mut query = vec![
            ("type", "my_tasks".to_string()),
            ("user_id_type", "open_id".to_string()),
        ];
        if let Some(page_size) = options.page_size {
            query.push(("page_size", page_size.to_string()));
        }
        if let Some(page_token) = &options.page_token {
            query.push(("page_token", page_token.clone()));
        }
        if let Some(completed) = options.completed {
            query.push(("completed", completed.to_string()));
        }
        let response = self
            .http
            .get(format!("{FEISHU_OPEN_API_BASE}{TASKS_PATH}"))
            .bearer_auth(token)
            .query(&query)
            .send()
            .await?;
        let data = parse_data(response).await?;
        let tasks = data
            .get("tasks")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .map(|task| serde_json::from_value(task).map_err(|_| IntegrationError::InvalidResponse))
            .collect::<Result<Vec<_>>>()?;

        Ok(FeishuTaskPage {
            tasks,
            page_token: data
                .get("page_token")
                .and_then(Value::as_str)
                .map(str::to_owned),
            has_more: data
                .get("has_more")
                .and_then(Value::as_bool)
                .unwrap_or(false),
        })
    }

    /// 更新任务。仅对 `TaskPatch` 中明确指定的字段发起更新；嵌套 `None` 表示清空。
    pub async fn update_task(&self, task_guid: &str, patch: TaskPatch) -> Result<()> {
        validate_task_guid(task_guid)?;
        let body = patch.into_body()?;
        let response = self
            .authorized_request(
                Method::PATCH,
                format!("{TASKS_PATH}/{task_guid}?user_id_type=open_id"),
            )
            .await?
            .json(&body)
            .send()
            .await?;
        parse_data(response).await.map(|_| ())
    }

    /// 删除任务。飞书删除后不能再获取该任务。
    pub async fn delete_task(&self, task_guid: &str) -> Result<()> {
        validate_task_guid(task_guid)?;
        let response = self
            .authorized_request(
                Method::DELETE,
                format!("{TASKS_PATH}/{task_guid}?user_id_type=open_id"),
            )
            .await?
            .send()
            .await?;
        parse_data(response).await.map(|_| ())
    }

    async fn authorized_request(
        &self,
        method: Method,
        path_and_query: String,
    ) -> Result<reqwest::RequestBuilder> {
        let token = self.access_token().await?;
        Ok(self
            .http
            .request(method, format!("{FEISHU_OPEN_API_BASE}{path_and_query}"))
            .bearer_auth(token))
    }

    async fn access_token(&self) -> Result<String> {
        match &self.auth.kind {
            FeishuAuthKind::UserAccessToken(token) => Ok(token.clone()),
            FeishuAuthKind::App { app_id, app_secret } => {
                if let Some(token) = self
                    .tenant_token
                    .lock()
                    .map_err(|_| IntegrationError::CredentialCachePoisoned)?
                    .as_ref()
                    .filter(|cached| cached.refresh_after > Instant::now())
                    .map(|cached| cached.value.clone())
                {
                    return Ok(token);
                }

                let response = self
                    .http
                    .post(format!("{FEISHU_OPEN_API_BASE}{TENANT_TOKEN_PATH}"))
                    .json(&serde_json::json!({
                        "app_id": app_id,
                        "app_secret": app_secret,
                    }))
                    .send()
                    .await?;
                let status = response.status();
                let token_response: TenantTokenResponse =
                    response
                        .json()
                        .await
                        .map_err(|_| IntegrationError::HttpStatus {
                            status: status.as_u16(),
                        })?;
                if token_response.code != 0 {
                    return Err(IntegrationError::Api {
                        code: token_response.code,
                        message: token_response.msg,
                    });
                }
                if !status.is_success() || token_response.tenant_access_token.is_empty() {
                    return Err(IntegrationError::HttpStatus {
                        status: status.as_u16(),
                    });
                }

                let refresh_after = Instant::now()
                    .checked_add(Duration::from_secs(token_response.expire))
                    .and_then(|expires| expires.checked_sub(TOKEN_REFRESH_MARGIN))
                    .unwrap_or_else(Instant::now);
                let value = token_response.tenant_access_token;
                *self
                    .tenant_token
                    .lock()
                    .map_err(|_| IntegrationError::CredentialCachePoisoned)? = Some(CachedToken {
                    value: value.clone(),
                    refresh_after,
                });
                Ok(value)
            }
        }
    }
}

#[derive(Deserialize)]
struct TenantTokenResponse {
    #[serde(default)]
    code: i64,
    #[serde(default)]
    msg: String,
    #[serde(default)]
    tenant_access_token: String,
    #[serde(default)]
    expire: u64,
}

#[derive(Deserialize)]
struct FeishuEnvelope {
    code: i64,
    #[serde(default)]
    msg: String,
    #[serde(default)]
    data: Value,
}

async fn parse_data(response: Response) -> Result<Value> {
    let status = response.status();
    let envelope: FeishuEnvelope =
        response
            .json()
            .await
            .map_err(|_| IntegrationError::HttpStatus {
                status: status.as_u16(),
            })?;
    if envelope.code != 0 {
        return Err(IntegrationError::Api {
            code: envelope.code,
            message: envelope.msg,
        });
    }
    if !status.is_success() {
        return Err(IntegrationError::HttpStatus {
            status: status.as_u16(),
        });
    }
    Ok(envelope.data)
}

fn validate_task_guid(task_guid: &str) -> Result<()> {
    if task_guid.is_empty()
        || task_guid.len() > 100
        || !task_guid
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
    {
        return Err(IntegrationError::InvalidInput(
            "task_guid 不能为空，且只能包含 ASCII 字母、数字和连字符".into(),
        ));
    }
    Ok(())
}
