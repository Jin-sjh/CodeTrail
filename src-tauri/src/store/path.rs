//! 路径规范化：所有项目路径和文件路径的唯一规则（N5 设计 D1）。
//!
//! 只做词法处理：不访问文件系统、不解析符号链接、不读取当前目录。
//! 结果只依赖路径字符串，所以同一个库在任何机器和任何时间得到的键都相同。

/// 规范化后的路径。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Canon {
    /// 显示用的规范形式，大小写保留（盘符大写）。
    pub display: String,
    /// 比较用的键：盘符路径和 UNC 路径为全小写，其他路径与 `display` 相同。
    pub key: String,
}

/// 把原始路径规范化。空路径（或只含空白）得到 `None`，表示“没有路径”。
pub fn canonical(raw: &str) -> Option<Canon> {
    if raw.trim().is_empty() {
        return None;
    }
    // 只有 Windows 形式（盘符、UNC）才去掉首尾空白。Unix 与相对路径的首尾空白是文件名的一部分，
    // `/p/alpha ` 与 `/p/alpha` 是两个路径（安全审查 N5，用户决定 Windows only）
    let windows = is_windows_style(raw.trim());
    let base: &str = if windows { raw.trim() } else { raw };
    // 反斜杠换成斜杠（Windows 写法）。Unix 绝对路径（单个 `/` 开头）里的反斜杠是文件名的一部分，原样保留，
    // 否则 `/x/a\b` 与 `/x/a/b` 会得到同一个键（安全审查 N5）
    let unix_abs = !windows && base.starts_with('/');
    let s = if unix_abs { base.to_string() } else { base.replace('\\', "/") };

    // 先切出根：盘符（统一大写）、UNC（保留开头的 `//`）、单斜杠根，或相对路径。
    let bytes = s.as_bytes();
    let drive = bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':';
    let (prefix, rest, kind) = if drive {
        let letter = (bytes[0] as char).to_ascii_uppercase();
        (format!("{letter}:"), &s[2..], Root::Drive)
    } else if let Some(rest) = s.strip_prefix("//") {
        ("//".to_string(), rest, Root::Unc)
    } else if let Some(rest) = s.strip_prefix('/') {
        ("/".to_string(), rest, Root::Slash)
    } else {
        (String::new(), s.as_str(), Root::Relative)
    };

    // 词法解析：去掉空段和 `.`，`..` 弹出上一段；根之上的 `..` 丢弃，相对路径里保留。
    let mut segs: Vec<&str> = Vec::new();
    for seg in rest.split('/') {
        match seg {
            "" | "." => {}
            ".." => match segs.last() {
                Some(last) if *last != ".." => {
                    segs.pop();
                }
                _ if kind == Root::Relative => segs.push(".."),
                _ => {}
            },
            other => segs.push(other),
        }
    }

    let display = match kind {
        Root::Drive => format!("{prefix}/{}", segs.join("/")),
        Root::Slash => format!("/{}", segs.join("/")),
        Root::Unc => format!("//{}", segs.join("/")),
        Root::Relative => {
            if segs.is_empty() {
                return None;
            }
            segs.join("/")
        }
    };
    let key = match kind {
        Root::Drive | Root::Unc => display.to_lowercase(),
        Root::Slash | Root::Relative => display.clone(),
    };
    Some(Canon { display, key })
}

/// Windows 形式：盘符开头（`C:`），或网络路径（`\\server` / `//server`）。`t` 已去掉首尾空白。
fn is_windows_style(t: &str) -> bool {
    let b = t.as_bytes();
    let drive = b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':';
    drive || t.starts_with("\\\\") || t.starts_with("//")
}

#[derive(PartialEq, Eq, Clone, Copy)]
enum Root {
    Drive,
    Unc,
    Slash,
    Relative,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn display(raw: &str) -> String {
        canonical(raw).unwrap_or_else(|| panic!("{raw:?} 应得到一个路径")).display
    }

    fn key(raw: &str) -> String {
        canonical(raw).unwrap_or_else(|| panic!("{raw:?} 应得到一个路径")).key
    }

    #[test]
    fn empty_and_blank_paths_mean_no_path() {
        assert_eq!(canonical(""), None);
        assert_eq!(canonical("   "), None);
        assert_eq!(canonical("\t\n"), None);
    }

    #[test]
    fn surrounding_whitespace_is_trimmed_for_windows_paths_only() {
        assert_eq!(display("  C:\\Work\\Demo  "), "C:/Work/Demo");
        assert_eq!(display("\t\\\\server\\share\\x \n"), "//server/share/x");
        // Unix 与相对路径：首尾空白是名字的一部分，不去掉
        assert_ne!(key("/p/alpha "), key("/p/alpha"));
        assert_ne!(key(" /p/alpha"), key("/p/alpha"));
        assert_eq!(display("/p/alpha "), "/p/alpha ");
        assert_eq!(display("src/a.rs "), "src/a.rs ");
        // 全空白仍然没有路径
        assert_eq!(canonical("  \t "), None);
    }

