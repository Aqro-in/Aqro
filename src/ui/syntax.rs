use egui::{Color32, FontId, TextFormat};

/// Detects a canonical syntax highlighting language tag from a file path or filename.
pub fn detect_lang_from_path(path: &str) -> &'static str {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return "plain";
    }
    let file_name = trimmed
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(trimmed)
        .to_ascii_lowercase();

    match file_name.as_str() {
        "cargo.toml" | "cargo.lock" | "pyproject.toml" | "rust-toolchain.toml" => return "toml",
        "package.json" | "tsconfig.json" | ".prettierrc" | ".eslintrc.json" => return "json",
        ".bashrc" | ".zshrc" | ".profile" | ".bash_profile" | "makefile" => return "bash",
        _ => {}
    }

    let Some((_, ext)) = file_name.rsplit_once('.') else {
        return "plain";
    };

    match ext {
        "rs" => "rust",
        "ts" | "tsx" | "mts" | "cts" => "typescript",
        "js" | "jsx" | "mjs" | "cjs" => "javascript",
        "py" | "pyi" | "pyw" => "python",
        "json" | "jsonc" | "jsonl" => "json",
        "toml" => "toml",
        "sh" | "bash" | "zsh" | "fish" => "bash",
        "ps1" | "psm1" | "psd1" => "powershell",
        "md" | "mdx" | "markdown" => "markdown",
        "diff" | "patch" => "diff",
        _ => "plain",
    }
}

fn normalize_lang(lang: &str) -> &'static str {
    match lang.trim().to_ascii_lowercase().as_str() {
        "rust" | "rs" => "rust",
        "typescript" | "ts" | "tsx" | "mts" | "cts" => "typescript",
        "javascript" | "js" | "jsx" | "mjs" | "cjs" => "javascript",
        "python" | "py" | "pyi" | "pyw" => "python",
        "json" | "jsonc" | "jsonl" => "json",
        "toml" => "toml",
        "bash" | "sh" | "zsh" | "fish" | "shell" => "bash",
        "powershell" | "ps1" | "psm1" | "psd1" | "pwsh" => "powershell",
        "markdown" | "md" | "mdx" => "markdown",
        "diff" | "patch" => "diff",
        _ => "plain",
    }
}

struct SyntaxPalette {
    plain: Color32,
    punct: Color32,
    keyword: Color32,
    type_name: Color32,
    func: Color32,
    string: Color32,
    number: Color32,
    comment: Color32,
    macro_attr: Color32,
    var: Color32,
    diff_add: Color32,
    diff_remove: Color32,
    diff_hunk: Color32,
    diff_header: Color32,
    bold: Color32,
}

impl SyntaxPalette {
    fn from_theme(p: &crate::theme::ThemePalette) -> Self {
        Self {
            plain: p.fg_primary,
            punct: p.fg_secondary,
            keyword: p.accent_primary,
            type_name: p.ansi_bright[6],
            func: p.status_done,
            string: p.status_working,
            number: p.status_needs_you,
            comment: p.fg_muted,
            macro_attr: p.ansi_bright[5],
            var: p.accent_secondary,
            diff_add: p.status_working,
            diff_remove: p.status_error,
            diff_hunk: p.status_done,
            diff_header: p.accent_primary,
            bold: p.accent_bright,
        }
    }
}

#[inline]
fn push_span(out: &mut Vec<(Color32, String)>, color: Color32, text: &str) {
    if text.is_empty() {
        return;
    }
    if let Some((last_col, last_txt)) = out.last_mut() {
        if *last_col == color {
            last_txt.push_str(text);
            return;
        }
    }
    out.push((color, text.to_string()));
}

#[inline]
fn next_char_len(s: &str, idx: usize) -> usize {
    s.get(idx..)
        .and_then(|rest| rest.chars().next())
        .map(char::len_utf8)
        .unwrap_or(1)
}

fn scan_quoted(line: &str, start: usize, quote: u8, escape_char: Option<u8>) -> usize {
    let bytes = line.as_bytes();
    let mut i = start + 1;
    while i < bytes.len() {
        let b = bytes[i];
        if let Some(esc) = escape_char {
            if b == esc {
                i += 1;
                if i < bytes.len() {
                    i += next_char_len(line, i);
                }
                continue;
            }
        }
        if b == quote {
            return i + 1;
        }
        i += next_char_len(line, i);
    }
    bytes.len()
}

