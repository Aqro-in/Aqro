/// Structured semantic block extracted from an agent terminal transcript.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ThreadBlock {
    UserTurn(String),
    ToolCall {
        tool: String,
        target: String,
        body: String,
    },
    CodeFence {
        lang: String,
        code: String,
    },
    DiffBlock {
        header: String,
        lines: Vec<String>,
    },
    Prose(String),
}

fn is_known_tool_name(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "read"
            | "edit"
            | "update"
            | "write"
            | "bash"
            | "shell"
            | "run"
            | "grep"
            | "glob"
            | "search"
            | "find"
            | "list"
            | "webfetch"
            | "websearch"
            | "task"
            | "multiedit"
            | "notebookedit"
            | "diff"
            | "view"
            | "create"
            | "delete"
            | "move"
            | "apply_patch"
            | "tool"
    )
}

fn split_name_and_parens(s: &str) -> Option<(String, String)> {
    let open = s.find('(')?;
    let tool = s[..open].trim();
    if tool.is_empty()
        || !tool
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        return None;
    }
    let after = &s[open + 1..];
    let target = match after.rfind(')') {
        Some(close) => after[..close].trim(),
        None => after.trim(),
    };
    Some((tool.to_string(), target.to_string()))
}

fn parse_tool_banner(line: &str) -> Option<(String, String)> {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return None;
    }

    // Bracketed style: `[Tool: Bash cargo test]` or `[Tool: Read(src/app.rs)]`
    if let Some(rest) = trimmed
        .strip_prefix("[Tool:")
        .or_else(|| trimmed.strip_prefix("[tool:"))
    {
        let inner = rest.trim().trim_end_matches(']').trim();
        if inner.is_empty() {
            return None;
        }
        if let Some(pair) = split_name_and_parens(inner) {
            return Some(pair);
        }
        if let Some((t, arg)) = inner.split_once(|c: char| c.is_whitespace() || c == ':') {
            return Some((
                t.trim().to_string(),
                arg.trim().trim_start_matches(':').trim().to_string(),
            ));
        }
        return Some((inner.to_string(), String::new()));
    }

    // Bullet-prefixed Claude / AGY / OpenCode tool calls: `● Read(src/app.rs)`
    let after_bullet = trimmed
        .strip_prefix('●')
        .or_else(|| trimmed.strip_prefix('⏺'))
        .or_else(|| trimmed.strip_prefix('•'))
        .or_else(|| trimmed.strip_prefix('⚙'))
        .or_else(|| trimmed.strip_prefix('◆'))
        .or_else(|| trimmed.strip_prefix('▸'))
        .or_else(|| trimmed.strip_prefix('▶'));

    let candidate = match after_bullet {
        Some(rest) => rest.trim_start(),
        None => {
            // Unbulleted `Tool: Read(src/app.rs)`
            if let Some(rest) = trimmed
                .strip_prefix("Tool:")
                .or_else(|| trimmed.strip_prefix("tool:"))
            {
                rest.trim_start()
            } else {
                return None;
            }
        }
    };

    if let Some(pair) = split_name_and_parens(candidate) {
        return Some(pair);
    }

    // Known tool name without parens: `▸ Read src/theme.rs` or `● Bash: cargo test`
    if let Some((head, tail)) = candidate.split_once(|c: char| c.is_whitespace() || c == ':') {
        let head_clean = head.trim();
        if is_known_tool_name(head_clean) {
            let target = tail.trim().trim_start_matches(':').trim().to_string();
            return Some((head_clean.to_string(), target));
        }
    }

    None
}

fn parse_user_turn(line: &str) -> Option<String> {
    let trimmed = line.trim_start();
    if let Some(rest) = trimmed.strip_prefix('❯') {
        let content = rest.trim();
        if content.is_empty() {
            return None;
        }
        return Some(content.to_string());
    }
    if trimmed.starts_with("PS ") && trimmed.contains('>') {
        let after_gt = trimmed.split_once('>').map(|(_, r)| r.trim()).unwrap_or("");
        if after_gt.is_empty() {
            return None;
        }
        return Some(trimmed.trim_end().to_string());
    }
    if let Some(rest) = trimmed.strip_prefix('>') {
        // Avoid matching Python REPL `>>>` or `>>` shifts
        if rest.starts_with('>') {
            return None;
        }
        let content = rest.trim();
        if content.is_empty() {
            return None;
        }
        return Some(content.to_string());
    }
    None
}

