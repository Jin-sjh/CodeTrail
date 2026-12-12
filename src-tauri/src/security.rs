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
    let expanded = expand_home(path);
    // UNC 与设备路径（`\\server\share`、`\\?\`、`//server`）在解析前就拒绝：
    // 解析会访问文件系统，在 Windows 上可能先发起 SMB 连接再报错
    let text = expanded.to_string_lossy();
    if text.starts_with("\\\\") || text.starts_with("//") {
        return Err(format!("路径不合法: {}", path));
    }
    let resolved = resolve(&expanded).map_err(|e| format!("{}: {}", e, path))?;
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

// ── 密钥遮蔽 ─────────────────────────────────

/// 遮蔽后的统一标记。不包含原值的任何字符；写入命令据此拒绝保存被遮蔽的内容。
pub const MASK: &str = "•••[已遮蔽]•••";

/// 配置类文件：只对它们启用按键名识别，避免把源码里的 `const apiKey = ...` 遮蔽掉。
pub fn is_config_file(path: &Path) -> bool {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    if name.starts_with(".env") {
        return true;
    }
    matches!(
        path.extension().map(|e| e.to_string_lossy().to_lowercase()).as_deref(),
        Some("json" | "jsonc" | "toml" | "yaml" | "yml" | "ini" | "conf" | "cfg" | "properties" | "env")
    )
}

/// 把键名按非字母数字与驼峰边界切成小写片段：`OPENAI_API_KEY`、`accessToken`、`APIKey`。
fn key_segments(key: &str) -> Vec<String> {
    let mut segs: Vec<String> = Vec::new();
    for part in key.split(|c: char| !c.is_alphanumeric()) {
        if part.is_empty() {
            continue;
        }
        let chars: Vec<char> = part.chars().collect();
        let mut cur = String::new();
        for (i, &c) in chars.iter().enumerate() {
            let boundary = i > 0
                && c.is_uppercase()
                && (chars[i - 1].is_lowercase()
                    || chars[i - 1].is_ascii_digit()
                    || (chars[i - 1].is_uppercase() && chars.get(i + 1).map_or(false, |n| n.is_lowercase())));
            if boundary && !cur.is_empty() {
                segs.push(std::mem::take(&mut cur).to_lowercase());
            }
            cur.push(c);
        }
        if !cur.is_empty() {
            segs.push(cur.to_lowercase());
        }
    }
    segs
}

/// 键名是否敏感：只看最后一个片段，所以 `tokenCount`、`max_tokens`、`keybindings` 不会误伤。
/// 单独的 `key`（如快捷键配置里的 `"key": "ctrl+s"`）不算，`api_key`、`secretKey` 算。
pub(crate) fn is_sensitive_key(key: &str) -> bool {
    let segs = key_segments(key);
    match segs.last().map(|s| s.as_str()) {
        Some("key") => segs.len() >= 2,
        Some(
            "token" | "secret" | "password" | "passwd" | "passphrase" | "credential" | "credentials"
            | "authorization" | "apikey",
        ) => true,
        _ => false,
    }
}

/// 取分隔符（`:` 或 `=`）左侧的键名。
fn key_before(chars: &[char], sep: usize) -> Option<String> {
    let mut j = sep;
    while j > 0 && chars[j - 1].is_whitespace() {
        j -= 1;
    }
    if j > 0 && (chars[j - 1] == '"' || chars[j - 1] == '\'') {
        j -= 1;
    }
    let end = j;
    while j > 0 && (chars[j - 1].is_alphanumeric() || matches!(chars[j - 1], '_' | '-' | '.')) {
        j -= 1;
    }
    if j == end {
        None
    } else {
        Some(chars[j..end].iter().collect())
    }
}

/// 值的范围（字符下标，左闭右开）以及是否带引号。
fn value_range(chars: &[char], start: usize) -> Option<(usize, usize, bool)> {
    let mut k = start;
    while k < chars.len() && chars[k].is_whitespace() {
        k += 1;
    }
    if k >= chars.len() {
        return None;
    }
    if chars[k] == '"' || chars[k] == '\'' {
        let q = chars[k];
        let mut m = k + 1;
        while m < chars.len() {
            if chars[m] == '\\' {
                m += 2;
                continue;
            }
            if chars[m] == q {
                return Some((k + 1, m, true));
            }
            m += 1;
        }
        return Some((k + 1, chars.len(), true)); // 引号没有闭合：取到行尾
    }
    let mut m = k;
    while m < chars.len() {
        let c = chars[m];
        // 遇到引号也停：键值对可能出现在别的字符串里（如 `"https://x?token=abc"`），不能吃掉右引号
        if matches!(c, ',' | '}' | ']' | '"' | '\'') || (c == '#' && m > k && chars[m - 1].is_whitespace()) {
            break;
        }
        m += 1;
    }
    while m > k && chars[m - 1].is_whitespace() {
        m -= 1;
    }
    if m == k {
        None
    } else {
        Some((k, m, false))
    }
}

