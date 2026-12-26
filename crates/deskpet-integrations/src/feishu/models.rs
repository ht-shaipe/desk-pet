use crate::{IntegrationError, Result};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

/// 飞书任务时间。`timestamp_ms` 在飞书 JSON 中按毫秒时间戳字符串传输。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskTime {
    #[serde(rename = "timestamp", with = "timestamp_ms")]
    pub timestamp_ms: i64,
    #[serde(default)]
    pub is_all_day: bool,
}

impl TaskTime {
    pub fn new(timestamp_ms: i64, is_all_day: bool) -> Result<Self> {
        if timestamp_ms < 0 {
            return Err(IntegrationError::InvalidInput(
                "飞书任务时间戳不能为负数".into(),
            ));
        }
        Ok(Self {
            timestamp_ms,
            is_all_day,
        })
    }
}

/// 任务成员。`role` 通常为 `assignee`（负责人）或 `follower`（关注人）。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskMember {
    pub id: String,
    #[serde(rename = "type")]
    pub member_type: String,
    pub role: String,
}

/// 创建飞书任务的请求体；字段直接位于 JSON 顶层（飞书创建接口不使用 `task` 包裹）。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreateTaskRequest {
    pub summary: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start: Option<TaskTime>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub due: Option<TaskTime>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub completed_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub members: Option<Vec<TaskMember>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub client_token: Option<String>,
}

impl CreateTaskRequest {
    pub fn new(summary: impl Into<String>) -> Self {
        Self {
            summary: summary.into(),
            ..Self::default()
        }
    }

    pub(super) fn validate(&self) -> Result<()> {
        validate_text("任务标题", &self.summary, true)?;
        if let Some(description) = &self.description {
            validate_text("任务描述", description, false)?;
        }
        validate_times(self.start.as_ref(), self.due.as_ref())?;
        if let Some(completed_at) = &self.completed_at
            && completed_at
                .parse::<i64>()
                .map_or(true, |timestamp| timestamp < 0)
        {
            return Err(IntegrationError::InvalidInput(
                "completed_at 必须是非负毫秒时间戳字符串".into(),
            ));
        }
        if let Some(token) = &self.client_token
            && !(10..=100).contains(&token.len())
        {
            return Err(IntegrationError::InvalidInput(
                "client_token 长度必须为 10–100 个字节".into(),
            ));
        }
        Ok(())
    }
}

/// 查询飞书「我负责的」任务时的分页条件。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ListTasksOptions {
    pub page_size: Option<u8>,
    pub page_token: Option<String>,
    pub completed: Option<bool>,
}

/// 飞书任务 v2 响应字段的最小稳定投影；未建模的远端字段会被忽略。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FeishuTask {
    #[serde(default)]
    pub guid: String,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub start: Option<TaskTime>,
    #[serde(default)]
    pub due: Option<TaskTime>,
    #[serde(default)]
    pub completed_at: Option<String>,
    #[serde(default)]
    pub create_time: Option<String>,
    #[serde(default)]
    pub update_time: Option<String>,
}

impl FeishuTask {
    pub fn is_completed(&self) -> bool {
        self.completed_at
            .as_deref()
            .is_some_and(|value| !value.is_empty() && value != "0")
    }
}

/// 飞书任务列表页。列表 API 当前只支持以用户身份读取「我负责的」任务。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FeishuTaskPage {
    pub tasks: Vec<FeishuTask>,
    pub page_token: Option<String>,
    pub has_more: bool,
}

/// 更新请求使用双层 Option 表示「不改」与「清空」的区别：
/// `None` = 不修改；`Some(None)` = 显式清空；`Some(Some(value))` = 设为值。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TaskPatch {
    pub summary: Option<String>,
    pub description: Option<Option<String>>,
    pub start: Option<Option<TaskTime>>,
    pub due: Option<Option<TaskTime>>,
    /// `Some(0)` 恢复未完成；正时间戳表示完成时刻。
    pub completed_at_ms: Option<i64>,
}

