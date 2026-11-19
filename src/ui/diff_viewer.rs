use egui::{
    Color32, CornerRadius, CursorIcon, FontFamily, FontId, Key, Margin, Modifiers, RichText,
    Stroke, StrokeKind, Ui,
};
use similar::{ChangeTag, TextDiff};
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::ops::Range;
use std::sync::Arc;

use crate::managers::git::{build_partial_hunk_patch, GitRequest};
use crate::theme::{border_muted, border_subtle, palette, with_alpha, ThemePalette};
use crate::ui::drawers::GitUiState;
use crate::ui::syntax::{detect_lang_from_path, highlight_line_spans};

const ROW_HEIGHT: f32 = 21.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DiffViewMode {
    #[default]
    Split,
    Unified,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InlineComment {
    pub id: String,
    pub file_path: String,
    pub line_no: u32,
    pub excerpt: String,
    pub body: String,
}

#[derive(Debug, Clone)]
pub enum DiffStudioAction {
    None,
    Close,
    Request(GitRequest),
    ConfirmDiscardFile { cwd: String, path: String },
    SendReview { cwd: String, payload: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CellKind {
    Context,
    Added,
    Removed,
    Empty,
}

#[derive(Debug, Clone)]
pub struct SplitCell {
    pub line_no: Option<u32>,
    pub text: String,
    pub kind: CellKind,
    pub word_ranges: Vec<Range<usize>>,
}

impl SplitCell {
    fn empty() -> Self {
        Self {
            line_no: None,
            text: String::new(),
            kind: CellKind::Empty,
            word_ranges: Vec::new(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct SplitDiffRow {
    pub left: SplitCell,
    pub right: SplitCell,
    #[allow(dead_code)]
    pub raw_line_idx: usize,
}

#[derive(Debug, Clone)]
pub struct ParsedDiffHunk {
    pub header: String,
    #[allow(dead_code)]
    pub old_start: u32,
    #[allow(dead_code)]
    pub new_start: u32,
    pub raw_lines: Vec<String>,
    pub split_rows: Vec<SplitDiffRow>,
    pub unified_rows: Vec<UnifiedDiffRow>,
}

#[derive(Debug, Clone)]
pub struct UnifiedDiffRow {
    pub old_line: Option<u32>,
    pub new_line: Option<u32>,
    pub prefix: char,
    pub text: String,
    pub kind: CellKind,
    pub word_ranges: Vec<Range<usize>>,
}

#[derive(Debug, Clone)]
pub struct DiffFileSection {
    pub file_path: String,
    pub file_header: String,
    pub lang: &'static str,
    pub insertions: usize,
    pub deletions: usize,
    pub hunks: Vec<ParsedDiffHunk>,
    pub info_lines: Vec<String>,
}

#[derive(Debug, Clone, Default)]
pub struct ParsedDiffDoc {
    pub preamble: Vec<String>,
    pub files: Vec<DiffFileSection>,
    pub preview_lines: Vec<String>,
    pub preview_lang: &'static str,
}

#[derive(Clone, Default)]
struct DiffStudioUiCache {
    doc_hash: u64,
    doc: Arc<ParsedDiffDoc>,
    scrolled_key: Option<(u64, Option<usize>)>,
    jump_to_file: Option<usize>,
    jump_to_target: bool,
    confirm_discard_hunk: Option<(usize, usize)>,
    focus_draft_once: bool,
}

enum DisplayRow<'a> {
    InfoLine(&'a str),
    FileHeader {
        #[allow(dead_code)]
        file_idx: usize,
        file: &'a DiffFileSection,
    },
    HunkHeader {
        file_idx: usize,
        hunk_idx: usize,
        file: &'a DiffFileSection,
        hunk: &'a ParsedDiffHunk,
    },
    SplitRow {
        file_path: &'a str,
        lang: &'a str,
        row: &'a SplitDiffRow,
    },
    UnifiedRow {
        file_path: &'a str,
        lang: &'a str,
        row: &'a UnifiedDiffRow,
    },
    PreviewLine {
        file_path: &'a str,
        lang: &'a str,
        line_no: u32,
        text: &'a str,
        is_target: bool,
    },
    CommentItem {
        comment_idx: usize,
        comment: &'a InlineComment,
    },
    DraftHeader {
        file_path: String,
        line_no: u32,
    },
    DraftInput,
}

fn hash_doc_key(
    cwd: &str,
    title: &str,
    file_path: Option<&str>,
    is_file_preview: bool,
    diff: &str,
) -> u64 {
    let mut hasher = DefaultHasher::new();
    cwd.hash(&mut hasher);
    title.hash(&mut hasher);
    file_path.hash(&mut hasher);
    is_file_preview.hash(&mut hasher);
    diff.hash(&mut hasher);
    hasher.finish()
}

fn strip_diff_path_prefix(raw: &str, expected_prefix: char) -> String {
    let trimmed = raw.trim();
    if trimmed == "/dev/null" {
        return "/dev/null".to_string();
    }
    let unquoted = if trimmed.starts_with('"') && trimmed.ends_with('"') && trimmed.len() >= 2 {
        &trimmed[1..trimmed.len() - 1]
    } else {
        trimmed
    };
    let pref = format!("{expected_prefix}/");
    unquoted
        .strip_prefix(&pref)
        .unwrap_or(unquoted)
        .to_string()
}

fn parse_hunk_starts(header: &str) -> (u32, u32) {
    let Some(after_at) = header.strip_prefix("@@ ") else {
        return (1, 1);
    };
    let Some((ranges, _)) = after_at.split_once(" @@") else {
        return (1, 1);
    };
    let mut parts = ranges.split_whitespace();
    let old_start = parts
        .next()
        .and_then(|s| s.strip_prefix('-'))
        .and_then(|s| s.split(',').next())
        .and_then(|s| s.parse::<u32>().ok())
        .unwrap_or(1);
    let new_start = parts
        .next()
        .and_then(|s| s.strip_prefix('+'))
        .and_then(|s| s.split(',').next())
        .and_then(|s| s.parse::<u32>().ok())
        .unwrap_or(1);
    (old_start, new_start)
}

fn compute_word_diff_ranges(old_line: &str, new_line: &str) -> (Vec<Range<usize>>, Vec<Range<usize>>) {
    if old_line.len() > 2000 || new_line.len() > 2000 || old_line == new_line {
        return (Vec::new(), Vec::new());
    }
    let diff = TextDiff::from_words(old_line, new_line);
    let mut old_ranges = Vec::new();
    let mut new_ranges = Vec::new();
    let mut old_pos = 0usize;
    let mut new_pos = 0usize;
    for ch in diff.iter_all_changes() {
        let len = ch.value().len();
        match ch.tag() {
            ChangeTag::Equal => {
                old_pos += len;
                new_pos += len;
            }
            ChangeTag::Delete => {
                if len > 0 {
                    old_ranges.push(old_pos..old_pos + len);
                }
                old_pos += len;
            }
            ChangeTag::Insert => {
                if len > 0 {
                    new_ranges.push(new_pos..new_pos + len);
                }
                new_pos += len;
            }
        }
    }
    (old_ranges, new_ranges)
}

fn flush_hunk_change_block(
    del_buf: &mut Vec<(u32, String, usize)>,
    add_buf: &mut Vec<(u32, String, usize)>,
    split_rows: &mut Vec<SplitDiffRow>,
    unified_rows: &mut Vec<UnifiedDiffRow>,
) {
    if del_buf.is_empty() && add_buf.is_empty() {
        return;
    }

    let max_len = del_buf.len().max(add_buf.len());
    let mut del_word_map: Vec<Vec<Range<usize>>> = vec![Vec::new(); del_buf.len()];
    let mut add_word_map: Vec<Vec<Range<usize>>> = vec![Vec::new(); add_buf.len()];

    for i in 0..max_len {
        let d = del_buf.get(i);
        let a = add_buf.get(i);
        match (d, a) {
            (Some((old_no, old_txt, _)), Some((new_no, new_txt, add_raw_idx))) => {
                let (old_wr, new_wr) = compute_word_diff_ranges(old_txt, new_txt);
                del_word_map[i] = old_wr.clone();
                add_word_map[i] = new_wr.clone();
                split_rows.push(SplitDiffRow {
                    left: SplitCell {
                        line_no: Some(*old_no),
                        text: old_txt.clone(),
                        kind: CellKind::Removed,
                        word_ranges: old_wr,
                    },
                    right: SplitCell {
                        line_no: Some(*new_no),
                        text: new_txt.clone(),
                        kind: CellKind::Added,
                        word_ranges: new_wr,
                    },
                    raw_line_idx: *add_raw_idx,
                });
            }
            (Some((old_no, old_txt, del_raw_idx)), None) => {
                split_rows.push(SplitDiffRow {
                    left: SplitCell {
                        line_no: Some(*old_no),
                        text: old_txt.clone(),
                        kind: CellKind::Removed,
                        word_ranges: Vec::new(),
                    },
                    right: SplitCell::empty(),
                    raw_line_idx: *del_raw_idx,
                });
            }
            (None, Some((new_no, new_txt, add_raw_idx))) => {
                split_rows.push(SplitDiffRow {
                    left: SplitCell::empty(),
                    right: SplitCell {
                        line_no: Some(*new_no),
                        text: new_txt.clone(),
                        kind: CellKind::Added,
                        word_ranges: Vec::new(),
                    },
                    raw_line_idx: *add_raw_idx,
                });
            }
            (None, None) => {}
        }
    }

    for (idx, (old_no, old_txt, _)) in del_buf.iter().enumerate() {
        unified_rows.push(UnifiedDiffRow {
            old_line: Some(*old_no),
            new_line: None,
            prefix: '-',
            text: old_txt.clone(),
            kind: CellKind::Removed,
            word_ranges: std::mem::take(&mut del_word_map[idx]),
        });
    }
    for (idx, (new_no, new_txt, _)) in add_buf.iter().enumerate() {
        unified_rows.push(UnifiedDiffRow {
            old_line: None,
            new_line: Some(*new_no),
            prefix: '+',
            text: new_txt.clone(),
            kind: CellKind::Added,
            word_ranges: std::mem::take(&mut add_word_map[idx]),
        });
    }

    del_buf.clear();
    add_buf.clear();
}

fn finalize_hunk(
    header: String,
    raw_lines: Vec<String>,
) -> (ParsedDiffHunk, usize, usize) {
    let (old_start, new_start) = parse_hunk_starts(&header);
    let mut old_no = old_start.max(1);
    let mut new_no = new_start.max(1);
    let mut insertions = 0usize;
    let mut deletions = 0usize;

    let mut split_rows = Vec::with_capacity(raw_lines.len());
    let mut unified_rows = Vec::with_capacity(raw_lines.len());
    let mut del_buf: Vec<(u32, String, usize)> = Vec::new();
    let mut add_buf: Vec<(u32, String, usize)> = Vec::new();

    for (raw_idx, raw) in raw_lines.iter().enumerate() {
        if let Some(txt) = raw.strip_prefix('-') {
            deletions += 1;
            del_buf.push((old_no, txt.to_string(), raw_idx));
            old_no += 1;
        } else if let Some(txt) = raw.strip_prefix('+') {
            insertions += 1;
            add_buf.push((new_no, txt.to_string(), raw_idx));
            new_no += 1;
        } else if raw.starts_with('\\') {
            flush_hunk_change_block(&mut del_buf, &mut add_buf, &mut split_rows, &mut unified_rows);
            unified_rows.push(UnifiedDiffRow {
                old_line: None,
                new_line: None,
                prefix: '\\',
                text: raw.clone(),
                kind: CellKind::Context,
                word_ranges: Vec::new(),
            });
            split_rows.push(SplitDiffRow {
                left: SplitCell {
                    line_no: None,
                    text: raw.clone(),
                    kind: CellKind::Context,
                    word_ranges: Vec::new(),
                },
                right: SplitCell {
                    line_no: None,
                    text: raw.clone(),
                    kind: CellKind::Context,
                    word_ranges: Vec::new(),
                },
                raw_line_idx: raw_idx,
            });
        } else {
            flush_hunk_change_block(&mut del_buf, &mut add_buf, &mut split_rows, &mut unified_rows);
            let txt = raw.strip_prefix(' ').unwrap_or(raw).to_string();
            split_rows.push(SplitDiffRow {
                left: SplitCell {
                    line_no: Some(old_no),
                    text: txt.clone(),
                    kind: CellKind::Context,
                    word_ranges: Vec::new(),
                },
                right: SplitCell {
                    line_no: Some(new_no),
                    text: txt.clone(),
                    kind: CellKind::Context,
                    word_ranges: Vec::new(),
                },
                raw_line_idx: raw_idx,
            });
            unified_rows.push(UnifiedDiffRow {
                old_line: Some(old_no),
                new_line: Some(new_no),
                prefix: ' ',
                text: txt,
                kind: CellKind::Context,
                word_ranges: Vec::new(),
            });
            old_no += 1;
            new_no += 1;
        }
    }
    flush_hunk_change_block(&mut del_buf, &mut add_buf, &mut split_rows, &mut unified_rows);

    (
        ParsedDiffHunk {
            header,
            old_start,
            new_start,
            raw_lines,
            split_rows,
            unified_rows,
        },
        insertions,
        deletions,
    )
}

/// Parses unified diff text (single-file, multi-file, or commit show output) into structured sections & `similar`-aligned split rows.
pub fn parse_unified_diff(diff: &str, fallback_file_path: Option<&str>) -> ParsedDiffDoc {
    let mut doc = ParsedDiffDoc::default();

    struct PendingSection {
        file_path: String,
        old_path: String,
        new_path: String,
        header_lines: Vec<String>,
        hunks: Vec<(String, Vec<String>)>,
        cur_hunk: Option<(String, Vec<String>)>,
        info_lines: Vec<String>,
    }

    impl PendingSection {
        fn new() -> Self {
            Self {
                file_path: String::new(),
                old_path: String::new(),
                new_path: String::new(),
                header_lines: Vec::new(),
                hunks: Vec::new(),
                cur_hunk: None,
                info_lines: Vec::new(),
            }
        }

        fn flush_hunk(&mut self) {
            if let Some(h) = self.cur_hunk.take() {
                self.hunks.push(h);
            }
        }

        fn into_section(mut self, fallback: Option<&str>) -> DiffFileSection {
            self.flush_hunk();
            let resolved_path = if !self.new_path.is_empty() && self.new_path != "/dev/null" {
                self.new_path.clone()
            } else if !self.old_path.is_empty() && self.old_path != "/dev/null" {
                self.old_path.clone()
            } else if !self.file_path.is_empty() {
                self.file_path.clone()
            } else {
                fallback.unwrap_or("diff").to_string()
            };

            let mut file_header = String::new();
            for hl in &self.header_lines {
                if hl.starts_with("--- ") || hl.starts_with("+++ ") {
                    if !file_header.is_empty() {
                        file_header.push('\n');
                    }
                    file_header.push_str(hl);
                }
            }
            if file_header.is_empty() && !resolved_path.is_empty() {
                file_header = format!("--- a/{resolved_path}\n+++ b/{resolved_path}");
            }

            let lang = detect_lang_from_path(&resolved_path);
            let mut insertions = 0usize;
            let mut deletions = 0usize;
            let mut parsed_hunks = Vec::with_capacity(self.hunks.len());
            for (hdr, lines) in self.hunks {
                let (h, ins, del) = finalize_hunk(hdr, lines);
                insertions += ins;
                deletions += del;
                parsed_hunks.push(h);
            }

            DiffFileSection {
                file_path: resolved_path,
                file_header,
                lang,
                insertions,
                deletions,
                hunks: parsed_hunks,
                info_lines: self.info_lines,
            }
        }
    }

    let mut sections: Vec<PendingSection> = Vec::new();
    let mut cur: Option<PendingSection> = None;

    for raw_line in diff.lines() {
        let line = raw_line.trim_end_matches('\r');

        if let Some(rest) = line.strip_prefix("diff --git ") {
            if let Some(prev) = cur.take() {
                sections.push(prev);
            }
            let mut sec = PendingSection::new();
            // Extract fallback b/ path from `diff --git a/... b/...`
            if let Some((_, b_part)) = rest.rsplit_once(" b/") {
                sec.file_path = b_part.trim().to_string();
            }
            sec.header_lines.push(line.to_string());
            cur = Some(sec);
            continue;
        }

        if line.starts_with("--- ") && cur.as_ref().is_none_or(|c| c.cur_hunk.is_some() || c.header_lines.iter().any(|h| h.starts_with("--- "))) {
            if let Some(prev) = cur.take() {
                sections.push(prev);
            }
            let mut sec = PendingSection::new();
            sec.old_path = strip_diff_path_prefix(&line[4..], 'a');
            sec.header_lines.push(line.to_string());
            cur = Some(sec);
            continue;
        }

        if let Some(ref mut sec) = cur {
            if let Some(hdr_rest) = line.strip_prefix("--- ") {
                if sec.cur_hunk.is_none() {
                    sec.old_path = strip_diff_path_prefix(hdr_rest, 'a');
                    sec.header_lines.push(line.to_string());
                    continue;
                }
            }
            if let Some(hdr_rest) = line.strip_prefix("+++ ") {
                if sec.cur_hunk.is_none() {
                    sec.new_path = strip_diff_path_prefix(hdr_rest, 'b');
                    sec.header_lines.push(line.to_string());
                    continue;
                }
            }
            if line.starts_with("@@ ") {
                sec.flush_hunk();
                sec.cur_hunk = Some((line.to_string(), Vec::new()));
                continue;
            }
            if let Some((_, ref mut hunk_lines)) = sec.cur_hunk {
                if line.starts_with([' ', '+', '-', '\\']) || line.is_empty() {
                    hunk_lines.push(if line.is_empty() {
                        " ".to_string()
                    } else {
                        line.to_string()
                    });
                } else {
                    // Trailing status / truncation notice outside hunk
                    sec.flush_hunk();
                    sec.info_lines.push(line.to_string());
                }
            } else {
                // Header metadata (`index ...`, `new file mode ...`, `Binary files ...`)
                sec.header_lines.push(line.to_string());
                if line.starts_with("Binary files") || line.starts_with("GIT binary patch") {
                    sec.info_lines.push(line.to_string());
                }
            }
        } else {
            doc.preamble.push(line.to_string());
        }
    }

    if let Some(last) = cur.take() {
        sections.push(last);
    }

    doc.files = sections
        .into_iter()
        .map(|s| s.into_section(fallback_file_path))
        .collect();
    doc
}

/// Formats inline review comments into a structured Markdown prompt ready for `TerminalSession::paste_and_submit`.
pub fn format_review_payload(title: &str, comments: &[InlineComment]) -> String {
    let mut out = format!("Code review feedback for `{title}`:\n");
    for (idx, c) in comments.iter().enumerate() {
        out.push_str(&format!(
            "\n{}. `{}` line {}:\n```\n{}\n```\nReview comment: {}\n",
            idx + 1,
            c.file_path,
            c.line_no,
            c.excerpt.trim_end(),
            c.body.trim()
        ));
    }
    out.push_str("\nPlease address these review comments carefully.");
    out
}

fn build_highlighted_code_job(
    text: &str,
    lang: &str,
    word_ranges: &[Range<usize>],
    word_bg: Color32,
    p: &ThemePalette,
    font_id: &FontId,
) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = false;
    job.wrap.overflow_character = Some('…');

    let spans = highlight_line_spans(text, lang, p);
    if word_ranges.is_empty() {
        for (fg, seg) in spans {
            if !seg.is_empty() {
                job.append(
                    &seg,
                    0.0,
                    egui::text::TextFormat {
                        font_id: font_id.clone(),
                        color: fg,
                        ..Default::default()
                    },
                );
            }
        }
        return job;
    }

    let mut pos = 0usize;
    for (fg, seg) in spans {
        if seg.is_empty() {
            continue;
        }
        let seg_start = pos;
        let seg_end = pos + seg.len();
        pos = seg_end;

        // Collect all split boundaries inside [seg_start, seg_end]
        let mut cuts = vec![0usize, seg.len()];
        for r in word_ranges {
            let rs = r.start.clamp(seg_start, seg_end) - seg_start;
            let re = r.end.clamp(seg_start, seg_end) - seg_start;
            if seg.is_char_boundary(rs) {
                cuts.push(rs);
            }
            if seg.is_char_boundary(re) {
                cuts.push(re);
            }
        }
        cuts.sort_unstable();
        cuts.dedup();

        for win in cuts.windows(2) {
            let a = win[0];
            let b = win[1];
            if a >= b {
                continue;
            }
            let abs_mid = seg_start + a + (b - a) / 2;
            let in_diff = word_ranges
                .iter()
                .any(|r| abs_mid >= r.start && abs_mid < r.end);
            job.append(
                &seg[a..b],
                0.0,
                egui::text::TextFormat {
                    font_id: font_id.clone(),
                    color: fg,
                    background: if in_diff { word_bg } else { Color32::TRANSPARENT },
                    ..Default::default()
                },
            );
        }
    }

    job
}

fn cell_bg(kind: CellKind, p: &ThemePalette, is_target: bool) -> Color32 {
    if is_target {
        return with_alpha(p.accent_primary, 42);
    }
    match kind {
        CellKind::Added => p.diff_added_bg,
        CellKind::Removed => p.diff_removed_bg,
        CellKind::Empty => with_alpha(p.bg_surface, 190),
        CellKind::Context => p.bg_base,
    }
}

fn cell_word_bg(kind: CellKind, p: &ThemePalette) -> Color32 {
    match kind {
        CellKind::Added => p.diff_added_word_bg,
        CellKind::Removed => p.diff_removed_word_bg,
        _ => Color32::TRANSPARENT,
    }
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        s.to_string()
    } else {
        let mut out: String = s.chars().take(max_chars.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

pub fn render_diff_studio(
    ctx: &egui::Context,
    active_cwd: &str,
    state: &mut GitUiState,
) -> DiffStudioAction {
    let mut action = DiffStudioAction::None;
    let Some(mut dm) = state.diff_modal.clone() else {
        state.diff_confirm_discard = false;
        return DiffStudioAction::None;
    };

    let p = palette();
    let target_cwd = if dm.cwd.is_empty() {
        active_cwd.to_string()
    } else {
        dm.cwd.clone()
    };

    let doc_hash = hash_doc_key(
        &target_cwd,
        &dm.title,
        dm.file_path.as_deref(),
        dm.is_file_preview,
        &dm.diff,
    );

    let cache_id = egui::Id::new("aqro_diff_studio_cache");
    let mut cache = ctx.data_mut(|d| {
        d.get_temp::<DiffStudioUiCache>(cache_id)
            .unwrap_or_default()
    });

    if cache.doc_hash != doc_hash {
        let parsed = if dm.is_file_preview {
            let preview_lines: Vec<String> = dm.diff.lines().map(|l| l.trim_end_matches('\r').to_string()).collect();
            let lang_path = dm.file_path.as_deref().unwrap_or(&dm.title);
            ParsedDiffDoc {
                preamble: Vec::new(),
                files: Vec::new(),
                preview_lines,
                preview_lang: detect_lang_from_path(lang_path),
            }
        } else {
            parse_unified_diff(&dm.diff, dm.file_path.as_deref())
        };
        cache.doc_hash = doc_hash;
        cache.doc = Arc::new(parsed);
        cache.confirm_discard_hunk = None;
    }

    if dm.is_file_preview && cache.scrolled_key != Some((doc_hash, dm.target_line)) {
        cache.scrolled_key = Some((doc_hash, dm.target_line));
        if dm.target_line.is_some() {
            cache.jump_to_target = true;
        }
    }

    let doc = Arc::clone(&cache.doc);
    let screen = ctx.screen_rect();
    let max_w = (screen.width() - 36.0).max(300.0);
    let max_h = (screen.height() - 36.0).max(240.0);
    let diff_win_id = egui::Id::new("aqro_diff_viewer_modal");
    let win_title = if dm.is_file_preview {
        format!("File — {}", truncate_chars(&dm.title, 56))
    } else {
        format!("Diff Studio — {}", truncate_chars(&dm.title, 52))
    };

    let mut open = true;
    let mut close_now = false;
    let mut dm_modified = false;

    egui::Window::new(win_title)
        .id(diff_win_id)
        .open(&mut open)
        .order(egui::Order::Foreground)
        .collapsible(false)
        .resizable(true)
        .default_size([max_w.min(1100.0), max_h.min(700.0)])
        .min_size([300.0, 220.0])
        .max_size([max_w, max_h])
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            // ── Top Toolbar ──
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(6.0, 4.0);
                ui.spacing_mut().button_padding = egui::vec2(8.0, 3.0);

                if !dm.is_file_preview {
                    // Segmented [Split | Unified] toggle
                    egui::Frame::new()
                        .fill(p.bg_card)
                        .stroke(Stroke::new(1.0, border_subtle()))
                        .corner_radius(CornerRadius::same(6))
                        .inner_margin(Margin::symmetric(3, 2))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing = egui::vec2(2.0, 0.0);
                                if ui
                                    .selectable_label(dm.view_mode == DiffViewMode::Split, "Split")
                                    .clicked()
                                {
                                    dm.view_mode = DiffViewMode::Split;
                                    dm_modified = true;
                                }
                                if ui
                                    .selectable_label(dm.view_mode == DiffViewMode::Unified, "Unified")
                                    .clicked()
                                {
                                    dm.view_mode = DiffViewMode::Unified;
                                    dm_modified = true;
                                }
                            });
                        });

                    if let Some(ref fp) = dm.file_path {
                        if dm.staged {
                            if ui.button("− Unstage File").clicked() {
                                action = DiffStudioAction::Request(GitRequest::UnstageFile {
                                    cwd: target_cwd.clone(),
                                    path: fp.clone(),
                                });
                                close_now = true;
                            }
                        } else {
                            if ui
                                .button(RichText::new("+ Stage File").color(p.status_working))
                                .clicked()
                            {
                                action = DiffStudioAction::Request(GitRequest::StageFile {
                                    cwd: target_cwd.clone(),
                                    path: fp.clone(),
                                });
                                close_now = true;
                            }
                            if ui
                                .button(RichText::new("↺ Discard Changes").color(p.status_error))
                                .clicked()
                            {
                                state.diff_confirm_discard = !state.diff_confirm_discard;
                            }
                        }
                    }

                    if let Some(ref base_br) = dm.base_branch {
                        ui.label(
                            RichText::new(format!("vs {base_br}"))
                                .color(p.accent_primary)
                                .monospace()
                                .small(),
                        );
                    }
                } else {
                    ui.label(
                        RichText::new("FILE PREVIEW")
                            .color(p.accent_primary)
                            .monospace()
                            .strong()
                            .small(),
                    );
                    if let Some(tl) = dm.target_line {
                        if ui
                            .small_button(format!("Jump to L{tl}"))
                            .on_hover_text("Scroll back to target line")
                            .clicked()
                        {
                            cache.jump_to_target = true;
                        }
                    }
                }

                // Right-aligned Pending Comments & Send Review tray
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let comment_count = dm.comments.len();
                    let send_btn = egui::Button::new(
                        RichText::new("🚀 Send Review to Agent")
                            .color(if comment_count > 0 { p.fg_on_accent } else { p.fg_muted })
                            .strong(),
                    )
                    .fill(if comment_count > 0 {
                        p.accent_primary
                    } else {
                        p.bg_card
                    });
                    if ui
                        .add_enabled(comment_count > 0, send_btn)
                        .on_disabled_hover_text("Add at least 1 inline comment (+ on any line) to send a review")
                        .clicked()
                    {
                        let payload = format_review_payload(&dm.title, &dm.comments);
                        dm.comments.clear();
                        dm_modified = true;
                        action = DiffStudioAction::SendReview {
                            cwd: target_cwd.clone(),
                            payload,
                        };
                    }

                    egui::Frame::new()
                        .fill(p.bg_card)
                        .stroke(Stroke::new(
                            1.0,
                            if comment_count > 0 {
                                border_muted()
                            } else {
                                border_subtle()
                            },
                        ))
                        .corner_radius(CornerRadius::same(6))
                        .inner_margin(Margin::symmetric(8, 3))
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(format!("Pending Comments ({comment_count})"))
                                    .color(if comment_count > 0 {
                                        p.accent_primary
                                    } else {
                                        p.fg_muted
                                    })
                                    .small()
                                    .strong(),
                            );
                        });
                });
            });

            // File-level Discard Confirmation Banner
            if state.diff_confirm_discard && !dm.staged && !dm.is_file_preview {
                if let Some(ref fp) = dm.file_path {
                    ui.add_space(4.0);
                    egui::Frame::new()
                        .fill(p.bg_card)
                        .stroke(Stroke::new(1.0, p.status_error))
                        .corner_radius(CornerRadius::same(6))
                        .inner_margin(Margin::symmetric(10, 6))
                        .show(ui, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(
                                    RichText::new(format!("Discard changes in '{fp}' permanently?"))
                                        .color(p.status_error)
                                        .strong(),
                                );
                                if ui
                                    .button(
                                        RichText::new("Discard Permanently")
                                            .color(p.status_error)
                                            .strong(),
                                    )
                                    .clicked()
                                {
                                    action = DiffStudioAction::ConfirmDiscardFile {
                                        cwd: target_cwd.clone(),
                                        path: fp.clone(),
                                    };
                                    close_now = true;
                                }
                                if ui.button("Cancel").clicked() {
                                    state.diff_confirm_discard = false;
                                }
                            });
                        });
                }
            }

            // Multi-file Jump Strip
            if !dm.is_file_preview && doc.files.len() > 1 {
                ui.add_space(4.0);
                egui::ScrollArea::horizontal()
                    .id_salt("diff_studio_file_pills")
                    .max_height(26.0)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing = egui::vec2(4.0, 2.0);
                            for (idx, sec) in doc.files.iter().enumerate() {
                                let short_name = sec
                                    .file_path
                                    .rsplit('/')
                                    .next()
                                    .unwrap_or(&sec.file_path);
                                if ui
                                    .small_button(format!(
                                        "{short_name} (+{} -{})",
                                        sec.insertions, sec.deletions
                                    ))
                                    .on_hover_text(&sec.file_path)
                                    .clicked()
                                {
                                    cache.jump_to_file = Some(idx);
                                }
                            }
                        });
                    });
            }

            ui.separator();

            // ── Build Flat Virtual Display Rows ──
            let mut rows: Vec<DisplayRow<'_>> = Vec::new();
            let mut file_row_indices: Vec<usize> = Vec::with_capacity(doc.files.len());
            let mut target_row_idx: Option<usize> = None;

            fn push_comments_and_draft<'a>(
                rows: &mut Vec<DisplayRow<'a>>,
                fp: &str,
                line_no: u32,
                comments: &'a [InlineComment],
                draft: &Option<(String, u32, String, String)>,
            ) {
                for (c_idx, c) in comments.iter().enumerate() {
                    if c.file_path == fp && c.line_no == line_no {
                        rows.push(DisplayRow::CommentItem {
                            comment_idx: c_idx,
                            comment: c,
                        });
                    }
                }
                if let Some((d_fp, d_line, _, _)) = draft {
                    if d_fp == fp && *d_line == line_no {
                        rows.push(DisplayRow::DraftHeader {
                            file_path: d_fp.clone(),
                            line_no: *d_line,
                        });
                        rows.push(DisplayRow::DraftInput);
                    }
                }
            }

            if dm.is_file_preview {
                let preview_fp = dm
                    .file_path
                    .as_deref()
                    .unwrap_or(&dm.title);
                for (idx, line_txt) in doc.preview_lines.iter().enumerate() {
                    let line_no = (idx + 1) as u32;
                    let is_target = dm.target_line == Some(idx + 1);
                    if is_target {
                        target_row_idx = Some(rows.len());
                    }
                    rows.push(DisplayRow::PreviewLine {
                        file_path: preview_fp,
                        lang: doc.preview_lang,
                        line_no,
                        text: line_txt,
                        is_target,
                    });
                    push_comments_and_draft(
                        &mut rows,
                        preview_fp,
                        line_no,
                        &dm.comments,
                        &dm.comment_draft,
                    );
                }
            } else {
                for pre in &doc.preamble {
                    if !pre.trim().is_empty() {
                        rows.push(DisplayRow::InfoLine(pre));
                    }
                }
                for (f_idx, sec) in doc.files.iter().enumerate() {
                    file_row_indices.push(rows.len());
                    rows.push(DisplayRow::FileHeader {
                        file_idx: f_idx,
                        file: sec,
                    });
                    for inf in &sec.info_lines {
                        rows.push(DisplayRow::InfoLine(inf));
                    }
                    for (h_idx, hunk) in sec.hunks.iter().enumerate() {
                        rows.push(DisplayRow::HunkHeader {
                            file_idx: f_idx,
                            hunk_idx: h_idx,
                            file: sec,
                            hunk,
                        });
                        match dm.view_mode {
                            DiffViewMode::Split => {
                                for r in &hunk.split_rows {
                                    rows.push(DisplayRow::SplitRow {
                                        file_path: &sec.file_path,
                                        lang: sec.lang,
                                        row: r,
                                    });
                                    if let Some(lno) = r.right.line_no.or(r.left.line_no) {
                                        push_comments_and_draft(
                                            &mut rows,
                                            &sec.file_path,
                                            lno,
                                            &dm.comments,
                                            &dm.comment_draft,
                                        );
                                    }
                                }
                            }
                            DiffViewMode::Unified => {
                                for r in &hunk.unified_rows {
                                    rows.push(DisplayRow::UnifiedRow {
                                        file_path: &sec.file_path,
                                        lang: sec.lang,
                                        row: r,
                                    });
                                    if let Some(lno) = r.new_line.or(r.old_line) {
                                        push_comments_and_draft(
                                            &mut rows,
                                            &sec.file_path,
                                            lno,
                                            &dm.comments,
                                            &dm.comment_draft,
                                        );
                                    }
                                }
                            }
                        }
                    }
                }
            }

            // Compute one-shot programmatic scroll offset when requested
            let mut pending_scroll_y: Option<f32> = None;
            if cache.jump_to_target {
                cache.jump_to_target = false;
                if let Some(r_idx) = target_row_idx {
                    pending_scroll_y = Some(r_idx.saturating_sub(5) as f32 * ROW_HEIGHT);
                }
            } else if let Some(f_idx) = cache.jump_to_file.take() {
                if let Some(&r_idx) = file_row_indices.get(f_idx) {
                    pending_scroll_y = Some(r_idx as f32 * ROW_HEIGHT);
                }
            }

            if rows.is_empty() {
                egui::Frame::new()
                    .fill(p.bg_base)
                    .inner_margin(Margin::same(16))
                    .corner_radius(CornerRadius::same(6))
                    .show(ui, |ui| {
                        ui.label(RichText::new("No diff output.").color(p.fg_muted));
                    });
                return;
            }

            let mono_font = FontId::new(11.5, FontFamily::Monospace);
            let total_rows = rows.len();

            let mut open_draft: Option<(String, u32, String)> = None;
            let mut delete_comment_idx: Option<usize> = None;
            let mut submit_draft = false;
            let mut cancel_draft = false;
            let mut hunk_req: Option<GitRequest> = None;

            let mut scroll_area = egui::ScrollArea::vertical()
                .id_salt("diff_studio_virtual_scroll")
                .auto_shrink([false, false]);
            if let Some(y) = pending_scroll_y {
                scroll_area = scroll_area.vertical_scroll_offset(y);
            }

            egui::Frame::new()
                .fill(p.bg_base)
                .stroke(Stroke::new(1.0, border_subtle()))
                .corner_radius(CornerRadius::same(6))
                .show(ui, |ui| {
                    scroll_area.show_rows(ui, ROW_HEIGHT, total_rows, |ui, row_range| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        let full_w = ui.available_width();

                        for r_idx in row_range {
                            match &rows[r_idx] {
                                DisplayRow::InfoLine(txt) => {
                                    let (rect, _) = ui.allocate_exact_size(
                                        egui::vec2(full_w, ROW_HEIGHT),
                                        egui::Sense::hover(),
                                    );
                                    ui.painter().rect_filled(rect, CornerRadius::ZERO, p.bg_surface);
                                    ui.painter().text(
                                        egui::Pos2::new(rect.left() + 10.0, rect.center().y),
                                        egui::Align2::LEFT_CENTER,
                                        *txt,
                                        mono_font.clone(),
                                        p.fg_muted,
                                    );
                                }
                                DisplayRow::FileHeader { file_idx: _, file } => {
                                    let (rect, _) = ui.allocate_exact_size(
                                        egui::vec2(full_w, ROW_HEIGHT),
                                        egui::Sense::hover(),
                                    );
                                    ui.painter().rect_filled(rect, CornerRadius::ZERO, p.bg_card);
                                    ui.painter().line_segment(
                                        [
                                            egui::Pos2::new(rect.left(), rect.bottom()),
                                            egui::Pos2::new(rect.right(), rect.bottom()),
                                        ],
                                        Stroke::new(1.0, border_subtle()),
                                    );
                                    ui.painter().text(
                                        egui::Pos2::new(rect.left() + 10.0, rect.center().y),
                                        egui::Align2::LEFT_CENTER,
                                        format!(
                                            "📄 {}   +{}  -{}",
                                            file.file_path, file.insertions, file.deletions
                                        ),
                                        mono_font.clone(),
                                        p.accent_primary,
                                    );
                                }
                                DisplayRow::HunkHeader {
                                    file_idx,
                                    hunk_idx,
                                    file,
                                    hunk,
                                } => {
                                    ui.allocate_ui_with_layout(
                                        egui::vec2(full_w, ROW_HEIGHT),
                                        egui::Layout::left_to_right(egui::Align::Center),
                                        |ui| {
                                            let row_rect = ui.max_rect();
                                            ui.painter().rect_filled(
                                                row_rect,
                                                CornerRadius::ZERO,
                                                with_alpha(p.status_done, 26),
                                            );
                                            ui.add_space(8.0);
                                            let can_patch_hunk = dm.file_path.is_some()
                                                && !dm.is_file_preview
                                                && !file.file_path.is_empty();
                                            let max_hdr_w = if can_patch_hunk {
                                                (full_w - 230.0).max(80.0)
                                            } else {
                                                (full_w - 20.0).max(80.0)
                                            };
                                            ui.allocate_ui_with_layout(
                                                egui::vec2(max_hdr_w, ROW_HEIGHT),
                                                egui::Layout::left_to_right(egui::Align::Center),
                                                |ui| {
                                                    ui.add(
                                                        egui::Label::new(
                                                            RichText::new(&hunk.header)
                                                                .color(p.status_done)
                                                                .monospace()
                                                                .size(11.0),
                                                        )
                                                        .truncate(),
                                                    )
                                                    .on_hover_text(&hunk.header);
                                                },
                                            );

                                            if can_patch_hunk {
                                                ui.with_layout(
                                                    egui::Layout::right_to_left(egui::Align::Center),
                                                    |ui| {
                                                        ui.add_space(6.0);
                                                        ui.spacing_mut().button_padding =
                                                            egui::vec2(6.0, 1.0);
                                                        ui.spacing_mut().item_spacing.x = 4.0;
                                                        if dm.staged {
                                                            if ui.small_button("− Unstage Hunk").clicked() {
                                                                if let Ok(patch) = build_partial_hunk_patch(
                                                                    &file.file_header,
                                                                    &hunk.header,
                                                                    &hunk.raw_lines,
                                                                    false,
                                                                ) {
                                                                    hunk_req = Some(GitRequest::ApplyHunkPatch {
                                                                        cwd: target_cwd.clone(),
                                                                        patch,
                                                                        cached: true,
                                                                        reverse: true,
                                                                        file_path: file.file_path.clone(),
                                                                        staged: true,
                                                                    });
                                                                }
                                                            }
                                                        } else {
                                                            let is_armed = cache.confirm_discard_hunk
                                                                == Some((*file_idx, *hunk_idx));
                                                            let discard_label = if is_armed {
                                                                RichText::new("Confirm Discard?")
                                                                    .color(p.status_error)
                                                                    .strong()
                                                            } else {
                                                                RichText::new("↺ Discard Hunk")
                                                                    .color(p.status_error)
                                                            };
                                                            if ui.small_button(discard_label).clicked() {
                                                                if is_armed {
                                                                    cache.confirm_discard_hunk = None;
                                                                    if let Ok(patch) =
                                                                        build_partial_hunk_patch(
                                                                            &file.file_header,
                                                                            &hunk.header,
                                                                            &hunk.raw_lines,
                                                                            false,
                                                                        )
                                                                    {
                                                                        hunk_req =
                                                                            Some(GitRequest::ApplyHunkPatch {
                                                                                cwd: target_cwd.clone(),
                                                                                patch,
                                                                                cached: false,
                                                                                reverse: true,
                                                                                file_path: file
                                                                                    .file_path
                                                                                    .clone(),
                                                                                staged: false,
                                                                            });
                                                                    }
                                                                } else {
                                                                    cache.confirm_discard_hunk =
                                                                        Some((*file_idx, *hunk_idx));
                                                                }
                                                            }
                                                            if ui
                                                                .small_button(
                                                                    RichText::new("+ Stage Hunk")
                                                                        .color(p.status_working),
                                                                )
                                                                .clicked()
                                                            {
                                                                if let Ok(patch) = build_partial_hunk_patch(
                                                                    &file.file_header,
                                                                    &hunk.header,
                                                                    &hunk.raw_lines,
                                                                    false,
                                                                ) {
                                                                    hunk_req = Some(GitRequest::ApplyHunkPatch {
                                                                        cwd: target_cwd.clone(),
                                                                        patch,
                                                                        cached: true,
                                                                        reverse: false,
                                                                        file_path: file.file_path.clone(),
                                                                        staged: false,
                                                                    });
                                                                }
                                                            }
                                                        }
                                                    },
                                                );
                                            }
                                        },
                                    );
                                }
                                DisplayRow::SplitRow {
                                    file_path,
                                    lang,
                                    row,
                                } => {
                                    let (row_rect, row_resp) = ui.allocate_exact_size(
                                        egui::vec2(full_w, ROW_HEIGHT),
                                        egui::Sense::hover(),
                                    );
                                    let comment_gutter_w = 20.0;
                                    let content_w = (full_w - comment_gutter_w).max(80.0);
                                    let half_w = content_w * 0.5;
                                    let mid_x = row_rect.left() + comment_gutter_w + half_w;

                                    let left_rect = egui::Rect::from_min_max(
                                        egui::Pos2::new(row_rect.left() + comment_gutter_w, row_rect.top()),
                                        egui::Pos2::new(mid_x - 1.0, row_rect.bottom()),
                                    );
                                    let right_rect = egui::Rect::from_min_max(
                                        egui::Pos2::new(mid_x + 1.0, row_rect.top()),
                                        row_rect.max,
                                    );

                                    let painter = ui.painter();
                                    painter.rect_filled(
                                        egui::Rect::from_min_max(
                                            row_rect.min,
                                            egui::Pos2::new(row_rect.left() + comment_gutter_w, row_rect.bottom()),
                                        ),
                                        CornerRadius::ZERO,
                                        p.bg_surface,
                                    );
                                    painter.rect_filled(
                                        left_rect,
                                        CornerRadius::ZERO,
                                        cell_bg(row.left.kind, &p, false),
                                    );
                                    painter.rect_filled(
                                        right_rect,
                                        CornerRadius::ZERO,
                                        cell_bg(row.right.kind, &p, false),
                                    );
                                    painter.line_segment(
                                        [
                                            egui::Pos2::new(mid_x, row_rect.top()),
                                            egui::Pos2::new(mid_x, row_rect.bottom()),
                                        ],
                                        Stroke::new(1.0, border_subtle()),
                                    );

                                    // Inline + Comment button in left gutter
                                    if let Some(target_lno) = row.right.line_no.or(row.left.line_no) {
                                        let btn_rect = egui::Rect::from_min_size(
                                            row_rect.min,
                                            egui::vec2(comment_gutter_w, ROW_HEIGHT),
                                        );
                                        let btn_resp = ui.interact(
                                            btn_rect,
                                            egui::Id::new(("split_cmt_btn", r_idx)),
                                            egui::Sense::click(),
                                        );
                                        if btn_resp.hovered() || row_resp.hovered() {
                                            painter.text(
                                                btn_rect.center(),
                                                egui::Align2::CENTER_CENTER,
                                                "+",
                                                mono_font.clone(),
                                                if btn_resp.hovered() {
                                                    p.accent_primary
                                                } else {
                                                    p.fg_muted
                                                },
                                            );
                                        }
                                        if btn_resp.hovered() {
                                            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                                        }
                                        if btn_resp.on_hover_text("Add inline review comment").clicked() {
                                            let excerpt = if !row.right.text.is_empty() {
                                                row.right.text.clone()
                                            } else {
                                                row.left.text.clone()
                                            };
                                            open_draft = Some(((*file_path).to_string(), target_lno, excerpt));
                                        }
                                    }

                                    // Paint Left Cell (Old)
                                    paint_code_cell(
                                        ui,
                                        left_rect,
                                        row.left.line_no,
                                        match row.left.kind {
                                            CellKind::Removed => Some('-'),
                                            _ => None,
                                        },
                                        &row.left.text,
                                        lang,
                                        &row.left.word_ranges,
                                        cell_word_bg(row.left.kind, &p),
                                        &p,
                                        &mono_font,
                                    );

                                    // Paint Right Cell (New)
                                    paint_code_cell(
                                        ui,
                                        right_rect,
                                        row.right.line_no,
                                        match row.right.kind {
                                            CellKind::Added => Some('+'),
                                            _ => None,
                                        },
                                        &row.right.text,
                                        lang,
                                        &row.right.word_ranges,
                                        cell_word_bg(row.right.kind, &p),
                                        &p,
                                        &mono_font,
                                    );
                                }
                                DisplayRow::UnifiedRow {
                                    file_path,
                                    lang,
                                    row,
                                } => {
                                    let (row_rect, row_resp) = ui.allocate_exact_size(
                                        egui::vec2(full_w, ROW_HEIGHT),
                                        egui::Sense::hover(),
                                    );
                                    let comment_gutter_w = 20.0;
                                    let code_rect = egui::Rect::from_min_max(
                                        egui::Pos2::new(row_rect.left() + comment_gutter_w, row_rect.top()),
                                        row_rect.max,
                                    );
                                    let painter = ui.painter();
                                    painter.rect_filled(
                                        egui::Rect::from_min_max(
                                            row_rect.min,
                                            egui::Pos2::new(row_rect.left() + comment_gutter_w, row_rect.bottom()),
                                        ),
                                        CornerRadius::ZERO,
                                        p.bg_surface,
                                    );
                                    painter.rect_filled(
                                        code_rect,
                                        CornerRadius::ZERO,
                                        cell_bg(row.kind, &p, false),
                                    );

                                    if let Some(target_lno) = row.new_line.or(row.old_line) {
                                        let btn_rect = egui::Rect::from_min_size(
                                            row_rect.min,
                                            egui::vec2(comment_gutter_w, ROW_HEIGHT),
                                        );
                                        let btn_resp = ui.interact(
                                            btn_rect,
                                            egui::Id::new(("uni_cmt_btn", r_idx)),
                                            egui::Sense::click(),
                                        );
                                        if btn_resp.hovered() || row_resp.hovered() {
                                            painter.text(
                                                btn_rect.center(),
                                                egui::Align2::CENTER_CENTER,
                                                "+",
                                                mono_font.clone(),
                                                if btn_resp.hovered() {
                                                    p.accent_primary
                                                } else {
                                                    p.fg_muted
                                                },
                                            );
                                        }
                                        if btn_resp.hovered() {
                                            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                                        }
                                        if btn_resp.on_hover_text("Add inline review comment").clicked() {
                                            open_draft = Some(((*file_path).to_string(), target_lno, row.text.clone()));
                                        }
                                    }

                                    // Dual old/new line numbers + syntax-highlighted code
                                    let gutter_txt = format!(
                                        "{:>4} {:>4} {}",
                                        row.old_line.map(|n| n.to_string()).unwrap_or_default(),
                                        row.new_line.map(|n| n.to_string()).unwrap_or_default(),
                                        row.prefix
                                    );
                                    let gutter_w = 88.0;
                                    let prefix_col = match row.kind {
                                        CellKind::Added => p.status_working,
                                        CellKind::Removed => p.status_error,
                                        _ => p.fg_dim,
                                    };
                                    painter.text(
                                        egui::Pos2::new(code_rect.left() + 6.0, code_rect.center().y),
                                        egui::Align2::LEFT_CENTER,
                                        gutter_txt,
                                        mono_font.clone(),
                                        prefix_col,
                                    );
                                    let text_clip = egui::Rect::from_min_max(
                                        egui::Pos2::new(code_rect.left() + gutter_w, code_rect.top()),
                                        code_rect.max,
                                    );
                                    let job = build_highlighted_code_job(
                                        &row.text,
                                        lang,
                                        &row.word_ranges,
                                        cell_word_bg(row.kind, &p),
                                        &p,
                                        &mono_font,
                                    );
                                    let galley = ui.fonts(|f| f.layout_job(job));
                                    ui.painter_at(text_clip).galley(
                                        egui::Pos2::new(text_clip.left() + 2.0, text_clip.top() + 3.0),
                                        galley,
                                        p.fg_primary,
                                    );
                                }
                                DisplayRow::PreviewLine {
                                    file_path,
                                    lang,
                                    line_no,
                                    text,
                                    is_target,
                                } => {
                                    let (row_rect, row_resp) = ui.allocate_exact_size(
                                        egui::vec2(full_w, ROW_HEIGHT),
                                        egui::Sense::hover(),
                                    );
                                    let comment_gutter_w = 20.0;
                                    let code_rect = egui::Rect::from_min_max(
                                        egui::Pos2::new(row_rect.left() + comment_gutter_w, row_rect.top()),
                                        row_rect.max,
                                    );
                                    let painter = ui.painter();
                                    painter.rect_filled(
                                        egui::Rect::from_min_max(
                                            row_rect.min,
                                            egui::Pos2::new(row_rect.left() + comment_gutter_w, row_rect.bottom()),
                                        ),
                                        CornerRadius::ZERO,
                                        p.bg_surface,
                                    );
                                    painter.rect_filled(
                                        code_rect,
                                        CornerRadius::ZERO,
                                        cell_bg(CellKind::Context, &p, *is_target),
                                    );
                                    if *is_target {
                                        painter.rect_stroke(
                                            code_rect,
                                            CornerRadius::ZERO,
                                            Stroke::new(1.0, p.accent_primary),
                                            StrokeKind::Inside,
                                        );
                                    }

                                    let btn_rect = egui::Rect::from_min_size(
                                        row_rect.min,
                                        egui::vec2(comment_gutter_w, ROW_HEIGHT),
                                    );
                                    let btn_resp = ui.interact(
                                        btn_rect,
                                        egui::Id::new(("prev_cmt_btn", r_idx)),
                                        egui::Sense::click(),
                                    );
                                    if btn_resp.hovered() || row_resp.hovered() {
                                        painter.text(
                                            btn_rect.center(),
                                            egui::Align2::CENTER_CENTER,
                                            "+",
                                            mono_font.clone(),
                                            if btn_resp.hovered() {
                                                p.accent_primary
                                            } else {
                                                p.fg_muted
                                            },
                                        );
                                    }
                                    if btn_resp.hovered() {
                                        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                                    }
                                    if btn_resp.on_hover_text("Add inline review comment").clicked() {
                                        open_draft = Some(((*file_path).to_string(), *line_no, (*text).to_string()));
                                    }

                                    paint_code_cell(
                                        ui,
                                        code_rect,
                                        Some(*line_no),
                                        None,
                                        text,
                                        lang,
                                        &[],
                                        Color32::TRANSPARENT,
                                        &p,
                                        &mono_font,
                                    );
                                }
                                DisplayRow::CommentItem { comment_idx, comment } => {
                                    ui.allocate_ui_with_layout(
                                        egui::vec2(full_w, ROW_HEIGHT),
                                        egui::Layout::left_to_right(egui::Align::Center),
                                        |ui| {
                                            ui.painter().rect_filled(
                                                ui.max_rect(),
                                                CornerRadius::ZERO,
                                                with_alpha(p.accent_primary, 24),
                                            );
                                            ui.add_space(24.0);
                                            let max_w = (full_w - 64.0).max(80.0);
                                            ui.allocate_ui_with_layout(
                                                egui::vec2(max_w, ROW_HEIGHT),
                                                egui::Layout::left_to_right(egui::Align::Center),
                                                |ui| {
                                                    ui.add(
                                                        egui::Label::new(
                                                            RichText::new(format!(
                                                                "💬 L{}: {}",
                                                                comment.line_no, comment.body
                                                            ))
                                                            .color(p.accent_bright)
                                                            .small(),
                                                        )
                                                        .truncate(),
                                                    )
                                                    .on_hover_text(&comment.body);
                                                },
                                            );
                                            ui.with_layout(
                                                egui::Layout::right_to_left(egui::Align::Center),
                                                |ui| {
                                                    ui.add_space(6.0);
                                                    if ui
                                                        .small_button(
                                                            RichText::new("✕").color(p.status_error),
                                                        )
                                                        .on_hover_text("Remove comment")
                                                        .clicked()
                                                    {
                                                        delete_comment_idx = Some(*comment_idx);
                                                    }
                                                },
                                            );
                                        },
                                    );
                                }
                                DisplayRow::DraftHeader { file_path, line_no } => {
                                    ui.allocate_ui_with_layout(
                                        egui::vec2(full_w, ROW_HEIGHT),
                                        egui::Layout::left_to_right(egui::Align::Center),
                                        |ui| {
                                            ui.painter().rect_filled(
                                                ui.max_rect(),
                                                CornerRadius::ZERO,
                                                p.bg_card,
                                            );
                                            ui.add_space(24.0);
                                            ui.label(
                                                RichText::new(format!(
                                                    "💬 New Comment on {}:{}",
                                                    file_path, line_no
                                                ))
                                                .color(p.accent_primary)
                                                .small()
                                                .strong(),
                                            );
                                            ui.with_layout(
                                                egui::Layout::right_to_left(egui::Align::Center),
                                                |ui| {
                                                    ui.add_space(6.0);
                                                    ui.spacing_mut().button_padding =
                                                        egui::vec2(6.0, 1.0);
                                                    if ui.small_button("Cancel").clicked() {
                                                        cancel_draft = true;
                                                    }
                                                    let can_add = dm
                                                        .comment_draft
                                                        .as_ref()
                                                        .is_some_and(|(_, _, _, b)| !b.trim().is_empty());
                                                    if ui
                                                        .add_enabled(
                                                            can_add,
                                                            egui::Button::new(
                                                                RichText::new("Add Comment")
                                                                    .color(p.status_working)
                                                                    .strong(),
                                                            )
                                                            .small(),
                                                        )
                                                        .clicked()
                                                    {
                                                        submit_draft = true;
                                                    }
                                                },
                                            );
                                        },
                                    );
                                }
                                DisplayRow::DraftInput => {
                                    if let Some((_, _, _, ref mut body)) = dm.comment_draft {
                                        ui.allocate_ui_with_layout(
                                            egui::vec2(full_w, ROW_HEIGHT),
                                            egui::Layout::left_to_right(egui::Align::Center),
                                            |ui| {
                                                ui.painter().rect_filled(
                                                    ui.max_rect(),
                                                    CornerRadius::ZERO,
                                                    p.bg_card,
                                                );
                                                ui.add_space(24.0);
                                                let edit_w = (full_w - 34.0).max(120.0);
                                                let resp = ui.add_sized(
                                                    [edit_w, ROW_HEIGHT - 2.0],
                                                    egui::TextEdit::singleline(body)
                                                        .hint_text("Write review note and press Enter..."),
                                                );
                                                if cache.focus_draft_once {
                                                    resp.request_focus();
                                                    cache.focus_draft_once = false;
                                                }
                                                if resp.changed() {
                                                    dm_modified = true;
                                                }
                                                if resp.lost_focus()
                                                    && ui.input(|i| i.key_pressed(Key::Enter))
                                                    && !body.trim().is_empty()
                                                {
                                                    submit_draft = true;
                                                }
                                            },
                                        );
                                    }
                                }
                            }
                        }
                    });
                });
            drop(rows);

            if let Some((fp, lno, excerpt)) = open_draft {
                dm.comment_draft = Some((fp, lno, excerpt, String::new()));
                cache.focus_draft_once = true;
                dm_modified = true;
            }
            if let Some(idx) = delete_comment_idx {
                if idx < dm.comments.len() {
                    dm.comments.remove(idx);
                    dm_modified = true;
                }
            }
            if cancel_draft {
                dm.comment_draft = None;
                dm_modified = true;
            }
            if submit_draft {
                if let Some((fp, lno, excerpt, body)) = dm.comment_draft.take() {
                    let clean_body = body.trim().to_string();
                    if !clean_body.is_empty() {
                        dm.comments.push(InlineComment {
                            id: format!("cmt-{}", uuid::Uuid::new_v4().simple()),
                            file_path: fp,
                            line_no: lno,
                            excerpt,
                            body: clean_body,
                        });
                    }
                    dm_modified = true;
                }
            }
            if let Some(req) = hunk_req {
                action = DiffStudioAction::Request(req);
            }
        });

    if dm_modified {
        state.diff_modal = Some(dm);
    }

    ctx.data_mut(|d| {
        d.insert_temp(cache_id, cache);
    });

    let diff_layer_id = egui::LayerId::new(egui::Order::Foreground, diff_win_id);
    let no_popup = !ctx.memory(|m| m.any_popup_open());
    let is_topmost_modal = ctx.memory(|m| {
        let top_fg = m
            .layer_ids()
            .filter(|l| {
                l.order == egui::Order::Foreground
                    && l.id != egui::Id::new("aqro_toast_banner")
                    && l.id != egui::Id::new("frameless_resize_perimeter")
                    && l.id != egui::Id::new("frameless_outer_stroke")
            })
            .last();
        top_fg.is_none() || top_fg == Some(diff_layer_id)
    });

    if !open
        || close_now
        || (no_popup
            && is_topmost_modal
            && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)))
    {
        if state
            .diff_modal
            .as_ref()
            .is_some_and(|m| m.comment_draft.is_some())
            && open
            && !close_now
        {
            if let Some(ref mut m) = state.diff_modal {
                m.comment_draft = None;
            }
        } else if state.diff_confirm_discard && open && !close_now {
            state.diff_confirm_discard = false;
        } else {
            state.diff_modal = None;
            state.diff_confirm_discard = false;
            if matches!(action, DiffStudioAction::None) {
                action = DiffStudioAction::Close;
            }
        }
    }

    action
}