fn should_mask_value(value: &str, quoted: bool) -> bool {
    let v = value.trim();
    if v.is_empty() || v.contains(MASK) || v.starts_with("${") {
        return false;
    }
    if matches!(v.to_lowercase().as_str(), "true" | "false" | "null" | "none" | "~") {
        return false;
    }
    if !quoted && (v.starts_with('{') || v.starts_with('[')) {
        return false; // 嵌套结构的开头，不是值
    }
    if !quoted && is_block_scalar_indicator(v) {
        return false; // YAML 块标量的标记，真正的值在下面几行，由 mask_secrets 处理
    }
    true
}

/// YAML 块标量标记：`|`、`>`，可带 `-`、`+` 或缩进数字。
fn is_block_scalar_indicator(v: &str) -> bool {
    let mut chars = v.chars();
    matches!(chars.next(), Some('|' | '>')) && chars.all(|c| matches!(c, '-' | '+') || c.is_ascii_digit())
}

/// 行首空白的宽度。
fn indent_of(line: &str) -> usize {
    line.chars().take_while(|c| *c == ' ' || *c == '\t').count()
}

/// 敏感键名后跟 YAML 块标量标记的行（如 `  password: |`）。
fn starts_sensitive_block(line: &str) -> bool {
    let trimmed = line.trim_end();
    let Some(colon) = trimmed.rfind(':') else { return false };
    let value = trimmed[colon + 1..].trim();
    if !is_block_scalar_indicator(value) {
        return false;
    }
    let chars: Vec<char> = trimmed[..colon + 1].chars().collect();
    key_before(&chars, chars.len() - 1).map_or(false, |k| is_sensitive_key(&k))
}

/// URL 里的密码：`scheme://user:password@host` 只遮蔽 password。
fn mask_url_credentials(line: &str) -> (String, usize) {
    let mut out = String::new();
    let mut count = 0;
    let mut rest = line;
    while let Some(pos) = rest.find("://") {
        let (before, after) = rest.split_at(pos + 3);
        out.push_str(before);
        let auth_end = after
            .find(|c: char| c == '/' || c == '?' || c == '#' || c.is_whitespace() || c == '"' || c == '\'')
            .unwrap_or(after.len());
        let authority = &after[..auth_end];
        match authority.rfind('@') {
            Some(at) => {
                let userinfo = &authority[..at];
                match userinfo.find(':') {
                    Some(colon) if colon + 1 < userinfo.len() && &userinfo[colon + 1..] != MASK => {
                        out.push_str(&userinfo[..colon + 1]);
                        out.push_str(MASK);
                        out.push_str(&authority[at..]);
                        count += 1;
                    }
                    _ => out.push_str(authority),
                }
            }
            None => out.push_str(authority),
        }
        rest = &after[auth_end..];
    }
    out.push_str(rest);
    (out, count)
}

/// 键名规则：一行里可能有多个键值对（压缩过的 JSON），逐个处理。
fn mask_by_key(line: &str) -> (String, usize) {
    let chars: Vec<char> = line.chars().collect();
    let mut out = String::new();
    let mut count = 0;
    let mut copied = 0;
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == ':' || chars[i] == '=' {
            if let Some(key) = key_before(&chars, i) {
                if is_sensitive_key(&key) {
                    if let Some((vs, ve, quoted)) = value_range(&chars, i + 1) {
                        let value: String = chars[vs..ve].iter().collect();
                        if should_mask_value(&value, quoted) {
                            out.extend(chars[copied..vs].iter());
                            out.push_str(MASK);
                            copied = ve;
                            count += 1;
                            i = ve;
                            continue;
                        }
                    }
                }
            }
        }
        i += 1;
    }
    out.extend(chars[copied..].iter());
    (out, count)
}

