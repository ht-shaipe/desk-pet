pub mod avatar;
pub mod docs;
pub mod gallery;
pub mod metrics;
mod error;
mod migrate;
mod models;
pub mod opencode;
pub mod settings;
mod store;
pub mod title_vector;

pub use error::StoreError;
pub use opencode::{read_opencode_messages, OpenCodeMessageRow};
pub use docs::{DocDir, DocExtStat, DocItem, DocItemMeta, DocQuery};
pub use gallery::{ImageDupGroup, ImageItemMeta, ImageQuery};
pub use models::{
    ChatEntry, ClipEntry, Favorite, HttpEnv, HttpHistory, HttpRespRecord, HttpSaved, ImageDir,
    ImageItem, ImageTag, LauncherConfig, LauncherItem,
};
pub use metrics::{HistoryQueryResult, MetricPoint, MetricSampleInput, TopAppSnapshot};
pub use settings::{AppSettings, EmbedConfig};
pub use store::Store;
pub use title_vector::{TitleSummary, TitleVectorInput, TitleVectorRow};

pub type Result<T> = std::result::Result<T, StoreError>;
