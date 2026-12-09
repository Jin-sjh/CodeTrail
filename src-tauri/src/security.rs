//! 文件访问的路径范围校验与密钥遮蔽。
//!
//! 全部是不依赖 Tauri 的纯函数，测试直接传入临时目录，不读取用户的真实数据。

use std::path::{Component, Path, PathBuf};

/// 展开 `~`、`~/`、`~\` 开头的路径；其他路径原样返回。
pub fn expand_home(path: &str) -> PathBuf {
    let rest = if path == "~" {
        Some("")
    } else if let Some(r) = path.strip_prefix("~/") {
        Some(r)
    } else {
        path.strip_prefix("~\\")
    };
    match (rest, dirs::home_dir()) {
        (Some(r), Some(home)) => {
            if r.is_empty() {
                home
            } else {
                home.join(r)
            }
        }
        _ => PathBuf::from(path),
    }
}

/// 把路径解析为规范的绝对路径（解析 `..` 与符号链接）。
///
/// 路径不存在时，对最深的已存在祖先做规范化，再接回未存在的部分；
/// 未存在的部分含 `..` 或根组件时拒绝。指向不存在目标的符号链接也拒绝，
/// 否则写入会穿过它落到范围外。
pub fn resolve(path: &Path) -> Result<PathBuf, String> {
    if !path.is_absolute() {
        return Err("路径不合法".to_string());
    }
    let mut existing = path.to_path_buf();
    let mut tail: Vec<std::ffi::OsString> = Vec::new();
    let base = loop {
        match std::fs::canonicalize(&existing) {
            Ok(c) => break c,
            Err(_) => {
                // 路径本身存在（是断开的符号链接）但无法解析：拒绝
                if std::fs::symlink_metadata(&existing).is_ok() {
                    return Err("路径不合法".to_string());
                }
                let name = existing
                    .file_name()
                    .ok_or_else(|| "路径不合法".to_string())?
                    .to_os_string();
                tail.push(name);
                existing = existing
                    .parent()
                    .ok_or_else(|| "路径不合法".to_string())?
                    .to_path_buf();
            }
        }
    };
    let mut resolved = base;
    for name in tail.into_iter().rev() {
        let p = Path::new(&name);
        if p.components().any(|c| !matches!(c, Component::Normal(_))) {
            return Err("路径不合法".to_string());
        }
        resolved.push(name);
    }
    Ok(resolved)
}

/// 判断路径是否落在允许根目录之内，返回规范化后的真实路径。
///
/// 范围外返回 `路径不在允许范围内: <原路径>`；无法解析的路径返回 `路径不合法: <原路径>`。
pub fn resolve_in_scope(path: &str, roots: &[PathBuf]) -> Result<PathBuf, String> {
    let resolved = resolve(&expand_home(path)).map_err(|e| format!("{}: {}", e, path))?;
    let in_scope = roots
        .iter()
        .filter_map(|r| resolve(r).ok())
        .any(|root| resolved.starts_with(&root));
    if in_scope {
        Ok(resolved)
    } else {
        Err(format!("路径不在允许范围内: {}", path))
    }
}

/// 本次运行中已登记的动态允许根目录（扫描到的项目目录；R5b 的自定义 agent 根目录也走这里）。
/// 只在内存里，应用重启后需要重新扫描。
#[derive(Default)]
pub struct AccessScope {
    extra: std::sync::Mutex<Vec<PathBuf>>,
}

impl AccessScope {
    /// 登记一个根目录。路径无法解析时忽略；已登记的不重复添加。
    pub fn register(&self, path: &Path) {
        if let Ok(resolved) = resolve(path) {
            let mut roots = self.extra.lock().unwrap_or_else(|e| e.into_inner());
            if !roots.contains(&resolved) {
                roots.push(resolved);
            }
        }
    }

    /// 固定根目录加上已登记的根目录。
    pub fn roots_with(&self, fixed: &[PathBuf]) -> Vec<PathBuf> {
        let mut all = fixed.to_vec();
        all.extend(self.extra.lock().unwrap_or_else(|e| e.into_inner()).iter().cloned());
        all
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    fn temp_dir(name: &str) -> PathBuf {
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!(
            "codetrail-sec-{}-{}-{}",
            name,
            std::process::id(),
            n
        ));
        std::fs::create_dir_all(&dir).expect("创建测试目录失败");
        dir
    }