fn is_word_delim(c: char) -> bool {
    c.is_whitespace()
        || matches!(c, '"' | '\'' | '`' | ',' | ';' | '(' | ')' | '{' | '}' | '[' | ']' | '<' | '>' | '=' | ':')
}

fn all_chars(s: &str, ok: impl Fn(char) -> bool) -> bool {
    s.chars().all(ok)
}

/// 值的形态：已知前缀的令牌、云厂商密钥标识、JWT。
fn is_secret_shape(w: &str) -> bool {
    let len = w.chars().count();
    let token_char = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '-';
    if w.starts_with("sk-") {
        return len >= 20 && all_chars(w, token_char);
    }
    if w.starts_with("github_pat_") {
        return len >= 30 && all_chars(w, token_char);
    }
    for p in ["ghp_", "gho_", "ghu_", "ghs_", "ghr_"] {
        if w.starts_with(p) {
            return len >= 20 && all_chars(w, token_char);
        }
    }
    for p in ["xoxb-", "xoxp-", "xoxa-", "xoxs-"] {
        if w.starts_with(p) {
            return len >= 15 && all_chars(w, token_char);
        }
    }
    if w.starts_with("AKIA") {
        return len == 20 && all_chars(w, |c| c.is_ascii_uppercase() || c.is_ascii_digit());
    }
    if w.starts_with("AIza") {
        return len == 39 && all_chars(w, token_char);
    }
    if w.starts_with("eyJ") {
        let parts: Vec<&str> = w.split('.').collect();
        return len >= 20 && parts.len() == 3 && parts.iter().all(|p| !p.is_empty() && all_chars(p, token_char));
    }
    false
}

fn is_bearer_token(w: &str) -> bool {
    w.chars().count() >= 16
        && all_chars(w, |c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '~' | '+' | '/' | '-'))
}

/// 形态规则：对所有文件启用。
fn mask_by_shape(line: &str) -> (String, usize) {
    let chars: Vec<char> = line.chars().collect();
    let mut out = String::new();
    let mut count = 0;
    let mut i = 0;
    let mut prev_bearer = false;
    while i < chars.len() {
        if is_word_delim(chars[i]) {
            out.push(chars[i]);
            i += 1;
            continue;
        }
        let start = i;
        while i < chars.len() && !is_word_delim(chars[i]) {
            i += 1;
        }
        let word: String = chars[start..i].iter().collect();
        if is_secret_shape(&word) || (prev_bearer && is_bearer_token(&word)) {
            out.push_str(MASK);
            count += 1;
        } else {
            out.push_str(&word);
        }
        prev_bearer = word.eq_ignore_ascii_case("bearer");
    }
    (out, count)
}

fn split_eol(raw: &str) -> (&str, &str) {
    if let Some(l) = raw.strip_suffix("\r\n") {
        (l, "\r\n")
    } else if let Some(l) = raw.strip_suffix('\n') {
        (l, "\n")
    } else {
        (raw, "")
    }
}

/// 遮蔽文本里疑似密钥的值，返回遮蔽后的内容与遮蔽处数。
/// `key_rules` 为真时启用按键名遮蔽和 YAML 块标量规则（配置文件的规则）；其余规则总是启用。
pub fn mask_text(content: &str, key_rules: bool) -> (String, usize) {
    let config = key_rules;
    let mut out = String::with_capacity(content.len());
    let mut count = 0;
    let mut in_pem = false;
    let mut pem_masked = false;
    // YAML 块标量：敏感键名所在行的缩进；比它缩进更深的后续行都是值
    let mut block_indent: Option<usize> = None;
    let mut block_masked = false;
    for raw in content.split_inclusive('\n') {
        let (line, eol) = split_eol(raw);
        if let Some(key_indent) = block_indent {
            if line.trim().is_empty() {
                if !block_masked {
                    out.push_str(raw);
                }
                continue;
            }
            if indent_of(line) > key_indent {
                if !block_masked {
                    out.push_str(&line[..indent_of(line)]);
                    out.push_str(MASK);
                    out.push_str(eol);
                    count += 1;
                    block_masked = true;
                }
                continue;
            }
            block_indent = None;
        }
        if config && starts_sensitive_block(line) {
            block_indent = Some(indent_of(line));
            block_masked = false;
            out.push_str(raw);
            continue;
        }
        if in_pem {
            if line.contains("-----END") && line.contains("PRIVATE KEY") {
                in_pem = false;
                out.push_str(raw);
            } else if !pem_masked {
                out.push_str(MASK);
                out.push_str(eol);
                count += 1;
                pem_masked = true;
            }
            continue;
        }
        // 包括 `PRIVATE KEY-----` 与 PGP 的 `PRIVATE KEY BLOCK-----`
        if line.contains("-----BEGIN") && line.contains("PRIVATE KEY") && !line.contains("-----END") {
            in_pem = true;
            pem_masked = false;
            out.push_str(raw);
            continue;
        }
        let (l0, c0) = mask_url_credentials(line);
        let (l1, c1) = if config { mask_by_key(&l0) } else { (l0, 0) };
        let (l2, c2) = mask_by_shape(&l1);
        out.push_str(&l2);
        out.push_str(eol);
        count += c0 + c1 + c2;
    }
    (out, count)
}