fn scan_rust_char_or_lifetime(line: &str, start: usize) -> (usize, bool) {
    // Returns (end_byte_idx, is_char_literal)
    let bytes = line.as_bytes();
    let mut i = start + 1;
    if i >= bytes.len() {
        return (bytes.len(), false);
    }
    if bytes[i] == b'\\' {
        // Escaped character literal like '\n', '\'', '\x7f', '\u{1F600}'
        i += 1;
        if i < bytes.len() {
            i += next_char_len(line, i);
        }
        while i < bytes.len() && bytes[i] != b'\'' && i - start <= 12 {
            i += next_char_len(line, i);
        }
        if i < bytes.len() && bytes[i] == b'\'' {
            return (i + 1, true);
        }
        return (start + 1, false);
    }
    let ch_len = next_char_len(line, i);
    let after_first = i + ch_len;
    if after_first < bytes.len() && bytes[after_first] == b'\'' {
        // Single character literal like 'a'
        return (after_first + 1, true);
    }
    // Check lifetime identifier like 'a or 'static or '_
    if bytes[i].is_ascii_alphabetic() || bytes[i] == b'_' {
        let mut j = i + 1;
        while j < bytes.len() && (bytes[j].is_ascii_alphanumeric() || bytes[j] == b'_') {
            j += 1;
        }
        return (j, false);
    }
    (start + 1, false)
}

fn is_keyword(lang: &str, word: &str) -> bool {
    match lang {
        "rust" => matches!(
            word,
            "as" | "async"
                | "await"
                | "break"
                | "const"
                | "continue"
                | "crate"
                | "dyn"
                | "else"
                | "enum"
                | "extern"
                | "fn"
                | "for"
                | "if"
                | "impl"
                | "in"
                | "let"
                | "loop"
                | "match"
                | "mod"
                | "move"
                | "mut"
                | "pub"
                | "ref"
                | "return"
                | "self"
                | "Self"
                | "static"
                | "struct"
                | "super"
                | "trait"
                | "type"
                | "unsafe"
                | "use"
                | "where"
                | "while"
        ),
        "typescript" => matches!(
            word,
            "abstract"
                | "as"
                | "async"
                | "await"
                | "break"
                | "case"
                | "catch"
                | "class"
                | "const"
                | "continue"
                | "debugger"
                | "declare"
                | "default"
                | "delete"
                | "do"
                | "else"
                | "enum"
                | "export"
                | "extends"
                | "finally"
                | "for"
                | "from"
                | "function"
                | "if"
                | "implements"
                | "import"
                | "in"
                | "instanceof"
                | "interface"
                | "is"
                | "keyof"
                | "let"
                | "namespace"
                | "new"
                | "of"
                | "private"
                | "protected"
                | "public"
                | "readonly"
                | "return"
                | "satisfies"
                | "static"
                | "super"
                | "switch"
                | "this"
                | "throw"
                | "try"
                | "type"
                | "typeof"
                | "var"
                | "void"
                | "while"
                | "with"
                | "yield"
        ),
        "javascript" => matches!(
            word,
            "async"
                | "await"
                | "break"
                | "case"
                | "catch"
                | "class"
                | "const"
                | "continue"
                | "debugger"
                | "default"
                | "delete"
                | "do"
                | "else"
                | "export"
                | "extends"
                | "finally"
                | "for"
                | "from"
                | "function"
                | "if"
                | "import"
                | "in"
                | "instanceof"
                | "let"
                | "new"
                | "of"
                | "return"
                | "static"
                | "super"
                | "switch"
                | "this"
                | "throw"
                | "try"
                | "typeof"
                | "var"
                | "void"
                | "while"
                | "with"
                | "yield"
        ),
        "python" => matches!(
            word,
            "and"
                | "as"
                | "assert"
                | "async"
                | "await"
                | "break"
                | "class"
                | "continue"
                | "def"
                | "del"
                | "elif"
                | "else"
                | "except"
                | "finally"
                | "for"
                | "from"
                | "global"
                | "if"
                | "import"
                | "in"
                | "is"
                | "lambda"
                | "match"
                | "nonlocal"
                | "not"
                | "or"
                | "pass"
                | "raise"
                | "return"
                | "try"
                | "while"
                | "with"
                | "yield"
        ),
        "bash" => matches!(
            word,
            "if" | "then"
                | "else"
                | "elif"
                | "fi"
                | "case"
                | "esac"
                | "for"
                | "select"
                | "while"
                | "until"
                | "do"
                | "done"
                | "in"
                | "function"
                | "time"
                | "export"
                | "local"
                | "readonly"
                | "unset"
                | "return"
                | "exit"
                | "echo"
                | "printf"
                | "cd"
                | "source"
                | "set"
                | "git"
                | "cargo"
                | "npm"
                | "pnpm"
                | "python"
                | "rg"
                | "grep"
                | "curl"
        ),
        "powershell" => matches!(
            word.to_ascii_lowercase().as_str(),
            "begin"
                | "break"
                | "catch"
                | "class"
                | "continue"
                | "data"
                | "define"
                | "do"
                | "dynamicparam"
                | "else"
                | "elseif"
                | "end"
                | "enum"
                | "exit"
                | "filter"
                | "finally"
                | "for"
                | "foreach"
                | "from"
                | "function"
                | "if"
                | "in"
                | "param"
                | "process"
                | "return"
                | "switch"
                | "throw"
                | "trap"
                | "try"
                | "until"
                | "using"
                | "var"
                | "while"
                | "workflow"
                | "-eq"
                | "-ne"
                | "-gt"
                | "-lt"
                | "-ge"
                | "-le"
                | "-and"
                | "-or"
                | "-not"
                | "-match"
                | "-like"
                | "-contains"
        ),
        _ => false,
    }
}