fn is_empty_prompt_line(line: &str) -> bool {
    let trimmed = line.trim();
    if trimmed == "❯" || trimmed == ">" {
        return true;
    }
    if trimmed.starts_with("PS ") && trimmed.ends_with('>') {
        return true;
    }
    false
}

fn is_tool_indented_line(line: &str) -> bool {
    let trimmed = line.trim_start();
    if trimmed.is_empty() {
        return false;
    }
    line.starts_with("  ")
        || line.starts_with('\t')
        || trimmed.starts_with('⎿')
        || trimmed.starts_with('│')
        || trimmed.starts_with('├')
        || trimmed.starts_with('└')
}

fn is_prose_bullet_start(line: &str) -> bool {
    let trimmed = line.trim_start();
    (trimmed.starts_with("● ") || trimmed.starts_with("⏺ ")) && parse_tool_banner(line).is_none()
}

fn looks_like_diff_start(lines: &[String], idx: usize) -> bool {
    let line = &lines[idx];
    let trimmed = line.trim_start();
    if trimmed.starts_with("diff --git ") || trimmed.starts_with("@@ -") {
        return true;
    }
    if line.starts_with("--- ") {
        if let Some(next) = lines.get(idx + 1) {
            if next.starts_with("+++ ") {
                return true;
            }
        }
    }
    // Check contiguous +/- diff cluster (must include at least one '+' line so markdown `- item` lists don't false-trigger)
    if is_diff_change_line(line) {
        let mut j = idx;
        let mut count = 0usize;
        let mut has_plus = false;
        let mut has_minus = false;
        while j < lines.len() && is_diff_change_line(&lines[j]) {
            if lines[j].starts_with('+') {
                has_plus = true;
            } else if lines[j].starts_with('-') {
                has_minus = true;
            }
            count += 1;
            j += 1;
        }
        if count >= 2 && has_plus && (has_minus || count >= 3) {
            return true;
        }
    }
    false
}

fn is_diff_change_line(line: &str) -> bool {
    (line.starts_with('+') && !line.starts_with("+++"))
        || (line.starts_with('-')
            && !line.starts_with("---")
            && !line.starts_with("- ")
            && !line.starts_with("-- "))
}

fn is_diff_body_line(line: &str) -> bool {
    let trimmed = line.trim_start();
    trimmed.starts_with("diff --git ")
        || line.starts_with("index ")
        || line.starts_with("new file mode")
        || line.starts_with("deleted file mode")
        || line.starts_with("--- ")
        || line.starts_with("+++ ")
        || trimmed.starts_with("@@")
        || line.starts_with('+')
        || (line.starts_with('-') && !line.starts_with("-- "))
        || line.starts_with(' ')
        || line.starts_with("\\ No newline")
}

fn flush_prose(buf: &mut Vec<String>, out: &mut Vec<ThreadBlock>) {
    while buf.first().is_some_and(|l| l.trim().is_empty()) {
        buf.remove(0);
    }
    while buf.last().is_some_and(|l| l.trim().is_empty()) {
        buf.pop();
    }
    if !buf.is_empty() {
        out.push(ThreadBlock::Prose(buf.join("\n")));
        buf.clear();
    }
}