/// 遮蔽内容里疑似密钥的值，返回遮蔽后的内容与遮蔽处数。没有密钥时原样返回、处数为 0。
/// 配置文件（见 `is_config_file`）额外启用按键名遮蔽。
pub fn mask_secrets(content: &str, path: &Path) -> (String, usize) {
    mask_text(content, is_config_file(path))
}

/// 本次运行中已登记的动态允许根目录（扫描到的项目目录；R5b 的自定义 agent 根目录也走这里）。
/// 只在内存里，应用重启后需要重新扫描。
#[derive(Default)]
pub struct AccessScope {
    extra: std::sync::Mutex<Vec<PathBuf>>,
}

impl AccessScope {
    /// 登记一个根目录，返回是否登记成功（已登记过也算成功）。
    ///
    /// 拒绝：无法解析的路径、文件系统根目录、HOME 本身及其上级目录。
    /// 否则一个指向 HOME 的链接就能让整个 HOME（含 `~/.ssh`）进入允许范围。
    pub fn register(&self, path: &Path) -> bool {
        let resolved = match resolve(path) {
            Ok(r) => r,
            Err(_) => return false,
        };
        if resolved.parent().is_none() {
            return false;
        }
        if let Some(home) = dirs::home_dir().and_then(|h| resolve(&h).ok()) {
            if home.starts_with(&resolved) {
                return false;
            }
        }
        let mut roots = self.extra.lock().unwrap_or_else(|e| e.into_inner());
        if !roots.contains(&resolved) {
            roots.push(resolved);
        }
        true
    }