fn is_literal_const(lang: &str, word: &str) -> bool {
    match lang {
        "rust" => matches!(word, "true" | "false" | "Some" | "None" | "Ok" | "Err"),
        "typescript" | "javascript" => {
            matches!(word, "true" | "false" | "null" | "undefined" | "NaN" | "Infinity")
        }
        "python" => matches!(word, "True" | "False" | "None"),
        "bash" => matches!(word, "true" | "false"),
        "powershell" => matches!(
            word.to_ascii_lowercase().as_str(),
            "$true" | "$false" | "$null" | "true" | "false" | "null"
        ),
        _ => false,
    }
}

fn is_builtin_type(lang: &str, word: &str) -> bool {
    match lang {
        "rust" => matches!(
            word,
            "bool"
                | "char"
                | "str"
                | "u8"
                | "u16"
                | "u32"
                | "u64"
                | "u128"
                | "usize"
                | "i8"
                | "i16"
                | "i32"
                | "i64"
                | "i128"
                | "isize"
                | "f32"
                | "f64"
                | "String"
                | "Vec"
                | "Option"
                | "Result"
                | "Box"
                | "Arc"
                | "Mutex"
                | "HashMap"
                | "HashSet"
                | "Path"
                | "PathBuf"
        ),
        "typescript" => matches!(
            word,
            "string"
                | "number"
                | "boolean"
                | "any"
                | "unknown"
                | "never"
                | "object"
                | "symbol"
                | "bigint"
                | "Promise"
                | "Record"
                | "Partial"
                | "Required"
                | "Readonly"
                | "Array"
                | "Map"
                | "Set"
        ),
        "python" => matches!(
            word,
            "int" | "float" | "str" | "bool" | "bytes" | "list" | "dict" | "set" | "tuple"
        ),
        _ => false,
    }
}

fn is_pascal_type(word: &str) -> bool {
    let mut chars = word.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !first.is_ascii_uppercase() {
        return false;
    }
    chars.any(|c| c.is_ascii_lowercase())
}

fn is_all_caps_const(word: &str) -> bool {
    word.len() >= 2
        && word.bytes().any(|b| b.is_ascii_uppercase())
        && word
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
}

