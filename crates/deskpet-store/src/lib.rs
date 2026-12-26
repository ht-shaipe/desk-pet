pub mod avatar;
pub mod docs;
mod error;
pub mod gallery;
pub mod metrics;
mod migrate;
mod models;
pub mod opencode;
pub mod settings;
mod store;
pub mod title_vector;
pub mod vault;

pub use docs::{DocDir, DocExtStat, DocItem, DocItemMeta, DocQuery};
pub use error::StoreError;
pub use gallery::{ImageDupGroup, ImageItemMeta, ImageQuery};
pub use metrics::{HistoryQueryResult, MetricPoint, MetricSampleInput, TopAppSnapshot};
pub use models::{
    ChatEntry, ClipEntry, DueScheduleReminder, Favorite, HttpEnv, HttpHistory, HttpRespRecord,
    HttpSaved, ImageDir, ImageItem, ImageSavedView, ImageTag, LauncherConfig, LauncherItem,
    PasswordEntry, ScheduleEntry, ScheduleSubtask, ShelfItem,
};
pub use opencode::{OpenCodeMessageRow, read_opencode_messages};
pub use settings::{AppSettings, EmbedConfig};
pub use store::Store;
pub use title_vector::{TitleSummary, TitleVectorInput, TitleVectorRow};
pub use vault::{
    EXPORT_ITERATIONS, EXPORT_KDF, EXPORT_VERSION, VaultCrypto, VaultExport, build_export,
    derive_key_pbkdf2, generate_key, parse_chrome_csv, parse_export,
};

pub type Result<T> = std::result::Result<T, StoreError>;