    fn write(path: &Path, content: &str) {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("创建测试子目录失败");
        }
        std::fs::write(path, content).expect("写入测试文件失败");
    }

    /// 尝试创建符号链接；没有权限（如 Windows 未开启开发者模式）时返回 false，调用方跳过用例。
    fn try_symlink(target: &Path, link: &Path) -> bool {
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(target, link).is_ok()
        }
        #[cfg(windows)]
        {
            if target.is_dir() {
                // 目录优先尝试符号链接；没有权限时退回目录联接（junction，不需要特权），
                // canonicalize 同样会解析它，足以验证越界目录链接被拒绝。
                std::os::windows::fs::symlink_dir(target, link).is_ok()
                    || std::process::Command::new("cmd")
                        .args(["/C", "mklink", "/J"])
                        .arg(link)
                        .arg(target)
                        .output()
                        .map(|o| o.status.success())
                        .unwrap_or(false)
            } else {
                std::os::windows::fs::symlink_file(target, link).is_ok()
            }
        }
    }

    #[test]
    fn allows_existing_file_inside_root() {
        let root = temp_dir("inside");
        write(&root.join("a.txt"), "x");
        let got = resolve_in_scope(root.join("a.txt").to_str().unwrap(), &[root.clone()]).unwrap();
        assert_eq!(got, std::fs::canonicalize(root.join("a.txt")).unwrap());
    }

    #[test]
    fn rejects_path_outside_every_root() {
        let root = temp_dir("root");
        let other = temp_dir("other");
        write(&other.join("secret.txt"), "x");
        let err = resolve_in_scope(other.join("secret.txt").to_str().unwrap(), &[root]).unwrap_err();
        assert!(err.starts_with("路径不在允许范围内"), "实际错误: {}", err);
    }

    #[test]
    fn rejects_dot_dot_traversal_to_existing_file() {
        let base = temp_dir("dotdot");
        let root = base.join("cursor");
        write(&root.join("ok.txt"), "x");
        write(&base.join("ssh").join("id_rsa"), "key");
        let sneaky = format!("{}/../ssh/id_rsa", root.display());
        let err = resolve_in_scope(&sneaky, &[root]).unwrap_err();
        assert!(err.starts_with("路径不在允许范围内"), "实际错误: {}", err);
    }

    #[test]
    fn rejects_dot_dot_in_nonexistent_tail() {
        let root = temp_dir("dotdot-new");
        let sneaky = format!("{}/new/../../escape.txt", root.display());
        // Windows 的 canonicalize 会按字面折叠不存在的 `..`，得到范围外路径而被拒绝；
        // Unix 上则因未存在部分含 `..` 被拒绝。两种都是拒绝，错误文案不同。
        let err = resolve_in_scope(&sneaky, &[root]).unwrap_err();
        assert!(
            err.starts_with("路径不合法") || err.starts_with("路径不在允许范围内"),
            "实际错误: {}",
            err
        );
    }

    #[test]
    fn same_prefix_directory_is_not_inside_root() {
        let base = temp_dir("prefix");
        let root = base.join("cursor");
        let evil = base.join("cursor-evil");
        write(&root.join("a.txt"), "x");
        write(&evil.join("x.txt"), "x");
        let err = resolve_in_scope(evil.join("x.txt").to_str().unwrap(), &[root]).unwrap_err();
        assert!(err.starts_with("路径不在允许范围内"), "实际错误: {}", err);
    }

    #[test]
    fn allows_new_file_inside_root() {
        let root = temp_dir("newfile");
        let got = resolve_in_scope(root.join("sub/new.txt").to_str().unwrap(), &[root.clone()]).unwrap();
        assert_eq!(got, std::fs::canonicalize(&root).unwrap().join("sub").join("new.txt"));
    }

    #[test]
    fn allows_nonexistent_directory_inside_root() {
        let root = temp_dir("nodir");
        assert!(resolve_in_scope(root.join("missing").to_str().unwrap(), &[root]).is_ok());
    }

    #[test]
    fn root_that_does_not_exist_still_scopes_its_children() {
        let base = temp_dir("noroot");
        let root = base.join(".cursor"); // 工具未安装，目录不存在
        let got = resolve_in_scope(root.join("rules").to_str().unwrap(), &[root.clone()]);
        assert!(got.is_ok(), "实际: {:?}", got);
        let other = resolve_in_scope(base.join("elsewhere").to_str().unwrap(), &[root]);
        assert!(other.is_err());
    }

    #[test]
    fn rejects_symlink_pointing_outside_root() {
        let base = temp_dir("symlink");
        let root = base.join("root");
        let outside = base.join("outside");
        write(&outside.join("secret.txt"), "x");
        std::fs::create_dir_all(&root).unwrap();
        if !try_symlink(&outside.join("secret.txt"), &root.join("link.txt")) {
            eprintln!("跳过：当前环境不能创建符号链接");
            return;
        }
        let err = resolve_in_scope(root.join("link.txt").to_str().unwrap(), &[root]).unwrap_err();
        assert!(err.starts_with("路径不在允许范围内"), "实际错误: {}", err);
    }

    #[test]
    fn rejects_directory_symlink_pointing_outside_root() {
        let base = temp_dir("symlinkdir");
        let root = base.join("root");
        let outside = base.join("outside");
        write(&outside.join("secret.txt"), "x");
        std::fs::create_dir_all(&root).unwrap();
        if !try_symlink(&outside, &root.join("linkdir")) {
            eprintln!("跳过：当前环境不能创建符号链接");
            return;
        }
        let through = root.join("linkdir").join("secret.txt");
        let err = resolve_in_scope(through.to_str().unwrap(), &[root]).unwrap_err();
        assert!(err.starts_with("路径不在允许范围内"), "实际错误: {}", err);
    }

    #[test]
    fn rejects_dangling_symlink() {
        let base = temp_dir("dangling");
        let root = base.join("root");
        std::fs::create_dir_all(&root).unwrap();
        let outside_missing = base.join("outside").join("missing.txt");
        std::fs::create_dir_all(base.join("outside")).unwrap();
        if !try_symlink(&outside_missing, &root.join("dangling.txt")) {
            eprintln!("跳过：当前环境不能创建符号链接");
            return;
        }
        let err = resolve_in_scope(root.join("dangling.txt").to_str().unwrap(), &[root]).unwrap_err();
        assert!(err.starts_with("路径不合法"), "实际错误: {}", err);
    }

    #[test]
    fn allows_symlink_whose_target_is_inside_root() {
        let root = temp_dir("symlink-ok");
        write(&root.join("real.txt"), "x");
        if !try_symlink(&root.join("real.txt"), &root.join("alias.txt")) {
            eprintln!("跳过：当前环境不能创建符号链接");
            return;
        }
        assert!(resolve_in_scope(root.join("alias.txt").to_str().unwrap(), &[root]).is_ok());
    }

    #[test]
    fn rejects_relative_path() {
        let root = temp_dir("relative");
        let err = resolve_in_scope("some/relative/path.txt", &[root]).unwrap_err();
        assert!(err.starts_with("路径不合法"), "实际错误: {}", err);
    }

    mod scope {
        use super::*;

        #[test]
        fn registered_project_is_in_scope_and_unregistered_is_not() {
            let fixed = temp_dir("scope-fixed");
            let project = temp_dir("scope-project");
            write(&project.join("CLAUDE.md"), "x");
            let target = project.join("CLAUDE.md");
            let scope = AccessScope::default();

            let before = resolve_in_scope(target.to_str().unwrap(), &scope.roots_with(&[fixed.clone()]));
            assert!(before.is_err(), "未登记的项目不应在范围内");

            scope.register(&project);
            let after = resolve_in_scope(target.to_str().unwrap(), &scope.roots_with(&[fixed]));
            assert!(after.is_ok(), "登记后应在范围内: {:?}", after);
        }

        #[test]
        fn registering_twice_does_not_grow() {
            let project = temp_dir("scope-dup");
            let scope = AccessScope::default();
            scope.register(&project);
            scope.register(&project);
            assert_eq!(scope.roots_with(&[]).len(), 1);
        }

        #[test]
        fn registering_unresolvable_path_is_ignored() {
            let scope = AccessScope::default();
            scope.register(Path::new("relative/path"));
            assert!(scope.roots_with(&[]).is_empty());
        }

        #[test]
        fn registering_a_project_does_not_open_its_siblings() {
            let base = temp_dir("scope-sibling");
            let a = base.join("a");
            let b = base.join("b");
            write(&a.join("x.txt"), "x");
            write(&b.join("y.txt"), "y");
            let scope = AccessScope::default();
            scope.register(&a);
            let roots = scope.roots_with(&[]);
            assert!(resolve_in_scope(a.join("x.txt").to_str().unwrap(), &roots).is_ok());
            assert!(resolve_in_scope(b.join("y.txt").to_str().unwrap(), &roots).is_err());
        }
    }

    #[test]
    fn expand_home_handles_tilde_forms() {
        let home = dirs::home_dir().expect("需要 HOME");
        assert_eq!(expand_home("~/a/b"), home.join("a/b"));
        assert_eq!(expand_home("~\\a"), home.join("a"));
        assert_eq!(expand_home("~"), home);
        assert_eq!(expand_home("/abs/path"), PathBuf::from("/abs/path"));
        assert_eq!(expand_home("~other/x"), PathBuf::from("~other/x"));
    }
}
