# Project Memory

## Integration architecture preferences
- Keep external-service clients in an independent Rust workspace crate, separate from Tauri UI/commands and SQLite; isolate each provider adapter.
- Use mainland China Feishu Open Platform endpoints (`open.feishu.cn`) for this project, not Lark endpoints/product branding.
- Add the user's own server API as a separate adapter only after its real API/auth contract is provided; do not guess endpoints or mix it into the Feishu client.
- Keep app secrets out of the distributable desktop client; prefer user OAuth for personal task access or call the user's backend for app-identity operations.
