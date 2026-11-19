use regex::Regex;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

use crate::managers::git::resolve_safe_repo_file;
use crate::managers::{apply_no_window, system32_exe};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TerminalLinkKind {
    Url(String),
    FileLine {
        path: String,
        line: usize,
        col: Option<usize>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DetectedLink {
    pub col_start: usize,
    pub col_end: usize,
    pub kind: TerminalLinkKind,
    pub display: String,
}

fn url_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r#"https?://[^\s<>"'`\x00-\x1f]+"#).expect("valid URL regex")
    })
}

fn python_trace_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r#"File\s+["']([^"'\r\n]+)["'],\s+line\s+(\d+)"#)
            .expect("valid Python traceback regex")
    })
}

fn paren_file_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r#"((?:[A-Za-z]:[/\\]|\.{1,2}[/\\]|/)?(?:[\w.@~+-]+[/\\])*[\w.@~+-]+\.[A-Za-z0-9]*[A-Za-z][A-Za-z0-9]{0,11})\((\d+),(\d+)\)"#,
        )
        .expect("valid paren file:line regex")
    })
}

fn colon_file_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r#"((?:[A-Za-z]:[/\\]|\.{1,2}[/\\]|/)?(?:[\w.@~+-]+[/\\])*[\w.@~+-]+\.[A-Za-z0-9]*[A-Za-z][A-Za-z0-9]{0,11}):(\d+)(?::(\d+))?"#,
        )
        .expect("valid colon file:line regex")
    })
}

fn trim_url_trailing_punct(raw: &str) -> &str {
    let mut s = raw;
    loop {
        let trimmed = s.trim_end_matches(['.', ',', ';', ':', '!', '?', '\'', '"']);
        if trimmed.len() != s.len() {
            s = trimmed;
            continue;
        }
        if s.ends_with(')') {
            let opens = s.matches('(').count();
            let closes = s.matches(')').count();
            if closes > opens {
                s = &s[..s.len() - 1];
                continue;
            }
        }
        if s.ends_with(']') {
            let opens = s.matches('[').count();
            let closes = s.matches(']').count();
            if closes > opens {
                s = &s[..s.len() - 1];
                continue;
            }
        }
        if s.ends_with('}') {
            let opens = s.matches('{').count();
            let closes = s.matches('}').count();
            if closes > opens {
                s = &s[..s.len() - 1];
                continue;
            }
        }
        break;
    }
    s
}

#[inline]
fn overlaps(ranges: &[(usize, usize)], start: usize, end: usize) -> bool {
    ranges.iter().any(|&(rs, re)| start < re && end > rs)
}

#[inline]
fn byte_to_char_col(line_text: &str, byte_idx: usize) -> usize {
    line_text[..byte_idx].chars().count()
}

