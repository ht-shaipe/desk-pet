//! 通用磁盘分析：单遍遍历、排行、进度与取消。

use std::{
    fs,
    path::Path,
    sync::atomic::AtomicBool,
    time::{Duration, SystemTime},
};

use deskpet_disk::analysis::{AnalysisOptions, analyze};
use tempfile::tempdir;

fn options() -> AnalysisOptions {
    AnalysisOptions {
        min_large_bytes: 1024 * 1024,
        old_days: 30,
        max_depth: 30,
        max_entries: 100_000,
        max_results: 100,
        progress_interval: Duration::ZERO,
    }
}

fn set_old(path: &Path, days: u64) {
    let file = fs::File::options().write(true).open(path).unwrap();
    file.set_modified(SystemTime::now() - Duration::from_secs(days * 86_400))
        .unwrap();
}

#[test]
fn analyzes_totals_large_and_old() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    let sub = root.join("sub");
    fs::create_dir_all(&sub).unwrap();

    let big = root.join("big.bin");
    fs::write(&big, vec![0u8; 2 * 1024 * 1024]).unwrap();
    let small = root.join("small.txt");
    fs::write(&small, b"hello").unwrap();
    set_old(&small, 120);

    let nested = sub.join("nested.log");
    fs::write(&nested, vec![0u8; 1024 * 1024]).unwrap();
    set_old(&nested, 90);

    let cancel = AtomicBool::new(false);
    let mut progress = Vec::new();
    let report = analyze(root, options(), &cancel, &mut |snapshot| {
        progress.push(snapshot);
    })
    .unwrap();

    assert!(
        report.total_bytes >= 3 * 1024 * 1024,
        "total={}",
        report.total_bytes
    );
    assert!(report.total_files >= 3);
    assert!(report.total_dirs >= 1);
    assert!(!report.truncated);

    // 大文件：big.bin 与 1MiB 的 nested.log（阈值含等于），按大小降序
    let large: Vec<&str> = report
        .large_files
        .iter()
        .map(|entry| entry.name.as_str())
        .collect();
    assert!(large.contains(&"big.bin"), "large={large:?}");
    assert!(large.contains(&"nested.log"), "large={large:?}");

    // 过期文件：small/nested 两个；不包含根自身
    let old: Vec<&str> = report
        .old_files
        .iter()
        .map(|entry| entry.name.as_str())
        .collect();
    assert!(old.contains(&"small.txt"), "old={old:?}");
    assert!(old.contains(&"nested.log"), "old={old:?}");
    assert!(!old.contains(&"sub"), "目录自身修改时间不应被误算为旧");

    // 进度至少回调一次，且最终计数一致
    assert!(!progress.is_empty());
    let last = progress.last().unwrap();
    assert_eq!(last.files, report.total_files);
    assert_eq!(last.bytes, report.total_bytes);
}

#[test]
fn cancels_promptly() {
    let tmp = tempdir().unwrap();
    for idx in 0..50 {
        fs::write(tmp.path().join(format!("file-{idx}.log")), vec![0u8; 4096]).unwrap();
    }
    let cancel = AtomicBool::new(true);
    let result = analyze(tmp.path(), options(), &cancel, &mut |_| {});
    assert!(matches!(result, Err(deskpet_disk::DiskError::Cancelled)));
}

#[test]
fn truncates_when_entry_budget_exceeded() {
    let tmp = tempdir().unwrap();
    for idx in 0..20 {
        fs::write(tmp.path().join(format!("file-{idx}.log")), b"x").unwrap();
    }
    let mut opts = options();
    opts.max_entries = 5;
    let cancel = AtomicBool::new(false);
    let report = analyze(tmp.path(), opts, &cancel, &mut |_| {}).unwrap();
    assert!(report.truncated);
    assert!(report.total_files <= 5);
}

#[test]
fn caps_result_lists() {
    let tmp = tempdir().unwrap();
    for idx in 0..10 {
        let file = tmp.path().join(format!("big-{idx}.bin"));
        fs::write(&file, vec![0u8; 2 * 1024 * 1024]).unwrap();
    }
    let mut opts = options();
    opts.max_results = 3;
    let cancel = AtomicBool::new(false);
    let report = analyze(tmp.path(), opts, &cancel, &mut |_| {}).unwrap();
    assert_eq!(report.large_files.len(), 3);
    assert!(report.truncated);
    // 结果按大小降序
    assert!(report.large_files[0].bytes >= report.large_files[2].bytes);
}

#[cfg(unix)]
#[test]
fn does_not_follow_symlinks_inside_tree() {
    use std::os::unix::fs::symlink;

    let tmp = tempdir().unwrap();
    let root = tmp.path();
    let outside = root.join("outside");
    fs::create_dir_all(&outside).unwrap();
    fs::write(outside.join("secret.bin"), vec![0u8; 3 * 1024 * 1024]).unwrap();

    let scan_root = root.join("scan");
    fs::create_dir_all(&scan_root).unwrap();
    symlink(&outside, scan_root.join("link")).unwrap();

    let cancel = AtomicBool::new(false);
    let report = analyze(&scan_root, options(), &cancel, &mut |_| {}).unwrap();
    assert_eq!(report.total_bytes, 0, "内部符号链接不应被跟随");
    assert!(report.large_files.is_empty());
}

#[test]
fn counts_hardlinks_once() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    let original = root.join("a.bin");
    fs::write(&original, vec![0u8; 2 * 1024 * 1024]).unwrap();
    fs::hard_link(&original, root.join("b.bin")).unwrap();

    let cancel = AtomicBool::new(false);
    let mut opts = options();
    opts.old_days = 0;
    let report = analyze(root, opts, &cancel, &mut |_| {}).unwrap();
    // 两个目录项只计一次分配大小
    assert_eq!(report.total_files, 2);
    assert_eq!(report.total_bytes, report.large_files[0].bytes);
    assert_eq!(report.large_files.len(), 1, "硬链接只应出现在排行一次");
}