impl TaskPatch {
    pub(super) fn into_body(self) -> Result<Value> {
        validate_times(
            self.start.as_ref().and_then(Option::as_ref),
            self.due.as_ref().and_then(Option::as_ref),
        )?;
        let TaskPatch {
            summary,
            description,
            start,
            due,
            completed_at_ms,
        } = self;
        let mut task = Map::new();
        let mut update_fields = Vec::new();

        if let Some(summary) = summary {
            validate_text("任务标题", &summary, true)?;
            task.insert("summary".into(), Value::String(summary));
            update_fields.push("summary");
        }
        if let Some(description) = description {
            if let Some(value) = &description {
                validate_text("任务描述", value, false)?;
            }
            task.insert(
                "description".into(),
                description.map_or(Value::Null, Value::String),
            );
            update_fields.push("description");
        }
        if let Some(start) = start {
            task.insert(
                "start".into(),
                start.map_or(Value::Null, |value| json!(value)),
            );
            update_fields.push("start");
        }
        if let Some(due) = due {
            task.insert("due".into(), due.map_or(Value::Null, |value| json!(value)));
            update_fields.push("due");
        }
        if let Some(completed_at_ms) = completed_at_ms {
            if completed_at_ms < 0 {
                return Err(IntegrationError::InvalidInput(
                    "completed_at_ms 不能为负数".into(),
                ));
            }
            task.insert(
                "completed_at".into(),
                Value::String(completed_at_ms.to_string()),
            );
            update_fields.push("completed_at");
        }

        if update_fields.is_empty() {
            return Err(IntegrationError::InvalidInput(
                "至少需要提供一个要更新的任务字段".into(),
            ));
        }

        Ok(json!({ "task": task, "update_fields": update_fields }))
    }
}

fn validate_text(label: &str, value: &str, required: bool) -> Result<()> {
    if required && value.trim().is_empty() {
        return Err(IntegrationError::InvalidInput(format!("{label}不能为空")));
    }
    if value.len() > 3000 {
        return Err(IntegrationError::InvalidInput(format!(
            "{label}不能超过 3000 个 UTF-8 字节"
        )));
    }
    Ok(())
}

fn validate_times(start: Option<&TaskTime>, due: Option<&TaskTime>) -> Result<()> {
    if start
        .into_iter()
        .chain(due)
        .any(|time| time.timestamp_ms < 0)
    {
        return Err(IntegrationError::InvalidInput(
            "飞书任务时间戳不能为负数".into(),
        ));
    }
    if let (Some(start), Some(due)) = (start, due) {
        if start.timestamp_ms > due.timestamp_ms {
            return Err(IntegrationError::InvalidInput(
                "任务开始时间不能晚于截止时间".into(),
            ));
        }
        if start.is_all_day != due.is_all_day {
            return Err(IntegrationError::InvalidInput(
                "开始时间与截止时间的全天属性必须一致".into(),
            ));
        }
    }
    Ok(())
}

mod timestamp_ms {
    use serde::{Deserialize, Deserializer, Serializer, de};

    pub fn serialize<S>(value: &i64, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(&value.to_string())
    }

    pub fn deserialize<'de, D>(deserializer: D) -> Result<i64, D::Error>
    where
        D: Deserializer<'de>,
    {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Timestamp {
            String(String),
            Number(i64),
        }

        match Timestamp::deserialize(deserializer)? {
            Timestamp::String(value) => value.parse().map_err(de::Error::custom),
            Timestamp::Number(value) => Ok(value),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn create_request_uses_feishu_top_level_wire_shape() {
        let mut request = CreateTaskRequest::new("写周报");
        request.start = Some(TaskTime::new(1_766_764_800_000, true).unwrap());
        request.due = Some(TaskTime::new(1_766_851_200_000, true).unwrap());
        let value = serde_json::to_value(request).unwrap();

        assert_eq!(value["summary"], "写周报");
        assert_eq!(value["start"]["timestamp"], "1766764800000");
        assert_eq!(value["start"]["is_all_day"], true);
        assert!(value.get("task").is_none());
    }

    #[test]
    fn patch_distinguishes_unchanged_from_clear() {
        let patch = TaskPatch {
            description: Some(None),
            completed_at_ms: Some(0),
            ..TaskPatch::default()
        };
        let body = patch.into_body().unwrap();

        assert_eq!(body["task"]["description"], Value::Null);
        assert_eq!(body["task"]["completed_at"], "0");
        assert_eq!(body["update_fields"][0], "description");
        assert_eq!(body["update_fields"][1], "completed_at");
    }

    #[test]
    fn rejects_invalid_task_time_range() {
        let mut request = CreateTaskRequest::new("任务");
        request.start = Some(TaskTime::new(200, false).unwrap());
        request.due = Some(TaskTime::new(100, false).unwrap());

        assert!(request.validate().is_err());
    }

    #[test]
    fn accepts_timestamp_from_string_or_number() {
        let from_string: TaskTime = serde_json::from_value(json!({
            "timestamp": "1234",
            "is_all_day": false
        }))
        .unwrap();
        let from_number: TaskTime = serde_json::from_value(json!({
            "timestamp": 1234,
            "is_all_day": false
        }))
        .unwrap();

        assert_eq!(from_string.timestamp_ms, 1234);
        assert_eq!(from_number.timestamp_ms, 1234);
    }
}