/// Scans a single terminal line for HTTP(S) URLs and Rust/TS/JS/Python/Go `file:line(:col)` references.
pub fn scan_line_links(line_text: &str) -> Vec<DetectedLink> {
    if line_text.is_empty() {
        return Vec::new();
    }

    let mut occupied: Vec<(usize, usize)> = Vec::new();
    let mut links: Vec<DetectedLink> = Vec::new();

    // 1. HTTP / HTTPS URLs
    for m in url_regex().find_iter(line_text) {
        let clean = trim_url_trailing_punct(m.as_str());
        if clean.len() <= "https://".len() && clean.eq_ignore_ascii_case("https://") {
            continue;
        }
        if clean.eq_ignore_ascii_case("http://") || clean.is_empty() {
            continue;
        }
        let b_start = m.start();
        let b_end = b_start + clean.len();
        occupied.push((b_start, b_end));
        links.push(DetectedLink {
            col_start: byte_to_char_col(line_text, b_start),
            col_end: byte_to_char_col(line_text, b_end),
            kind: TerminalLinkKind::Url(clean.to_string()),
            display: clean.to_string(),
        });
    }

    // 2. Python tracebacks: File "path.py", line 88
    for caps in python_trace_regex().captures_iter(line_text) {
        let Some(full) = caps.get(0) else { continue };
        let Some(path_m) = caps.get(1) else { continue };
        let Some(line_m) = caps.get(2) else { continue };
        if overlaps(&occupied, full.start(), full.end()) {
            continue;
        }
        let Ok(line_num) = line_m.as_str().parse::<usize>() else {
            continue;
        };
        if line_num == 0 {
            continue;
        }
        occupied.push((full.start(), full.end()));
        let path = path_m.as_str().to_string();
        links.push(DetectedLink {
            col_start: byte_to_char_col(line_text, full.start()),
            col_end: byte_to_char_col(line_text, full.end()),
            display: format!("{path}:{line_num}"),
            kind: TerminalLinkKind::FileLine {
                path,
                line: line_num,
                col: None,
            },
        });
    }

    // 3. TypeScript / MSBuild / C#: path(line,col)
    for caps in paren_file_regex().captures_iter(line_text) {
        let Some(full) = caps.get(0) else { continue };
        let Some(path_m) = caps.get(1) else { continue };
        let Some(line_m) = caps.get(2) else { continue };
        let Some(col_m) = caps.get(3) else { continue };
        if overlaps(&occupied, full.start(), full.end()) {
            continue;
        }
        if full.as_str().starts_with('/') && line_text[..full.start()].ends_with(":/") {
            continue;
        }
        let Ok(line_num) = line_m.as_str().parse::<usize>() else {
            continue;
        };
        let Ok(col_num) = col_m.as_str().parse::<usize>() else {
            continue;
        };
        if line_num == 0 {
            continue;
        }
        occupied.push((full.start(), full.end()));
        let path = path_m.as_str().to_string();
        links.push(DetectedLink {
            col_start: byte_to_char_col(line_text, full.start()),
            col_end: byte_to_char_col(line_text, full.end()),
            display: format!("{path}:{line_num}:{col_num}"),
            kind: TerminalLinkKind::FileLine {
                path,
                line: line_num,
                col: Some(col_num),
            },
        });
    }

    // 4. Rust / Go / Vite / GCC / Node: path:line(:col)
    for caps in colon_file_regex().captures_iter(line_text) {
        let Some(full) = caps.get(0) else { continue };
        let Some(path_m) = caps.get(1) else { continue };
        let Some(line_m) = caps.get(2) else { continue };
        if overlaps(&occupied, full.start(), full.end()) {
            continue;
        }
        if full.as_str().starts_with('/') && line_text[..full.start()].ends_with(":/") {
            continue;
        }
        let Ok(line_num) = line_m.as_str().parse::<usize>() else {
            continue;
        };
        if line_num == 0 {
            continue;
        }
        let col_num = caps.get(3).and_then(|c| c.as_str().parse::<usize>().ok());
        occupied.push((full.start(), full.end()));
        let path = path_m.as_str().to_string();
        let display = match col_num {
            Some(c) => format!("{path}:{line_num}:{c}"),
            None => format!("{path}:{line_num}"),
        };
        links.push(DetectedLink {
            col_start: byte_to_char_col(line_text, full.start()),
            col_end: byte_to_char_col(line_text, full.end()),
            kind: TerminalLinkKind::FileLine {
                path,
                line: line_num,
                col: col_num,
            },
            display,
        });
    }

    links.sort_by_key(|l| l.col_start);
    links
}

fn find_git_ancestor(canon_cwd: &Path) -> Option<PathBuf> {
    for (depth, dir) in canon_cwd.ancestors().enumerate() {
        if depth > 16 {
            break;
        }
        if dir.join(".git").exists() {
            return Some(dir.to_path_buf());
        }
    }
    None
}

/// Safely resolves a detected terminal file path inside `cwd` or its enclosing git repo root.
/// Rejects traversal (`..`), symlinks, non-existent targets, and external absolute paths.
pub fn resolve_link_file(cwd: &str, raw_path: &str) -> Option<PathBuf> {
    let trimmed = raw_path.trim();
    if trimmed.is_empty() || trimmed.contains('\0') {
        return None;
    }

    let candidate_path = Path::new(trimmed);
    if !candidate_path.is_absolute() {
        if let Some(safe) = resolve_safe_repo_file(cwd, trimmed) {
            if safe.is_file() {
                return Some(safe);
            }
        }
        if let Some(stripped) = trimmed
            .strip_prefix("a/")
            .or_else(|| trimmed.strip_prefix("b/"))
        {
            if let Some(safe) = resolve_safe_repo_file(cwd, stripped) {
                if safe.is_file() {
                    return Some(safe);
                }
            }
        }
        if let Ok(canon_cwd) = Path::new(cwd).canonicalize() {
            if let Some(repo_root) = find_git_ancestor(&canon_cwd) {
                let root_str = repo_root.to_string_lossy();
                if let Some(safe) = resolve_safe_repo_file(&root_str, trimmed) {
                    if safe.is_file() {
                        return Some(safe);
                    }
                }
            }
        }
        return None;
    }

    if let Ok(meta) = std::fs::symlink_metadata(candidate_path) {
        if meta.file_type().is_symlink() {
            return None;
        }
    }
    let canon_cwd = Path::new(cwd).canonicalize().ok()?;
    let canon_target = candidate_path.canonicalize().ok()?;
    if !canon_target.is_file() {
        return None;
    }
    if canon_target.starts_with(&canon_cwd) {
        return Some(canon_target);
    }
    if let Some(repo_root) = find_git_ancestor(&canon_cwd) {
        if canon_target.starts_with(&repo_root) {
            return Some(canon_target);
        }
    }
    None
}

