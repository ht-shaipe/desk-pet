//! 前台应用探测（屏幕使用时间采样）。
//! macOS 用系统自带 `lsappinfo` 读取最前应用，无需额外权限或原生依赖；
//! 其他平台暂返回 `None`，采样器会自动跳过。

#[cfg(target_os = "macos")]
pub fn frontmost_app() -> Option<String> {
    let out = std::process::Command::new("lsappinfo")
        .arg("front")
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let asn = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if asn.is_empty() {
        return None;
    }
    let info = std::process::Command::new("lsappinfo")
        .args(["info", "-only", "name", &asn])
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&info.stdout);
    let first = text.lines().next()?;
    let start = first.find('"')? + 1;
    let rest = &first[start..];
    let end = rest.find('"')?;
    let name = rest[..end].trim();
    if name.is_empty() {
        None
    } else {
        Some(name.to_string())
    }
}

#[cfg(not(target_os = "macos"))]
pub fn frontmost_app() -> Option<String> {
    None
}

#[cfg(test)]
mod tests {
    #[test]
    fn frontmost_app_does_not_panic() {
        let _ = super::frontmost_app();
    }
}