fn highlight_code_line(line: &str, lang: &str, sp: &SyntaxPalette) -> Vec<(Color32, String)> {
    let mut out = Vec::new();
    let bytes = line.as_bytes();
    let mut i = 0usize;
    let allow_dash_ident = matches!(lang, "bash" | "powershell");
    let hash_comment = matches!(lang, "python" | "bash" | "powershell");
    let slash_comment = matches!(lang, "rust" | "typescript" | "javascript");

    while i < bytes.len() {
        let b = bytes[i];

        if b == b' ' || b == b'\t' {
            let start = i;
            while i < bytes.len() && (bytes[i] == b' ' || bytes[i] == b'\t') {
                i += 1;
            }
            push_span(&mut out, sp.plain, &line[start..i]);
            continue;
        }

        if slash_comment && i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'/' {
            push_span(&mut out, sp.comment, &line[i..]);
            break;
        }
        if slash_comment && i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'*' {
            let start = i;
            i += 2;
            while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += next_char_len(line, i);
            }
            if i + 1 < bytes.len() {
                i += 2;
            } else {
                i = bytes.len();
            }
            push_span(&mut out, sp.comment, &line[start..i]);
            continue;
        }

        if lang == "powershell" && i + 1 < bytes.len() && bytes[i] == b'<' && bytes[i + 1] == b'#' {
            let start = i;
            i += 2;
            while i + 1 < bytes.len() && !(bytes[i] == b'#' && bytes[i + 1] == b'>') {
                i += next_char_len(line, i);
            }
            if i + 1 < bytes.len() {
                i += 2;
            } else {
                i = bytes.len();
            }
            push_span(&mut out, sp.comment, &line[start..i]);
            continue;
        }

        if hash_comment && b == b'#' {
            push_span(&mut out, sp.comment, &line[i..]);
            break;
        }

        // Rust attributes #[...] / #![...]
        if lang == "rust" && b == b'#' {
            let is_inner_attr = i + 2 < bytes.len() && bytes[i + 1] == b'!' && bytes[i + 2] == b'[';
            let is_outer_attr = i + 1 < bytes.len() && bytes[i + 1] == b'[';
            if is_inner_attr || is_outer_attr {
                let start = i;
                let mut depth = 0usize;
                while i < bytes.len() {
                    if bytes[i] == b'[' {
                        depth += 1;
                    } else if bytes[i] == b']' {
                        depth = depth.saturating_sub(1);
                        i += 1;
                        if depth == 0 {
                            break;
                        }
                        continue;
                    }
                    i += next_char_len(line, i);
                }
                push_span(&mut out, sp.macro_attr, &line[start..i]);
                continue;
            }
        }

        // Python / TS decorators
        if matches!(lang, "python" | "typescript") && b == b'@' {
            let start = i;
            i += 1;
            while i < bytes.len()
                && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_' || bytes[i] == b'.')
            {
                i += 1;
            }
            push_span(&mut out, sp.macro_attr, &line[start..i]);
            continue;
        }

        // Shell / PowerShell variables ($VAR / ${VAR} / $env:PATH)
        if matches!(lang, "bash" | "powershell") && b == b'$' {
            let start = i;
            i += 1;
            if i < bytes.len() && bytes[i] == b'{' {
                while i < bytes.len() && bytes[i] != b'}' {
                    i += next_char_len(line, i);
                }
                if i < bytes.len() {
                    i += 1;
                }
            } else {
                while i < bytes.len()
                    && (bytes[i].is_ascii_alphanumeric()
                        || bytes[i] == b'_'
                        || (lang == "powershell" && bytes[i] == b':'))
                {
                    i += 1;
                }
            }
            let word = &line[start..i];
            let col = if is_literal_const(lang, word) {
                sp.number
            } else {
                sp.var
            };
            push_span(&mut out, col, word);
            continue;
        }

        // Rust raw strings r"..." or r#"..."#
        if lang == "rust" && (b == b'r' || b == b'b') {
            if b == b'b' && i + 1 < bytes.len() && bytes[i + 1] == b'"' {
                let end = scan_quoted(line, i + 1, b'"', Some(b'\\'));
                push_span(&mut out, sp.string, &line[i..end]);
                i = end;
                continue;
            }
            if b == b'r' {
                let mut hashes = 0usize;
                let mut j = i + 1;
                while j < bytes.len() && bytes[j] == b'#' {
                    hashes += 1;
                    j += 1;
                }
                if j < bytes.len() && bytes[j] == b'"' {
                    let start = i;
                    i = j + 1;
                    while i < bytes.len() {
                        if bytes[i] == b'"' {
                            let mut close_h = 0usize;
                            let mut k = i + 1;
                            while close_h < hashes && k < bytes.len() && bytes[k] == b'#' {
                                close_h += 1;
                                k += 1;
                            }
                            if close_h == hashes {
                                i = k;
                                break;
                            }
                        }
                        i += next_char_len(line, i);
                    }
                    push_span(&mut out, sp.string, &line[start..i]);
                    continue;
                }
            }
        }

        // Strings & single-quoted literals / Rust lifetimes
        if b == b'"' {
            let esc = if lang == "powershell" {
                Some(b'`')
            } else {
                Some(b'\\')
            };
            let end = scan_quoted(line, i, b'"', esc);
            push_span(&mut out, sp.string, &line[i..end]);
            i = end;
            continue;
        }
        if b == b'`' && matches!(lang, "typescript" | "javascript" | "bash") {
            let end = scan_quoted(line, i, b'`', Some(b'\\'));
            push_span(&mut out, sp.string, &line[i..end]);
            i = end;
            continue;
        }
        if b == b'\'' {
            if lang == "rust" {
                let (end, is_char_lit) = scan_rust_char_or_lifetime(line, i);
                let col = if is_char_lit {
                    sp.string
                } else {
                    sp.macro_attr
                };
                push_span(&mut out, col, &line[i..end]);
                i = end;
                continue;
            }
            let esc = if lang == "powershell" {
                None
            } else {
                Some(b'\\')
            };
            let end = scan_quoted(line, i, b'\'', esc);
            push_span(&mut out, sp.string, &line[i..end]);
            i = end;
            continue;
        }

        // Numbers
        if b.is_ascii_digit() {
            let start = i;
            i += 1;
            while i < bytes.len()
                && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_' || bytes[i] == b'.')
            {
                if bytes[i] == b'.'
                    && i + 1 < bytes.len()
                    && !bytes[i + 1].is_ascii_digit()
                {
                    break;
                }
                i += 1;
            }
            push_span(&mut out, sp.number, &line[start..i]);
            continue;
        }

        // Bash / PowerShell `--flag` or `-Flag`
        if allow_dash_ident
            && b == b'-'
            && i + 1 < bytes.len()
            && (bytes[i + 1].is_ascii_alphabetic() || bytes[i + 1] == b'-')
        {
            let start = i;
            i += 1;
            while i < bytes.len()
                && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_' || bytes[i] == b'-')
            {
                i += 1;
            }
            let word = &line[start..i];
            let col = if is_keyword(lang, word) {
                sp.keyword
            } else {
                sp.var
            };
            push_span(&mut out, col, word);
            continue;
        }

        // Identifiers, keywords, types, macros, function calls
        if b.is_ascii_alphabetic() || b == b'_' {
            let start = i;
            i += 1;
            while i < bytes.len()
                && (bytes[i].is_ascii_alphanumeric()
                    || bytes[i] == b'_'
                    || (allow_dash_ident && bytes[i] == b'-'))
            {
                i += 1;
            }
            // Rust macro invocation `name!`
            if lang == "rust" && i < bytes.len() && bytes[i] == b'!' {
                i += 1;
                push_span(&mut out, sp.macro_attr, &line[start..i]);
                continue;
            }

            let word = &line[start..i];
            let mut look = i;
            while look < bytes.len() && (bytes[look] == b' ' || bytes[look] == b'\t') {
                look += 1;
            }
            let is_call = look < bytes.len() && bytes[look] == b'(';

            let col = if is_keyword(lang, word) {
                sp.keyword
            } else if is_literal_const(lang, word) {
                sp.number
            } else if is_builtin_type(lang, word) {
                sp.type_name
            } else if is_call {
                sp.func
            } else if is_all_caps_const(word) {
                sp.number
            } else if is_pascal_type(word) {
                sp.type_name
            } else {
                sp.plain
            };
            push_span(&mut out, col, word);
            continue;
        }

        // Punctuation / operators / non-ASCII UTF-8
        let len = if b < 0x80 {
            1
        } else {
            next_char_len(line, i)
        };
        let col = if b < 0x80 && b.is_ascii_punctuation() {
            sp.punct
        } else {
            sp.plain
        };
        push_span(&mut out, col, &line[i..i + len]);
        i += len;
    }

    out
}