/// Validates that an external URI is strictly `http://` or `https://` with no control bytes,
/// whitespace, or quotes.
pub fn validate_safe_external_url(uri: &str) -> Result<String, String> {
    let trimmed = uri.trim();
    if trimmed.is_empty() {
        return Err("Empty URL".to_string());
    }
    if trimmed
        .chars()
        .any(|c| c.is_control() || c.is_whitespace() || matches!(c, '"' | '\'' | '`'))
    {
        return Err("Rejected URL containing unsafe control, whitespace, or quote characters".to_string());
    }

    let lower = trimmed.to_ascii_lowercase();
    let rest = if let Some(r) = lower.strip_prefix("https://") {
        r
    } else if let Some(r) = lower.strip_prefix("http://") {
        r
    } else {
        return Err("Security policy: Only http:// and https:// URLs may be opened".to_string());
    };

    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.is_empty() {
        return Err("Invalid URL host".to_string());
    }

    Ok(trimmed.to_string())
}

/// Safely opens an `http://` or `https://` URI in the default browser with zero shell invocation.
pub fn open_safe_external_url(uri: &str) -> Result<(), String> {
    let valid_uri = validate_safe_external_url(uri)?;

    #[cfg(target_os = "windows")]
    {
        let mut cmd = Command::new(system32_exe("rundll32.exe"));
        cmd.args(["url.dll,FileProtocolHandler", &valid_uri]);
        apply_no_window(&mut cmd);
        cmd.spawn()
            .map(|_| ())
            .map_err(|e| format!("Failed to open browser: {e}"))
    }
    #[cfg(target_os = "macos")]
    {
        Command::new("open")
            .arg(&valid_uri)
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("Failed to open browser: {e}"))
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        Command::new("xdg-open")
            .arg(&valid_uri)
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("Failed to open browser: {e}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scans_urls_and_multilang_file_traces() {
        let rust_line = "  --> src/ui/terminal_view.rs:391:17";
        let links = scan_line_links(rust_line);
        assert_eq!(links.len(), 1);
        assert_eq!(links[0].col_start, 6);
        assert_eq!(
            links[0].kind,
            TerminalLinkKind::FileLine {
                path: "src/ui/terminal_view.rs".to_string(),
                line: 391,
                col: Some(17),
            }
        );

        let ts_line = "src/App.tsx(42,10): error TS2322";
        let ts_links = scan_line_links(ts_line);
        assert_eq!(ts_links.len(), 1);
        assert_eq!(
            ts_links[0].kind,
            TerminalLinkKind::FileLine {
                path: "src/App.tsx".to_string(),
                line: 42,
                col: Some(10),
            }
        );

        let py_line = r#"  File "server/main.py", line 88, in handle"#;
        let py_links = scan_line_links(py_line);
        assert_eq!(py_links.len(), 1);
        assert_eq!(
            py_links[0].kind,
            TerminalLinkKind::FileLine {
                path: "server/main.py".to_string(),
                line: 88,
                col: None,
            }
        );

        let go_and_url = "│ See (https://docs.rs/egui/latest) and main.go:22:5:";
        let mixed = scan_line_links(go_and_url);
        assert_eq!(mixed.len(), 2);
        assert_eq!(
            mixed[0].kind,
            TerminalLinkKind::Url("https://docs.rs/egui/latest".to_string())
        );
        assert_eq!(mixed[0].col_start, 7);
        assert_eq!(
            mixed[1].kind,
            TerminalLinkKind::FileLine {
                path: "main.go".to_string(),
                line: 22,
                col: Some(5),
            }
        );

        // IP:port should not false-match as a file:line
        assert!(scan_line_links("Listening on http://127.0.0.1:8080/api").len() == 1);
        assert!(scan_line_links("Address 192.168.1.1:8080 ready").is_empty());
    }

    #[test]
    fn resolves_only_existing_safe_repo_files() {
        let cwd = std::env::current_dir().unwrap();
        let cwd_str = cwd.to_string_lossy();
        assert!(resolve_link_file(&cwd_str, "Cargo.toml").is_some());
        assert!(resolve_link_file(&cwd_str, "../outside.txt").is_none());
        assert!(resolve_link_file(&cwd_str, "definitely_missing_12345.rs").is_none());
        #[cfg(target_os = "windows")]
        assert!(resolve_link_file(&cwd_str, r"C:\Windows\win.ini").is_none());
    }

    #[test]
    fn url_validator_blocks_unsafe_schemes_and_quotes() {
        assert!(validate_safe_external_url("https://github.com/aqro/cli?tab=1").is_ok());
        assert!(validate_safe_external_url("http://localhost:3000/status").is_ok());
        for bad in [
            "file:///etc/passwd",
            "javascript:alert(1)",
            "ms-msdt:/id PCWDiagnostic",
            "https://example.com/\"calc\"",
            "https://example.com/'bad'",
            "https://example.com/\nevil",
            "https://example.com/with space",
            "https://",
        ] {
            assert!(
                open_safe_external_url(bad).is_err(),
                "Expected URL to be blocked: {bad}"
            );
        }
    }
}