#[allow(clippy::too_many_arguments)]
fn paint_code_cell(
    ui: &Ui,
    cell_rect: egui::Rect,
    line_no: Option<u32>,
    prefix_sign: Option<char>,
    text: &str,
    lang: &str,
    word_ranges: &[Range<usize>],
    word_bg: Color32,
    p: &ThemePalette,
    font_id: &FontId,
) {
    let painter = ui.painter();
    let gutter_w = if prefix_sign.is_some() { 54.0 } else { 42.0 };
    if let Some(lno) = line_no {
        let label = match prefix_sign {
            Some(ch) => format!("{lno:>4} {ch}"),
            None => format!("{lno:>4}"),
        };
        let gutter_col = match prefix_sign {
            Some('+') => p.status_working,
            Some('-') => p.status_error,
            _ => p.fg_dim,
        };
        painter.text(
            egui::Pos2::new(cell_rect.left() + 6.0, cell_rect.center().y),
            egui::Align2::LEFT_CENTER,
            label,
            font_id.clone(),
            gutter_col,
        );
    }

    if text.is_empty() {
        return;
    }

    let text_rect = egui::Rect::from_min_max(
        egui::Pos2::new(cell_rect.left() + gutter_w, cell_rect.top()),
        cell_rect.max,
    );
    if text_rect.width() <= 4.0 {
        return;
    }

    let job = build_highlighted_code_job(text, lang, word_ranges, word_bg, p, font_id);
    let galley = ui.fonts(|f| f.layout_job(job));
    ui.painter_at(text_rect).galley(
        egui::Pos2::new(text_rect.left() + 2.0, text_rect.top() + 3.0),
        galley,
        p.fg_primary,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_unified_diff_multi_file_and_split_alignment() {
        let sample = "\
diff --git a/src/auth.rs b/src/auth.rs
index 1111111..2222222 100644
--- a/src/auth.rs
+++ b/src/auth.rs
@@ -10,3 +10,3 @@ fn login() {
 let user = fetch();
-let valid = check(user, false);
+let valid = check(user, true);
 return valid;
--- /dev/null
+++ b/src/new_helper.ts
@@ -0,0 +1,2 @@
+export const flag = true;
+export const version = 2;
";

        let parsed = parse_unified_diff(sample, None);
        assert_eq!(parsed.files.len(), 2);

        let f0 = &parsed.files[0];
        assert_eq!(f0.file_path, "src/auth.rs");
        assert_eq!(f0.lang, "rust");
        assert_eq!(f0.insertions, 1);
        assert_eq!(f0.deletions, 1);
        assert_eq!(f0.hunks.len(), 1);
        assert_eq!(f0.hunks[0].split_rows.len(), 3);

        let modified_row = &f0.hunks[0].split_rows[1];
        assert_eq!(modified_row.left.kind, CellKind::Removed);
        assert_eq!(modified_row.left.line_no, Some(11));
        assert_eq!(modified_row.right.kind, CellKind::Added);
        assert_eq!(modified_row.right.line_no, Some(11));
        // Intra-line word-diff spans highlight false -> true
        assert!(!modified_row.left.word_ranges.is_empty());
        assert!(!modified_row.right.word_ranges.is_empty());

        let f1 = &parsed.files[1];
        assert_eq!(f1.file_path, "src/new_helper.ts");
        assert_eq!(f1.lang, "typescript");
        assert_eq!(f1.insertions, 2);
        assert_eq!(f1.deletions, 0);
        assert_eq!(f1.hunks[0].split_rows.len(), 2);
        assert_eq!(f1.hunks[0].split_rows[0].left.kind, CellKind::Empty);
        assert_eq!(f1.hunks[0].split_rows[0].right.kind, CellKind::Added);
    }

    #[test]
    fn test_format_review_payload_markdown() {
        let comments = vec![InlineComment {
            id: "1".to_string(),
            file_path: "src/main.rs".to_string(),
            line_no: 42,
            excerpt: "let x = unwrap();".to_string(),
            body: "Handle error cleanly".to_string(),
        }];
        let md = format_review_payload("src/main.rs", &comments);
        assert!(md.contains("`src/main.rs` line 42:"));
        assert!(md.contains("let x = unwrap();"));
        assert!(md.contains("Handle error cleanly"));
    }
}