fn highlight_json_line(line: &str, sp: &SyntaxPalette) -> Vec<(Color32, String)> {
    let mut out = Vec::new();
    let bytes = line.as_bytes();
    let mut i = 0usize;

    while i < bytes.len() {
        let b = bytes[i];
        if b == b' ' || b == b'\t' {
            let start = i;
            while i < bytes.len() && (bytes[i] == b' ' || bytes[i] == b'\t') {
                i += 1;
            }
            push_span(&mut out, sp.plain, &line[start..i]);
            continue;
        }
        if i + 1 < bytes.len() && b == b'/' && bytes[i + 1] == b'/' {
            push_span(&mut out, sp.comment, &line[i..]);
            break;
        }
        if b == b'"' {
            let end = scan_quoted(line, i, b'"', Some(b'\\'));
            let mut look = end;
            while look < bytes.len() && (bytes[look] == b' ' || bytes[look] == b'\t') {
                look += 1;
            }
            let is_key = look < bytes.len() && bytes[look] == b':';
            push_span(
                &mut out,
                if is_key { sp.func } else { sp.string },
                &line[i..end],
            );
            i = end;
            continue;
        }
        if b.is_ascii_digit()
            || (b == b'-' && i + 1 < bytes.len() && bytes[i + 1].is_ascii_digit())
        {
            let start = i;
            i += 1;
            while i < bytes.len()
                && (bytes[i].is_ascii_digit()
                    || matches!(bytes[i], b'.' | b'e' | b'E' | b'+' | b'-'))
            {
                i += 1;
            }
            push_span(&mut out, sp.number, &line[start..i]);
            continue;
        }
        if b.is_ascii_alphabetic() {
            let start = i;
            while i < bytes.len() && bytes[i].is_ascii_alphanumeric() {
                i += 1;
            }
            let word = &line[start..i];
            let col = if matches!(word, "true" | "false" | "null") {
                sp.keyword
            } else {
                sp.plain
            };
            push_span(&mut out, col, word);
            continue;
        }
        let len = next_char_len(line, i);
        let col = if b < 0x80 && b.is_ascii_punctuation() {
            sp.punct
        } else {
            sp.plain
        };
        push_span(&mut out, col, &line[i..i + len]);
        i += len;
    }

    out
}