/// Parses clean transcript lines into semantic UI blocks (`UserTurn`, `ToolCall`, `CodeFence`, `DiffBlock`, `Prose`).
pub fn parse_transcript_blocks(lines: &[String]) -> Vec<ThreadBlock> {
    let mut blocks = Vec::new();
    let mut prose_buf: Vec<String> = Vec::new();
    let mut i = 0usize;

    while i < lines.len() {
        let line = &lines[i];
        let trimmed = line.trim_start();

        // 1. Code Fence ```lang
        if let Some(after_ticks) = trimmed.strip_prefix("```") {
            flush_prose(&mut prose_buf, &mut blocks);
            let lang = after_ticks.trim().to_string();
            let lang = if lang.is_empty() {
                "plain".to_string()
            } else {
                lang
            };
            i += 1;
            let mut code_lines = Vec::new();
            while i < lines.len() {
                if lines[i].trim_start().starts_with("```") {
                    i += 1;
                    break;
                }
                code_lines.push(lines[i].clone());
                i += 1;
            }
            blocks.push(ThreadBlock::CodeFence {
                lang,
                code: code_lines.join("\n"),
            });
            continue;
        }

        // 2. Tool Call Banner
        if let Some((tool, target)) = parse_tool_banner(line) {
            flush_prose(&mut prose_buf, &mut blocks);
            i += 1;
            let mut body_lines = Vec::new();
            let mut saw_blank = false;
            while i < lines.len() {
                let cur = &lines[i];
                let cur_trim = cur.trim();
                if cur_trim.is_empty() {
                    saw_blank = true;
                    // Look ahead to see if indented tool output continues after blank line(s)
                    let mut k = i + 1;
                    while k < lines.len() && lines[k].trim().is_empty() {
                        k += 1;
                    }
                    if k < lines.len() && is_tool_indented_line(&lines[k]) {
                        body_lines.push(String::new());
                        i += 1;
                        continue;
                    }
                    break;
                }
                if cur.trim_start().starts_with("```")
                    || parse_tool_banner(cur).is_some()
                    || parse_user_turn(cur).is_some()
                    || is_empty_prompt_line(cur)
                    || is_prose_bullet_start(cur)
                    || cur.trim_start().starts_with("diff --git ")
                {
                    break;
                }
                if saw_blank && !is_tool_indented_line(cur) {
                    break;
                }
                saw_blank = false;
                body_lines.push(cur.trim_end().to_string());
                i += 1;
            }
            while body_lines.last().is_some_and(|l| l.trim().is_empty()) {
                body_lines.pop();
            }
            blocks.push(ThreadBlock::ToolCall {
                tool,
                target,
                body: body_lines.join("\n"),
            });
            continue;
        }

        // 3. User Turn Prompt (`>` / `❯` / `PS `)
        if let Some(prompt_txt) = parse_user_turn(line) {
            flush_prose(&mut prose_buf, &mut blocks);
            blocks.push(ThreadBlock::UserTurn(prompt_txt));
            i += 1;
            continue;
        }
        if is_empty_prompt_line(line) {
            i += 1;
            continue;
        }

        // 4. Unified Diff Block
        if looks_like_diff_start(lines, i) {
            flush_prose(&mut prose_buf, &mut blocks);
            let header = if trimmed.starts_with("diff --git ") || trimmed.starts_with("@@") {
                trimmed.to_string()
            } else if line.starts_with("--- ") {
                lines
                    .get(i + 1)
                    .map(|next| next.trim().to_string())
                    .unwrap_or_else(|| trimmed.to_string())
            } else {
                "Unified Diff".to_string()
            };

            let start_i = i;
            let mut diff_lines = Vec::new();
            while i < lines.len() {
                let cur = &lines[i];
                if cur.trim().is_empty() {
                    let mut k = i + 1;
                    while k < lines.len() && lines[k].trim().is_empty() {
                        k += 1;
                    }
                    if k < lines.len()
                        && (lines[k].trim_start().starts_with("@@")
                            || lines[k].trim_start().starts_with("diff --git ")
                            || is_diff_change_line(&lines[k]))
                    {
                        diff_lines.push(String::new());
                        i += 1;
                        continue;
                    }
                    break;
                }
                if cur.trim_start().starts_with("```")
                    || parse_tool_banner(cur).is_some()
                    || parse_user_turn(cur).is_some()
                    || is_empty_prompt_line(cur)
                {
                    break;
                }
                if !is_diff_body_line(cur) {
                    break;
                }
                diff_lines.push(cur.clone());
                i += 1;
            }
            while diff_lines.last().is_some_and(|l| l.trim().is_empty()) {
                diff_lines.pop();
            }
            if i == start_i {
                prose_buf.push(lines[i].clone());
                i += 1;
                continue;
            }
            blocks.push(ThreadBlock::DiffBlock {
                header,
                lines: diff_lines,
            });
            continue;
        }

        // 5. Prose
        prose_buf.push(line.clone());
        i += 1;
    }

    flush_prose(&mut prose_buf, &mut blocks);
    blocks
}

#[cfg(test)]
mod tests {
    use super::*;

    fn to_lines(raw: &str) -> Vec<String> {
        raw.lines().map(ToString::to_string).collect()
    }

