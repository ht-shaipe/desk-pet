//! desk-pet-mcp：MCP 服务端二进制入口。
//! AI 客户端把它配置为 stdio MCP server 拉起（设置页「AI 访问」可复制配置）。

fn main() {
    std::process::exit(desk_pet_lib::mcp_server::run_stdio());
}