fn highlight_toml_line(line: &str, sp: &SyntaxPalette) -> Vec<(Color32, String)> {
    let mut out = Vec::new();
    let trimmed = line.trim_start();
    if trimmed.starts_with('[') {
        if let Some(comment_idx) = line.find('#') {
            push_span(&mut out, sp.keyword, &line[..comment_idx]);
            push_span(&mut out, sp.comment, &line[comment_idx..]);
        } else {
            push_span(&mut out, sp.keyword, line);
        }
        return out;
    }

    let bytes = line.as_bytes();
    let mut i = 0usize;
    let mut seen_eq = false;

    while i < bytes.len() {
        let b = bytes[i];
        if b == b' ' || b == b'\t' {
            let start = i;
            while i < bytes.len() && (bytes[i] == b' ' || bytes[i] == b'\t') {
                i += 1;
            }
            push_span(&mut out, sp.plain, &line[start..i]);
            continue;
        }
        if b == b'#' {
            push_span(&mut out, sp.comment, &line[i..]);
            break;
        }
        if b == b'=' {
            seen_eq = true;
            push_span(&mut out, sp.punct, "=");
            i += 1;
            continue;
        }
        if b == b'"' {
            let end = scan_quoted(line, i, b'"', Some(b'\\'));
            push_span(
                &mut out,
                if seen_eq { sp.string } else { sp.func },
                &line[i..end],
            );
            i = end;
            continue;
        }
        if b == b'\'' {
            let end = scan_quoted(line, i, b'\'', None);
            push_span(
                &mut out,
                if seen_eq { sp.string } else { sp.func },
                &line[i..end],
            );
            i = end;
            continue;
        }
        if seen_eq && b.is_ascii_digit() {
            let start = i;
            while i < bytes.len()
                && (bytes[i].is_ascii_alphanumeric() || matches!(bytes[i], b'.' | b'_' | b'-' | b':'))
            {
                i += 1;
            }
            push_span(&mut out, sp.number, &line[start..i]);
            continue;
        }
        if b.is_ascii_alphanumeric() || b == b'_' || b == b'-' {
            let start = i;
            while i < bytes.len()
                && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_' || bytes[i] == b'-')
            {
                i += 1;
            }
            let word = &line[start..i];
            let col = if !seen_eq {
                sp.func
            } else if matches!(word, "true" | "false") {
                sp.number
            } else {
                sp.plain
            };
            push_span(&mut out, col, word);
            continue;
        }
        let len = next_char_len(line, i);
        let col = if b < 0x80 && b.is_ascii_punctuation() {
            sp.punct
        } else {
            sp.plain
        };
        push_span(&mut out, col, &line[i..i + len]);
        i += len;
    }

    out
}