    #[test]
    fn backslashes_become_forward_slashes() {
        assert_eq!(display("C:\\Work\\Demo"), "C:/Work/Demo");
        assert_eq!(display("src\\a.rs"), "src/a.rs");
    }

    #[test]
    fn consecutive_separators_collapse() {
        assert_eq!(display("C:/Work//Demo"), "C:/Work/Demo");
        assert_eq!(display("/a///b"), "/a/b");
    }

    #[test]
    fn dot_segments_are_dropped() {
        assert_eq!(display("/a/./b/."), "/a/b");
        assert_eq!(display("./src/a.rs"), "src/a.rs");
    }

    #[test]
    fn dot_dot_is_resolved_lexically() {
        assert_eq!(display("/a/b/../c"), "/a/c");
        assert_eq!(display("C:/a/b/../c"), "C:/a/c");
    }

    #[test]
    fn dot_dot_does_not_climb_above_the_root_or_drive() {
        assert_eq!(display("/../../b"), "/b");
        assert_eq!(display("C:/../../b"), "C:/b");
    }

    #[test]
    fn dot_dot_in_a_relative_path_is_kept_when_it_cannot_resolve() {
        assert_eq!(display("a/../../b"), "../b");
        assert_eq!(display("../x"), "../x");
    }

    #[test]
    fn a_relative_path_that_resolves_to_nothing_means_no_path() {
        assert_eq!(canonical("."), None);
        assert_eq!(canonical("a/.."), None);
    }

    #[test]
    fn trailing_separator_is_removed_except_at_a_root() {
        assert_eq!(display("/work/demo/"), "/work/demo");
        assert_eq!(display("C:\\Work\\Demo\\"), "C:/Work/Demo");
        assert_eq!(display("/"), "/");
        assert_eq!(display("C:/"), "C:/");
        assert_eq!(display("C:\\"), "C:/");
    }

    #[test]
    fn drive_letter_is_uppercased() {
        assert_eq!(display("c:/work/demo"), "C:/work/demo");
        assert_eq!(display("c:\\work\\demo"), "C:/work/demo");
    }

    #[test]
    fn relative_paths_stay_relative() {
        assert_eq!(display("src/a.rs"), "src/a.rs");
        assert!(!display("src/a.rs").starts_with('/'));
    }

    #[test]
    fn unc_paths_keep_their_leading_double_slash() {
        assert_eq!(display("\\\\server\\share\\x"), "//server/share/x");
        assert_eq!(display("//server/share/x/"), "//server/share/x");
    }

    #[test]
    fn drive_and_unc_keys_are_lowercase() {
        assert_eq!(key("C:\\Work\\Demo"), "c:/work/demo");
        assert_eq!(key("\\\\Server\\Share\\X"), "//server/share/x");
    }

    #[test]
    fn backslashes_in_unix_absolute_paths_are_part_of_the_name() {
        assert_ne!(key("/x/a\\b"), key("/x/a/b"));
        assert_eq!(key("C:\\x\\a"), key("c:/x/a"));
    }

    #[test]
    fn unix_keys_keep_their_case() {
        assert_eq!(key("/p/Alpha"), "/p/Alpha");
        assert_ne!(key("/p/Alpha"), key("/p/alpha"));
    }

    #[test]
    fn different_spellings_of_a_windows_path_share_one_key() {
        assert_eq!(key("C:\\Work\\Demo\\"), key("c:/work/demo"));
        assert_eq!(key("C:\\Work\\Demo"), key("C:/Work//Demo/."));
    }

    #[test]
    fn display_keeps_its_case_while_the_key_folds_it() {
        let c = canonical("C:\\Work\\DEMO").unwrap();
        assert_eq!(c.display, "C:/Work/DEMO");
        assert_eq!(c.key, "c:/work/demo");
    }

    #[test]
    fn a_path_that_does_not_exist_is_normalized_the_same_way() {
        assert_eq!(display("/definitely/not/here/x"), "/definitely/not/here/x");
    }

    // 安全审查/规格一致性 N5：符号链接不解析，指向同一目录的两个路径是两个键（规格 path-normalization）。
    // 创建符号链接需要权限，没有权限时跳过（与 security.rs 的做法一致）
    #[test]
    fn symlinks_are_not_resolved() {
        let dir = crate::store::test_util::TempDir::new("path_symlink");
        let real = dir.0.join("real");
        std::fs::create_dir_all(&real).unwrap();
        let link = dir.0.join("link");
        #[cfg(unix)]
        let made = std::os::unix::fs::symlink(&real, &link).is_ok();
        #[cfg(windows)]
        let made = std::os::windows::fs::symlink_dir(&real, &link).is_ok();
        if !made {
            return;
        }
        let raw_link = link.to_string_lossy().to_string();
        let raw_real = real.to_string_lossy().to_string();
        assert_ne!(key(&raw_link), key(&raw_real), "符号链接不解析：两个路径是两个键");
    }
}