    #[test]
    fn parses_user_turns_and_skips_empty_prompts() {
        let lines = to_lines(
            "❯ Fix auth bug\nWorking on it.\n> explain syntax.rs\nPS C:\\repo> cargo check\n❯\n",
        );
        let blocks = parse_transcript_blocks(&lines);
        assert_eq!(blocks.len(), 4);
        assert_eq!(blocks[0], ThreadBlock::UserTurn("Fix auth bug".into()));
        assert_eq!(blocks[1], ThreadBlock::Prose("Working on it.".into()));
        assert_eq!(blocks[2], ThreadBlock::UserTurn("explain syntax.rs".into()));
        assert_eq!(
            blocks[3],
            ThreadBlock::UserTurn("PS C:\\repo> cargo check".into())
        );
    }

    #[test]
    fn parses_tool_calls_across_claude_agy_and_opencode_formats() {
        let lines = to_lines(
            "● Read(src/theme.rs)\n  ⎿ Read 601 lines\n  pub struct ThemePalette\n\n● I analyzed the palette.\n[Tool: Bash cargo test]\nrunning 40 tests\ntest result: ok\n\n● Edit(src/app.rs)\n  - old\n  + new\n",
        );
        let blocks = parse_transcript_blocks(&lines);
        assert_eq!(blocks.len(), 4);
        assert_eq!(
            blocks[0],
            ThreadBlock::ToolCall {
                tool: "Read".into(),
                target: "src/theme.rs".into(),
                body: "  ⎿ Read 601 lines\n  pub struct ThemePalette".into(),
            }
        );
        assert_eq!(
            blocks[1],
            ThreadBlock::Prose("● I analyzed the palette.".into())
        );
        assert_eq!(
            blocks[2],
            ThreadBlock::ToolCall {
                tool: "Bash".into(),
                target: "cargo test".into(),
                body: "running 40 tests\ntest result: ok".into(),
            }
        );
        assert_eq!(
            blocks[3],
            ThreadBlock::ToolCall {
                tool: "Edit".into(),
                target: "src/app.rs".into(),
                body: "  - old\n  + new".into(),
            }
        );
    }

    #[test]
    fn parses_code_fences_and_unclosed_fence_at_eof() {
        let lines = to_lines(
            "Here is the snippet:\n```rust\nfn main() {\n    println!(\"hi\");\n}\n```\nDone.\n```json\n{\"a\": 1}",
        );
        let blocks = parse_transcript_blocks(&lines);
        assert_eq!(blocks.len(), 4);
        assert_eq!(blocks[0], ThreadBlock::Prose("Here is the snippet:".into()));
        assert_eq!(
            blocks[1],
            ThreadBlock::CodeFence {
                lang: "rust".into(),
                code: "fn main() {\n    println!(\"hi\");\n}".into(),
            }
        );
        assert_eq!(blocks[2], ThreadBlock::Prose("Done.".into()));
        assert_eq!(
            blocks[3],
            ThreadBlock::CodeFence {
                lang: "json".into(),
                code: "{\"a\": 1}".into(),
            }
        );
    }

    #[test]
    fn parses_unified_diffs_without_false_positive_on_markdown_lists() {
        let lines = to_lines(
            "Summary:\n- First bullet\n- Second bullet\n\ndiff --git a/src/lib.rs b/src/lib.rs\n--- a/src/lib.rs\n+++ b/src/lib.rs\n@@ -1,2 +1,2 @@\n-old_call();\n+new_call();\n\nAlso inline cluster:\n-old\n+new\n",
        );
        let blocks = parse_transcript_blocks(&lines);
        assert_eq!(blocks.len(), 4);
        assert_eq!(
            blocks[0],
            ThreadBlock::Prose("Summary:\n- First bullet\n- Second bullet".into())
        );
        assert!(matches!(
            &blocks[1],
            ThreadBlock::DiffBlock { header, lines }
                if header == "diff --git a/src/lib.rs b/src/lib.rs" && lines.len() == 6
        ));
        assert_eq!(blocks[2], ThreadBlock::Prose("Also inline cluster:".into()));
        assert_eq!(
            blocks[3],
            ThreadBlock::DiffBlock {
                header: "Unified Diff".into(),
                lines: vec!["-old".into(), "+new".into()],
            }
        );
    }

    #[test]
    fn sql_comment_before_plus_line_never_loops_infinitely() {
        let lines = to_lines("-- SQL comment\n+added line\n-- another flag\n+second");
        let blocks = parse_transcript_blocks(&lines);
        assert_eq!(blocks.len(), 1);
        assert!(matches!(blocks[0], ThreadBlock::Prose(_)));
    }
}