fn highlight_markdown_line(line: &str, sp: &SyntaxPalette) -> Vec<(Color32, String)> {
    let mut out = Vec::new();
    let trimmed = line.trim_start();
    if trimmed.starts_with('#') {
        push_span(&mut out, sp.keyword, line);
        return out;
    }
    if trimmed.starts_with('>') {
        push_span(&mut out, sp.comment, line);
        return out;
    }
    if trimmed.starts_with("```") {
        push_span(&mut out, sp.macro_attr, line);
        return out;
    }

    let bytes = line.as_bytes();
    let mut i = 0usize;

    // Highlight leading list marker (- , * , + , 1. )
    let lead_ws = line.len() - trimmed.len();
    if lead_ws > 0 {
        push_span(&mut out, sp.plain, &line[..lead_ws]);
        i = lead_ws;
    }
    if trimmed.starts_with("- ") || trimmed.starts_with("* ") || trimmed.starts_with("+ ") {
        push_span(&mut out, sp.keyword, &line[i..i + 2]);
        i += 2;
    }

    while i < bytes.len() {
        let b = bytes[i];
        if b == b'`' {
            let end = scan_quoted(line, i, b'`', None);
            push_span(&mut out, sp.string, &line[i..end]);
            i = end;
            continue;
        }
        if i + 1 < bytes.len() && b == b'*' && bytes[i + 1] == b'*' {
            if let Some(rel_end) = line[i + 2..].find("**") {
                let end = i + 2 + rel_end + 2;
                push_span(&mut out, sp.bold, &line[i..end]);
                i = end;
                continue;
            }
        }
        if b == b'[' {
            if let Some(rel_close) = line[i + 1..].find(']') {
                let close_idx = i + 1 + rel_close;
                if close_idx + 1 < bytes.len() && bytes[close_idx + 1] == b'(' {
                    if let Some(rel_paren) = line[close_idx + 2..].find(')') {
                        let end_paren = close_idx + 2 + rel_paren + 1;
                        push_span(&mut out, sp.func, &line[i..=close_idx]);
                        push_span(&mut out, sp.var, &line[close_idx + 1..end_paren]);
                        i = end_paren;
                        continue;
                    }
                }
            }
        }
        let len = next_char_len(line, i);
        push_span(&mut out, sp.plain, &line[i..i + len]);
        i += len;
    }

    out
}

fn highlight_diff_line(line: &str, sp: &SyntaxPalette) -> Vec<(Color32, String)> {
    let mut out = Vec::new();
    if line.starts_with("diff --git ")
        || line.starts_with("index ")
        || line.starts_with("+++ ")
        || line.starts_with("--- ")
        || line.starts_with("new file mode")
        || line.starts_with("deleted file mode")
    {
        push_span(&mut out, sp.diff_header, line);
    } else if let Some(after) = line.strip_prefix("@@") {
        if let Some(end_idx) = after.find("@@") {
            let split = 2 + end_idx + 2;
            push_span(&mut out, sp.diff_hunk, &line[..split]);
            if split < line.len() {
                push_span(&mut out, sp.comment, &line[split..]);
            }
        } else {
            push_span(&mut out, sp.diff_hunk, line);
        }
    } else if line.starts_with('+') {
        push_span(&mut out, sp.diff_add, line);
    } else if line.starts_with('-') {
        push_span(&mut out, sp.diff_remove, line);
    } else {
        push_span(&mut out, sp.plain, line);
    }
    out
}

/// Highlights a single line into palette-aware colored text spans, preserving every byte of `line`.
pub fn highlight_line_spans(
    line: &str,
    lang: &str,
    p: &crate::theme::ThemePalette,
) -> Vec<(Color32, String)> {
    if line.is_empty() {
        return Vec::new();
    }
    let sp = SyntaxPalette::from_theme(p);
    match normalize_lang(lang) {
        "rust" | "typescript" | "javascript" | "python" | "bash" | "powershell" => {
            highlight_code_line(line, normalize_lang(lang), &sp)
        }
        "json" => highlight_json_line(line, &sp),
        "toml" => highlight_toml_line(line, &sp),
        "markdown" => highlight_markdown_line(line, &sp),
        "diff" => highlight_diff_line(line, &sp),
        _ => vec![(sp.plain, line.to_string())],
    }
}