    /// 只有当路径解析后（跟随链接）仍在某个上级目录之内时才登记。
    /// 用于项目扫描：扫描目录里的链接若指向别处，不登记它的目标。
    pub fn register_within(&self, path: &Path, parents: &[PathBuf]) -> bool {
        let resolved = match resolve(path) {
            Ok(r) => r,
            Err(_) => return false,
        };
        let inside = parents
            .iter()
            .filter_map(|p| resolve(p).ok())
            .any(|p| resolved != p && resolved.starts_with(&p));
        inside && self.register(&resolved)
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
        fn registering_home_or_its_ancestors_or_a_root_is_refused() {
            let scope = AccessScope::default();
            let home = dirs::home_dir().expect("需要 HOME");
            assert!(!scope.register(&home), "不应登记整个 HOME");
            if let Some(parent) = home.parent() {
                assert!(!scope.register(parent), "不应登记 HOME 的上级目录");
            }
            let root: PathBuf = home.ancestors().last().unwrap().to_path_buf();
            assert!(!scope.register(&root), "不应登记文件系统根目录");
            assert!(scope.roots_with(&[]).is_empty());
        }

        #[test]
        fn link_in_search_dir_pointing_outside_is_not_registered() {
            // 复现审查发现：扫描目录里的链接 proj -> 含 .cursor 的上级目录，会被当成项目登记
            let base = temp_dir("scope-link-escape");
            let fake_home = base.join("home");
            let downloads = fake_home.join("Downloads");
            write(&fake_home.join(".cursor").join("x"), "x");
            write(&fake_home.join(".ssh").join("id_rsa"), "key");
            std::fs::create_dir_all(&downloads).unwrap();
            let link = downloads.join("proj");
            if !try_symlink(&fake_home, &link) {
                eprintln!("跳过：当前环境不能创建目录链接");
                return;
            }
            let scope = AccessScope::default();
            assert!(!scope.register_within(&link, &[downloads.clone()]), "链接解析后不在搜索目录内，不应登记");
            let roots = scope.roots_with(&[]);
            assert!(resolve_in_scope(fake_home.join(".ssh").join("id_rsa").to_str().unwrap(), &roots).is_err());
        }

        #[test]
        fn real_project_inside_search_dir_is_registered() {
            let base = temp_dir("scope-within");
            let search = base.join("Projects");
            let project = search.join("app");
            write(&project.join("CLAUDE.md"), "x");
            let scope = AccessScope::default();
            assert!(scope.register_within(&project, &[search]));
            assert_eq!(scope.roots_with(&[]).len(), 1);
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

#[cfg(test)]
mod mask_tests {
    use super::*;

    fn mask(content: &str, file: &str) -> (String, usize) {
        mask_secrets(content, Path::new(file))
    }

    // ── 键名规则（任务 2.1）──

    #[test]
    fn json_secret_values_are_masked_and_keys_kept() {
        let src = "{\n  \"apiKey\": \"abc123XYZ\",\n  \"model\": \"gpt\"\n}\n";
        let (out, n) = mask(src, "settings.json");
        assert_eq!(n, 1);
        assert!(out.contains(&format!("\"apiKey\": \"{}\"", MASK)), "{}", out);
        assert!(out.contains("\"model\": \"gpt\""));
        assert!(!out.contains("abc123XYZ"));
    }

    #[test]
    fn minified_json_masks_each_pair() {
        let (out, n) = mask("{\"token\":\"t-1\",\"name\":\"x\",\"password\":\"p-2\"}", "a.json");
        assert_eq!(n, 2);
        assert!(!out.contains("t-1") && !out.contains("p-2"));
        assert!(out.contains("\"name\":\"x\""));
    }

    #[test]
    fn toml_env_and_yaml_are_masked() {
        let (t, n1) = mask("[auth]\nsecret = \"s3cr3t\"\nregion = \"us\"\n", "c.toml");
        assert_eq!(n1, 1);
        assert!(!t.contains("s3cr3t") && t.contains("region = \"us\""));

        let (e, n2) = mask("OPENAI_API_KEY=plainvalue\nDEBUG=1\n", ".env");
        assert_eq!(n2, 1);
        assert!(!e.contains("plainvalue") && e.contains("DEBUG=1"));
        assert!(e.starts_with(&format!("OPENAI_API_KEY={}", MASK)));

        let (y, n3) = mask("db:\n  password: my pass word # note\n  host: h\n", "c.yml");
        assert_eq!(n3, 1);
        assert!(!y.contains("my pass word") && y.contains("# note") && y.contains("host: h"));
    }

    #[test]
    fn env_style_file_names_count_as_config() {
        assert!(is_config_file(Path::new("/x/.env")));
        assert!(is_config_file(Path::new("/x/.env.local")));
        assert!(is_config_file(Path::new("/x/a.TOML")));
        assert!(!is_config_file(Path::new("/x/main.rs")));
        assert!(!is_config_file(Path::new("/x/notes.md")));
    }

    #[test]
    fn similar_key_names_are_not_masked() {
        let src = "{\"tokenCount\": 5, \"max_tokens\": 4096, \"keybindings\": \"x\", \"key\": \"ctrl+s\", \"monkey\": \"b\"}";
        let (out, n) = mask(src, "a.json");
        assert_eq!(n, 0, "{}", out);
        assert_eq!(out, src);
    }

    #[test]
    fn key_segmentation_covers_common_styles() {
        for k in ["api_key", "OPENAI_API_KEY", "accessToken", "APIKey", "client-secret", "db.password", "apikey", "Authorization"] {
            assert!(is_sensitive_key(k), "{} 应敏感", k);
        }
        for k in ["key", "keys", "tokens", "tokenCount", "passwordFile", "author", "monkey", "secretary"] {
            assert!(!is_sensitive_key(k), "{} 不应敏感", k);
        }
    }

    #[test]
    fn booleans_null_empty_and_env_refs_are_not_masked() {
        let src = "{\"token\": null, \"secret\": true, \"password\": \"\", \"apiKey\": \"${API_KEY}\"}";
        let (out, n) = mask(src, "a.json");
        assert_eq!(n, 0, "{}", out);
    }

    #[test]
    fn numeric_secret_value_is_masked_but_nested_object_is_not() {
        let (out, n) = mask("{\"pin_secret\": 123456, \"token\": {\"a\": 1}}", "a.json");
        assert_eq!(n, 1);
        assert!(!out.contains("123456") && out.contains("{\"a\": 1}"));
    }

    #[test]
    fn source_code_is_not_masked_by_key_rule() {
        let src = "const apiKey = process.env.X;\nlet password = \"hunter2\";\n";
        let (out, n) = mask(src, "main.ts");
        assert_eq!(n, 0);
        assert_eq!(out, src);
    }

    // ── 形态规则与私钥块（任务 2.2）──

    #[test]
    fn known_token_shapes_are_masked_in_any_file() {
        let cases = [
            "sk-abcdefghijklmnopqrstuvwx",
            "sk-ant-api03-abcdefghijklmnop",
            "ghp_abcdefghijklmnopqrstuvwxyz0123",
            "github_pat_11ABCDEFG0123456789_abcdefghij",
            "xoxb-1234567890-abcdefgh",
            "AKIAABCDEFGHIJKLMNOP",
            "AIzaSyA-abcdefghijklmnopqrstuvwxyz01234",
            "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.abcDEF123_-xyz",
        ];
        for tok in cases {
            let src = format!("note: use {} here\n", tok);
            let (out, n) = mask(&src, "notes.md");
            assert_eq!(n, 1, "{} 应被遮蔽: {}", tok, out);
            assert!(!out.contains(tok) && out.contains(MASK));
            assert!(out.starts_with("note: use ") && out.ends_with(" here\n"));
        }
    }

    #[test]
    fn bearer_token_is_masked() {
        let (out, n) = mask("curl -H \"Authorization: Bearer abcdef0123456789xyz\" url\n", "run.sh");
        assert_eq!(n, 1);
        assert!(!out.contains("abcdef0123456789xyz") && out.contains("Bearer"));
        let (short, n2) = mask("Bearer shorttoken\n", "run.sh");
        assert_eq!(n2, 0);
        assert_eq!(short, "Bearer shorttoken\n");
    }

    #[test]
    fn plain_text_and_short_strings_are_not_masked() {
        let src = "sk-short\nghp_tiny\nAKIA123\nplain words and 12345 numbers\nhttps://example.com/a:b=c\nask-me-anything-about-things-please\n";
        let (out, n) = mask(src, "notes.md");
        assert_eq!(n, 0, "{}", out);
        assert_eq!(out, src);
    }

    #[test]
    fn private_key_block_is_masked_whole() {
        let src = "before\n-----BEGIN RSA PRIVATE KEY-----\nMIIEabc\nDEFghi\n-----END RSA PRIVATE KEY-----\nafter\n";
        let (out, n) = mask(src, "id_rsa");
        assert_eq!(n, 1);
        assert!(!out.contains("MIIEabc") && !out.contains("DEFghi"));
        assert!(out.contains("-----BEGIN RSA PRIVATE KEY-----") && out.contains("-----END RSA PRIVATE KEY-----"));
        assert!(out.starts_with("before\n") && out.ends_with("after\n"));
    }

    #[test]
    fn unterminated_private_key_block_masks_to_the_end() {
        let (out, n) = mask("-----BEGIN PRIVATE KEY-----\nAAAA\nBBBB\n", "k.pem");
        assert_eq!(n, 1);
        assert!(!out.contains("AAAA") && !out.contains("BBBB"));
    }

    #[test]
    fn content_without_secrets_is_returned_unchanged_with_zero() {
        let src = "line one\r\nline two\r\n\r\nno newline at end";
        let (out, n) = mask(src, "a.json");
        assert_eq!(n, 0);
        assert_eq!(out, src);
    }

    #[test]
    fn crlf_line_endings_are_preserved_when_masking() {
        let (out, n) = mask("{\r\n  \"token\": \"abc\"\r\n}\r\n", "a.json");
        assert_eq!(n, 1);
        assert_eq!(out, format!("{{\r\n  \"token\": \"{}\"\r\n}}\r\n", MASK));
    }

    #[test]
    fn masked_output_never_contains_the_original_secret() {
        let secret = "ghp_abcdefghijklmnopqrstuvwxyz0123";
        let src = format!("{{\"token\": \"{0}\", \"note\": \"{0}\"}}", secret);
        let (out, n) = mask(&src, "a.json");
        assert!(n >= 1);
        assert!(!out.contains(secret) && !out.contains("abcdefghij"));
    }

    #[test]
    fn already_masked_content_is_stable() {
        let (once, _) = mask("{\"token\": \"abc\"}", "a.json");
        let (twice, n) = mask(&once, "a.json");
        assert_eq!(n, 0);
        assert_eq!(once, twice);
    }
}

// 阶段 5 审查发现的回归测试（R3）
#[cfg(test)]
mod review_tests {
    use super::*;

    fn mask(content: &str, file: &str) -> (String, usize) {
        mask_secrets(content, Path::new(file))
    }

    #[test]
    fn key_inside_a_quoted_string_keeps_the_closing_quote() {
        let (out, _) = mask("{\"url\": \"https://x?token=abc\", \"m\": 1}", "a.json");
        assert!(out.ends_with("\", \"m\": 1}"), "{}", out);
        assert!(!out.contains("=abc"));
        let (out2, _) = mask("{\"command\": \"FOO_TOKEN=abc npm start\"}", "a.json");
        assert!(out2.ends_with("\"}"), "{}", out2);
    }

    #[test]
    fn url_credentials_are_masked_in_any_file() {
        let (out, n) = mask("DATABASE_URL=postgres://u:hunter2@h:5432/db\n", ".env");
        assert_eq!(n, 1, "{}", out);
        assert!(!out.contains("hunter2"));
        assert!(out.contains("postgres://u:") && out.contains("@h:5432/db"));
        let (plain, n2) = mask("see https://example.com/a:b and git@github.com:x/y\n", "notes.md");
        assert_eq!(n2, 0, "{}", plain);
        let (again, n3) = mask(&out, ".env");
        assert_eq!((again.as_str(), n3), (out.as_str(), 0), "已遮蔽的 URL 再遮蔽应不变");
    }

    #[test]
    fn yaml_block_scalar_secret_is_masked() {
        let src = "db:\n  password: |\n    s3cr3t-line\n    more-secret\n  host: h\n";
        let (out, n) = mask(src, "c.yml");
        assert_eq!(n, 1, "{}", out);
        assert!(!out.contains("s3cr3t-line") && !out.contains("more-secret"));
        assert!(out.contains("password: |") && out.ends_with("  host: h\n"));
    }

    #[test]
    fn pgp_private_key_block_is_masked() {
        let src = "-----BEGIN PGP PRIVATE KEY BLOCK-----\nlQOYBF\nabc\n-----END PGP PRIVATE KEY BLOCK-----\n";
        let (out, n) = mask(src, "key.asc");
        assert_eq!(n, 1);
        assert!(!out.contains("lQOYBF") && out.contains("-----END PGP PRIVATE KEY BLOCK-----"));
    }

    // N2 任务 1.1：mask_text 与按路径判断的 mask_secrets 等价
    #[test]
    fn mask_text_matches_mask_secrets_with_and_without_key_rules() {
        let token = format!("ghp_{}", "abcdefghijklmnopqrstuvwxyz0123");
        let samples = [
            format!("{{\"token\": \"{}\", \"name\": \"demo\"}}\n", token),
            "API_TOKEN=abc123\nPLAIN=1\r\n".to_string(),
            "DATABASE_URL=postgres://u:hunter2@h:5432/db\n".to_string(),
            "-----BEGIN PRIVATE KEY-----\nMIIE\n-----END PRIVATE KEY-----\n".to_string(),
            "db:\n  password: |\n    s3cr3t-line\n  host: h\n".to_string(),
            format!("let auth = \"Bearer {}\";\nlet password = load();\n", token),
            "nothing to see here".to_string(),
        ];
        for s in &samples {
            assert_eq!(mask_text(s, true), mask_secrets(s, Path::new("x.env")), "{}", s);
            assert_eq!(mask_text(s, false), mask_secrets(s, Path::new("x.rs")), "{}", s);
        }
        // 两种模式确实不同：按键名遮蔽只在 key_rules 为真时生效
        assert_eq!(mask_text("API_TOKEN=abc123\n", false).1, 0);
        assert_eq!(mask_text("API_TOKEN=abc123\n", true).1, 1);
    }

    #[test]
    fn unc_paths_are_rejected_before_resolving() {
        let root = std::env::temp_dir();
        for p in [r"\\server\share\x.txt", "//server/share/x.txt"] {
            let err = resolve_in_scope(p, &[root.clone()]).unwrap_err();
            assert!(err.starts_with("路径不合法"), "{} → {}", p, err);
        }
    }
}