/// Builds an `egui::text::LayoutJob` for a single highlighted line using the provided theme palette & font.
pub fn highlight_line_to_job(
    line: &str,
    lang: &str,
    p: &crate::theme::ThemePalette,
    font_id: FontId,
) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    let spans = highlight_line_spans(line, lang, p);
    if spans.is_empty() {
        job.append("", 0.0, TextFormat::simple(font_id, p.fg_primary));
        return job;
    }
    for (color, text) in spans {
        job.append(&text, 0.0, TextFormat::simple(font_id.clone(), color));
    }
    job
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::{
        wcag_contrast_ratio, PALETTE_AQRO_DAYLIGHT, PALETTE_AQRO_RESERVE, PALETTE_HIGH_CONTRAST_DARK,
    };

    #[test]
    fn detects_all_supported_extensions_and_filenames() {
        assert_eq!(detect_lang_from_path("src/main.rs"), "rust");
        assert_eq!(detect_lang_from_path(r"C:\repo\ui\App.tsx"), "typescript");
        assert_eq!(detect_lang_from_path("index.mjs"), "javascript");
        assert_eq!(detect_lang_from_path("scripts/check.py"), "python");
        assert_eq!(detect_lang_from_path("package.json"), "json");
        assert_eq!(detect_lang_from_path("Cargo.toml"), "toml");
        assert_eq!(detect_lang_from_path("deploy.sh"), "bash");
        assert_eq!(detect_lang_from_path("build.ps1"), "powershell");
        assert_eq!(detect_lang_from_path("README.md"), "markdown");
        assert_eq!(detect_lang_from_path("changes.patch"), "diff");
        assert_eq!(detect_lang_from_path("notes.txt"), "plain");
    }

    #[test]
    fn spans_preserve_exact_input_across_languages_and_unicode() {
        let cases = [
            ("rust", "pub fn foo<'a>(s: &'a str) -> Option<usize> { // café 🚀\n    Some(42)\n}"),
            ("typescript", "export async function run(id: string): Promise<number> { return 7; }"),
            ("javascript", "const msg = `hello ${name}`; // ok"),
            ("python", "def greet(name: str = 'world'): # comment"),
            ("json", r#"{"name": "aqro", "count": 12, "ok": true}"#),
            ("toml", r#"[dependencies] # header"#),
            ("bash", r#"export PATH="$HOME/bin:$PATH" # setup"#),
            ("powershell", r#"Write-Host "Hi $env:USERNAME" -ForegroundColor Green"#),
            ("markdown", "# Title with `code` and **bold** [link](https://aqro.dev)"),
            ("diff", "@@ -10,2 +10,3 @@ fn main()"),
            ("plain", "plain text café 日本語"),
        ];

        for (lang, line) in cases {
            for pal in [&PALETTE_AQRO_RESERVE, &PALETTE_AQRO_DAYLIGHT, &PALETTE_HIGH_CONTRAST_DARK] {
                let spans = highlight_line_spans(line, lang, pal);
                let reconstructed: String = spans.iter().map(|(_, s)| s.as_str()).collect();
                assert_eq!(reconstructed, line, "Round-trip mismatch for {lang}");
                for (col, txt) in &spans {
                    if !txt.trim().is_empty() {
                        let cr = wcag_contrast_ratio(*col, pal.bg_terminal);
                        assert!(
                            cr >= 4.5,
                            "Token {txt:?} in {lang} failed WCAG AA contrast ({cr:.2}) on is_light={}",
                            pal.is_light
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn rust_lifetime_does_not_swallow_rest_of_line_as_string() {
        let line = "fn parse<'a>(input: &'a str) -> &'static str { \"ok\" }";
        let spans = highlight_line_spans(line, "rust", &PALETTE_AQRO_RESERVE);
        assert!(spans.iter().any(|(col, t)| t == "fn" && *col == PALETTE_AQRO_RESERVE.accent_primary));
        assert!(spans.iter().any(|(col, t)| t == "\"ok\"" && *col == PALETTE_AQRO_RESERVE.status_working));
    }

    #[test]
    fn layout_job_builds_for_empty_and_non_empty_lines() {
        let font = FontId::monospace(12.0);
        let empty = highlight_line_to_job("", "rust", &PALETTE_AQRO_DAYLIGHT, font.clone());
        assert_eq!(empty.sections.len(), 1);
        let non_empty = highlight_line_to_job("let x = 1;", "rust", &PALETTE_AQRO_DAYLIGHT, font);
        assert!(non_empty.sections.len() >= 3);
    }
}
