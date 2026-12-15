//! A small syntax highlighter for the built-in file editor. One tokenizer, configured per
//! language: comments, strings, numbers, keywords, plus the few shapes that matter in server
//! files (keys in YAML/INI/JSON/env files, section headers, tags in markup, shell variables).

use egui::text::{LayoutJob, TextFormat};
use egui::{Color32, FontId};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Lang {
    Plain,
    Shell,
    Python,
    Js,
    Json,
    Yaml,
    Ini,
    Toml,
    Env,
    Nginx,
    Docker,
    Sql,
    Rust,
    Go,
    C,
    Php,
    Ruby,
    Lua,
    Markup,
    Css,
    Markdown,
}

impl Lang {
    pub fn label(self) -> &'static str {
        match self {
            Lang::Plain => "Plain text",
            Lang::Shell => "Shell",
            Lang::Python => "Python",
            Lang::Js => "JavaScript / TypeScript",
            Lang::Json => "JSON",
            Lang::Yaml => "YAML",
            Lang::Ini => "INI / config",
            Lang::Toml => "TOML",
            Lang::Env => "Environment",
            Lang::Nginx => "nginx",
            Lang::Docker => "Dockerfile",
            Lang::Sql => "SQL",
            Lang::Rust => "Rust",
            Lang::Go => "Go",
            Lang::C => "C / C++ / Java",
            Lang::Php => "PHP",
            Lang::Ruby => "Ruby",
            Lang::Lua => "Lua",
            Lang::Markup => "HTML / XML",
            Lang::Css => "CSS",
            Lang::Markdown => "Markdown",
        }
    }
}

/// Guess the language from the file name, then from a `#!` line.
pub fn detect(name: &str, text: &str) -> Lang {
    let lower = name.to_ascii_lowercase();
    let ext = lower.rsplit_once('.').map(|(_, e)| e).unwrap_or("");
    let by_name = match lower.as_str() {
        "dockerfile" | "containerfile" => Some(Lang::Docker),
        "makefile" | "gnumakefile" => Some(Lang::Shell),
        ".bashrc" | ".bash_profile" | ".profile" | ".zshrc" | ".bash_aliases" | ".bash_logout" => Some(Lang::Shell),
        ".env" | "environment" => Some(Lang::Env),
        "nginx.conf" => Some(Lang::Nginx),
        ".gitconfig" | ".editorconfig" | "my.cnf" | "php.ini" => Some(Lang::Ini),
        "gemfile" | "rakefile" | "vagrantfile" => Some(Lang::Ruby),
        _ if lower.starts_with("dockerfile.") || lower.ends_with(".dockerfile") => Some(Lang::Docker),
        _ if lower.starts_with(".env.") => Some(Lang::Env),
        _ => None,
    };
    if let Some(l) = by_name {
        return l;
    }
    let by_ext = match ext {
        "sh" | "bash" | "zsh" | "ksh" | "fish" => Lang::Shell,
        "py" | "pyw" => Lang::Python,
        "js" | "mjs" | "cjs" | "jsx" | "ts" | "tsx" | "mts" => Lang::Js,
        "json" | "jsonc" | "json5" => Lang::Json,
        "yml" | "yaml" => Lang::Yaml,
        "ini" | "cfg" | "cnf" | "properties" | "service" | "timer" | "socket" | "desktop" => Lang::Ini,
        "toml" => Lang::Toml,
        "env" => Lang::Env,
        "sql" => Lang::Sql,
        "rs" => Lang::Rust,
        "go" => Lang::Go,
        "c" | "h" | "cc" | "cpp" | "hpp" | "cxx" | "java" | "kt" | "kts" | "cs" | "swift" | "scala" | "dart" => Lang::C,
        "php" | "phtml" => Lang::Php,
        "rb" | "erb" => Lang::Ruby,
        "lua" => Lang::Lua,
        "html" | "htm" | "xml" | "svg" | "xhtml" | "vue" | "svelte" | "plist" | "xsl" => Lang::Markup,
        "css" | "scss" | "sass" | "less" => Lang::Css,
        "md" | "markdown" => Lang::Markdown,
        "conf" if lower.contains("nginx") || text.contains("server {") || text.contains("location ") => Lang::Nginx,
        "conf" => Lang::Ini,
        _ => Lang::Plain,
    };
    if by_ext != Lang::Plain {
        return by_ext;
    }
    let first = text.lines().next().unwrap_or("");
    if first.starts_with("#!") {
        if first.contains("python") {
            return Lang::Python;
        }
        if first.contains("node") || first.contains("deno") || first.contains("bun") {
            return Lang::Js;
        }
        if first.contains("ruby") {
            return Lang::Ruby;
        }
        if first.contains("php") {
            return Lang::Php;
        }
        return Lang::Shell;
    }
    if lower.starts_with("crontab") || lower.ends_with(".rules") || lower.contains("sshd_config") || lower.contains("ssh_config") {
        return Lang::Shell;
    }
    Lang::Plain
}

/// Colours for one theme.
#[derive(Clone, Copy)]
pub struct Colors {
    pub text: Color32,
    pub comment: Color32,
    pub string: Color32,
    pub number: Color32,
    pub keyword: Color32,
    pub key: Color32,
    pub tag: Color32,
    pub variable: Color32,
    pub punct: Color32,
}

impl Colors {
    pub fn for_theme(dark: bool, text: Color32) -> Colors {
        let c = crate::theme::rgb;
        if dark {
            Colors { text, comment: c(0x6A7686), string: c(0x9FD98C), number: c(0xF2A65A), keyword: c(0xC792EA), key: c(0x7CB7FF), tag: c(0xFF7B8A), variable: c(0x5FD4D9), punct: c(0x8C99A8) }
        } else {
            Colors { text, comment: c(0x8A909A), string: c(0x1F7A3A), number: c(0xB35900), keyword: c(0x8250DF), key: c(0x1F5FB8), tag: c(0xC0263A), variable: c(0x0E7C86), punct: c(0x6B717B) }
        }
    }
}

struct Spec {
    line: &'static [&'static str],
    block: Option<(&'static str, &'static str)>,
    quotes: &'static [char],
    keywords: &'static [&'static str],
    /// `$name` / `${name}` are variables.
    dollar_vars: bool,
    /// Words before `:` / `=` at the start of a line are keys.
    key_sep: Option<&'static [char]>,
    /// `[section]` lines.
    sections: bool,
    /// SQL and friends: keywords in any case.
    nocase: bool,
}

const SHELL_KW: &[&str] = &["if", "then", "else", "elif", "fi", "for", "while", "until", "do", "done", "case", "esac", "in", "function", "return", "exit", "export", "local", "readonly", "set", "unset", "source", "alias", "echo", "cd", "sudo", "true", "false", "break", "continue", "shift", "trap", "eval", "exec", "declare", "let", "test"];
const PY_KW: &[&str] = &["def", "class", "return", "if", "elif", "else", "for", "while", "in", "not", "and", "or", "is", "import", "from", "as", "with", "try", "except", "finally", "raise", "pass", "break", "continue", "lambda", "yield", "global", "nonlocal", "assert", "del", "async", "await", "None", "True", "False", "self", "print"];
const JS_KW: &[&str] = &["function", "return", "if", "else", "for", "while", "do", "switch", "case", "break", "continue", "const", "let", "var", "new", "class", "extends", "import", "from", "export", "default", "async", "await", "try", "catch", "finally", "throw", "typeof", "instanceof", "in", "of", "this", "super", "null", "undefined", "true", "false", "interface", "type", "enum", "implements", "public", "private", "protected", "readonly", "static", "as", "void", "yield", "delete"];
const JSON_KW: &[&str] = &["true", "false", "null"];
const YAML_KW: &[&str] = &["true", "false", "null", "yes", "no", "on", "off", "True", "False", "Yes", "No", "~"];
const INI_KW: &[&str] = &["true", "false", "yes", "no", "on", "off"];
const NGINX_KW: &[&str] = &["server", "location", "listen", "server_name", "root", "index", "return", "rewrite", "proxy_pass", "proxy_set_header", "include", "upstream", "http", "events", "if", "try_files", "ssl_certificate", "ssl_certificate_key", "add_header", "error_page", "access_log", "error_log", "gzip", "client_max_body_size", "worker_processes", "worker_connections", "user", "alias", "deny", "allow", "fastcgi_pass", "set", "map", "default_server", "ssl", "http2", "on", "off"];
const DOCKER_KW: &[&str] = &["FROM", "RUN", "CMD", "COPY", "ADD", "ENV", "ARG", "EXPOSE", "WORKDIR", "ENTRYPOINT", "VOLUME", "USER", "LABEL", "HEALTHCHECK", "SHELL", "ONBUILD", "STOPSIGNAL", "AS"];
const SQL_KW: &[&str] = &["select", "from", "where", "insert", "into", "values", "update", "set", "delete", "create", "table", "drop", "alter", "add", "index", "primary", "key", "foreign", "references", "join", "left", "right", "inner", "outer", "on", "group", "by", "order", "having", "limit", "offset", "and", "or", "not", "null", "is", "as", "distinct", "union", "all", "exists", "in", "like", "between", "case", "when", "then", "else", "end", "default", "unique", "database", "grant", "begin", "commit", "rollback", "int", "integer", "varchar", "text", "boolean", "timestamp", "serial", "true", "false"];
const RUST_KW: &[&str] = &["fn", "let", "mut", "pub", "use", "mod", "struct", "enum", "impl", "trait", "for", "while", "loop", "if", "else", "match", "return", "self", "Self", "crate", "super", "as", "in", "where", "const", "static", "async", "await", "move", "ref", "dyn", "true", "false", "Some", "None", "Ok", "Err", "unsafe", "type", "break", "continue"];
const GO_KW: &[&str] = &["func", "package", "import", "return", "if", "else", "for", "range", "switch", "case", "default", "break", "continue", "go", "defer", "select", "chan", "map", "struct", "interface", "type", "var", "const", "nil", "true", "false", "err"];
const C_KW: &[&str] = &["int", "char", "void", "float", "double", "long", "short", "unsigned", "signed", "struct", "union", "enum", "typedef", "static", "const", "extern", "return", "if", "else", "for", "while", "do", "switch", "case", "default", "break", "continue", "sizeof", "class", "public", "private", "protected", "new", "delete", "this", "true", "false", "null", "nullptr", "namespace", "using", "template", "import", "package", "final", "override", "virtual", "boolean", "string", "var", "val", "fun", "throw", "throws", "try", "catch", "finally", "include", "define"];
const PHP_KW: &[&str] = &["function", "return", "if", "else", "elseif", "foreach", "for", "while", "as", "echo", "print", "class", "public", "private", "protected", "static", "new", "use", "namespace", "require", "require_once", "include", "include_once", "true", "false", "null", "array", "isset", "unset", "empty", "try", "catch", "throw", "extends", "implements", "const", "fn", "match"];
const RUBY_KW: &[&str] = &["def", "end", "class", "module", "if", "elsif", "else", "unless", "while", "until", "for", "in", "do", "return", "yield", "begin", "rescue", "ensure", "require", "include", "attr_accessor", "self", "nil", "true", "false", "and", "or", "not", "then", "puts", "lambda", "proc"];
const LUA_KW: &[&str] = &["function", "local", "end", "if", "then", "else", "elseif", "for", "in", "do", "while", "repeat", "until", "return", "break", "nil", "true", "false", "and", "or", "not"];
const CSS_KW: &[&str] = &["important", "media", "import", "keyframes", "font-face", "supports"];

fn spec(lang: Lang) -> Spec {
    let base = Spec { line: &[], block: None, quotes: &['"', '\''], keywords: &[], dollar_vars: false, key_sep: None, sections: false, nocase: false };
    match lang {
        Lang::Plain | Lang::Markdown => Spec { quotes: &[], ..base },
        Lang::Shell => Spec { line: &["#"], quotes: &['"', '\'', '`'], keywords: SHELL_KW, dollar_vars: true, ..base },
        Lang::Python => Spec { line: &["#"], keywords: PY_KW, ..base },
        Lang::Js => Spec { line: &["//"], block: Some(("/*", "*/")), quotes: &['"', '\'', '`'], keywords: JS_KW, ..base },
        Lang::Json => Spec { line: &["//"], block: Some(("/*", "*/")), quotes: &['"'], keywords: JSON_KW, ..base },
        Lang::Yaml => Spec { line: &["#"], keywords: YAML_KW, key_sep: Some(&[':']), dollar_vars: true, ..base },
        Lang::Ini => Spec { line: &["#", ";"], keywords: INI_KW, key_sep: Some(&['=', ':']), sections: true, ..base },
        Lang::Toml => Spec { line: &["#"], keywords: INI_KW, key_sep: Some(&['=']), sections: true, ..base },
        Lang::Env => Spec { line: &["#"], key_sep: Some(&['=']), dollar_vars: true, ..base },
        Lang::Nginx => Spec { line: &["#"], keywords: NGINX_KW, dollar_vars: true, ..base },
        Lang::Docker => Spec { line: &["#"], keywords: DOCKER_KW, dollar_vars: true, ..base },
        Lang::Sql => Spec { line: &["--", "#"], block: Some(("/*", "*/")), keywords: SQL_KW, nocase: true, ..base },
        Lang::Rust => Spec { line: &["//"], block: Some(("/*", "*/")), quotes: &['"'], keywords: RUST_KW, ..base },
        Lang::Go => Spec { line: &["//"], block: Some(("/*", "*/")), quotes: &['"', '`', '\''], keywords: GO_KW, ..base },
        Lang::C => Spec { line: &["//"], block: Some(("/*", "*/")), keywords: C_KW, ..base },
        Lang::Php => Spec { line: &["//", "#"], block: Some(("/*", "*/")), keywords: PHP_KW, dollar_vars: true, ..base },
        Lang::Ruby => Spec { line: &["#"], keywords: RUBY_KW, ..base },
        Lang::Lua => Spec { line: &["--"], keywords: LUA_KW, ..base },
        Lang::Css => Spec { block: Some(("/*", "*/")), keywords: CSS_KW, ..base },
        Lang::Markup => Spec { block: Some(("<!--", "-->")), ..base },
    }
}

/// Lay out `text` in colour. Plain text (or anything over 400 KB) comes back one colour.
pub fn highlight(text: &str, lang: Lang, font: FontId, col: &Colors) -> LayoutJob {
    let mut job = LayoutJob::default();
    let push = |job: &mut LayoutJob, s: &str, c: Color32| {
        if !s.is_empty() {
            job.append(s, 0.0, TextFormat { font_id: font.clone(), color: c, ..Default::default() });
        }
    };
    if lang == Lang::Plain || text.len() > 400_000 {
        push(&mut job, text, col.text);
        return job;
    }
    if lang == Lang::Markdown {
        for line in text.split_inclusive('\n') {
            let t = line.trim_start();
            let c = if t.starts_with('#') {
                col.key
            } else if t.starts_with("```") || t.starts_with("    ") {
                col.string
            } else if t.starts_with("- ") || t.starts_with("* ") || t.starts_with("> ") {
                col.variable
            } else {
                col.text
            };
            push(&mut job, line, c);
        }
        return job;
    }
    let sp = spec(lang);
    let b = text.as_bytes();
    let n = b.len();
    let mut i = 0;
    let mut line_start = true;
    let mut in_tag = false;
    // The byte where plain text began, flushed before each token.
    let mut plain = 0;
    macro_rules! flush {
        ($upto:expr) => {
            if plain < $upto {
                push(&mut job, &text[plain..$upto], col.text);
            }
        };
    }
    while i < n {
        let rest = &text[i..];
        let ch = rest.chars().next().unwrap_or(' ');
        // Block comment.
        if let Some((open, close)) = sp.block {
            if rest.starts_with(open) {
                flush!(i);
                let end = rest[open.len()..].find(close).map(|e| i + open.len() + e + close.len()).unwrap_or(n);
                push(&mut job, &text[i..end], col.comment);
                i = end;
                plain = i;
                continue;
            }
        }
        // Markup tags: <name attr="v">.
        if lang == Lang::Markup {
            if ch == '<' {
                flush!(i);
                let mut j = i + 1;
                if j < n && (b[j] == b'/' || b[j] == b'!' || b[j] == b'?') {
                    j += 1;
                }
                while j < n && (b[j].is_ascii_alphanumeric() || b"-_:.".contains(&b[j])) {
                    j += 1;
                }
                push(&mut job, &text[i..j], col.tag);
                i = j;
                plain = i;
                in_tag = true;
                continue;
            }
            if in_tag {
                if ch == '>' || rest.starts_with("/>") {
                    flush!(i);
                    let l = if ch == '>' { 1 } else { 2 };
                    push(&mut job, &text[i..i + l], col.tag);
                    i += l;
                    plain = i;
                    in_tag = false;
                    continue;
                }
                if ch.is_ascii_alphabetic() {
                    flush!(i);
                    let mut j = i;
                    while j < n && (b[j].is_ascii_alphanumeric() || b"-_:@.".contains(&b[j])) {
                        j += 1;
                    }
                    push(&mut job, &text[i..j], col.key);
                    i = j;
                    plain = i;
                    continue;
                }
            } else {
                // Text between tags: only entities stand out.
                if ch == '&' {
                    if let Some(e) = rest.find(';').filter(|e| *e < 10) {
                        flush!(i);
                        push(&mut job, &text[i..i + e + 1], col.number);
                        i += e + 1;
                        plain = i;
                        continue;
                    }
                }
                i += ch.len_utf8();
                if ch == '\n' {
                    line_start = true;
                }
                continue;
            }
        }
        // Line comments: at line start, or after whitespace for `#` (so URLs and `$#` survive).
        let prev_ws = i == 0 || b[i - 1].is_ascii_whitespace();
        if sp.line.iter().any(|m| rest.starts_with(m) && (prev_ws || *m == "//" && lang != Lang::Shell)) && !(lang == Lang::Php && rest.starts_with("#[")) {
            flush!(i);
            let end = rest.find('\n').map(|e| i + e).unwrap_or(n);
            push(&mut job, &text[i..end], col.comment);
            i = end;
            plain = i;
            continue;
        }
        if line_start {
            // Leading blanks stay plain.
            let indent = rest.len() - rest.trim_start_matches([' ', '\t']).len();
            if indent > 0 {
                i += indent;
                continue;
            }
            line_start = false;
            let line_end = rest.find('\n').unwrap_or(rest.len());
            let line = &rest[..line_end];
            if sp.sections && line.starts_with('[') {
                flush!(i);
                push(&mut job, line, col.tag);
                i += line.len();
                plain = i;
                continue;
            }
            if let Some(seps) = sp.key_sep {
                let body = line.strip_prefix("- ").unwrap_or(line);
                let lead = line.len() - body.len();
                let body2 = if lang == Lang::Env { body.strip_prefix("export ").unwrap_or(body) } else { body };
                let lead = lead + (body.len() - body2.len());
                if let Some(k) = body2.find(|c: char| seps.contains(&c)) {
                    let key = &body2[..k];
                    let ok = !key.trim().is_empty() && key.trim().chars().all(|c| c.is_alphanumeric() || "_-.$@ /\"'*".contains(c)) && (lang != Lang::Yaml || body2[k + 1..].is_empty() || body2[k + 1..].starts_with([' ', '\t', '\r']));
                    if ok {
                        flush!(i);
                        push(&mut job, &text[i..i + lead], col.punct);
                        push(&mut job, key, col.key);
                        push(&mut job, &body2[k..k + 1], col.punct);
                        i += lead + k + 1;
                        plain = i;
                        continue;
                    }
                }
            }
        }
        if ch == '\n' {
            line_start = true;
            i += 1;
            continue;
        }
        // Strings.
        if sp.quotes.contains(&ch) {
            flush!(i);
            let mut j = i + 1;
            while j < n {
                if b[j] == b'\\' {
                    j += 2;
                    continue;
                }
                if b[j] as char == ch {
                    j += 1;
                    break;
                }
                // Single-line strings, except backticks and Python triple quotes.
                if b[j] == b'\n' && ch != '`' {
                    break;
                }
                j += 1;
            }
            let j = j.min(n);
            // JSON: a string followed by `:` is a key.
            let is_key = lang == Lang::Json && text[j..].trim_start_matches([' ', '\t']).starts_with(':');
            push(&mut job, &text[i..j], if is_key { col.key } else { col.string });
            i = j;
            plain = i;
            continue;
        }
        // Variables.
        if sp.dollar_vars && ch == '$' && i + 1 < n {
            let mut j = i + 1;
            if b[j] == b'{' {
                j = rest.find('}').map(|e| i + e + 1).unwrap_or(j + 1);
            } else {
                while j < n && (b[j].is_ascii_alphanumeric() || b[j] == b'_') {
                    j += 1;
                }
            }
            if j > i + 1 {
                flush!(i);
                push(&mut job, &text[i..j], col.variable);
                i = j;
                plain = i;
                continue;
            }
        }
        // Numbers.
        if ch.is_ascii_digit() && (i == 0 || !(b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'_')) {
            let mut j = i;
            while j < n && (b[j].is_ascii_alphanumeric() || b[j] == b'.' || b[j] == b'_') {
                j += 1;
            }
            flush!(i);
            push(&mut job, &text[i..j], col.number);
            i = j;
            plain = i;
            continue;
        }
        // Words: keywords.
        if ch.is_alphabetic() || ch == '_' || ch == '@' {
            let mut j = i + ch.len_utf8();
            while j < n && (b[j].is_ascii_alphanumeric() || b[j] == b'_' || (lang == Lang::Nginx && b[j] == b'_')) {
                j += 1;
            }
            let word = &text[i..j];
            let w = word.trim_start_matches('@');
            let kw = if sp.nocase { sp.keywords.iter().any(|k| k.eq_ignore_ascii_case(w)) } else { sp.keywords.contains(&w) };
            if kw {
                flush!(i);
                push(&mut job, word, col.keyword);
                plain = j;
            }
            i = j;
            continue;
        }
        i += ch.len_utf8();
    }
    flush!(n);
    job
}

#[cfg(test)]
mod tests {
    use super::*;

    fn colored(text: &str, lang: Lang) -> Vec<(String, Color32)> {
        let col = Colors::for_theme(true, Color32::WHITE);
        let job = highlight(text, lang, FontId::monospace(12.0), &col);
        assert_eq!(job.text, text, "highlighting must not change the text");
        job.sections.iter().map(|s| (job.text[s.byte_range.start.0..s.byte_range.end.0].to_string(), s.format.color)).collect()
    }

    #[test]
    fn detects_languages() {
        assert_eq!(detect("docker-compose.yml", ""), Lang::Yaml);
        assert_eq!(detect("Dockerfile", ""), Lang::Docker);
        assert_eq!(detect(".env", ""), Lang::Env);
        assert_eq!(detect("deploy", "#!/usr/bin/env bash\necho hi"), Lang::Shell);
        assert_eq!(detect("site.conf", "server {\n listen 80;\n}"), Lang::Nginx);
        assert_eq!(detect("README", "hello"), Lang::Plain);
    }

    #[test]
    fn highlights_without_losing_text() {
        let col = Colors::for_theme(true, Color32::WHITE);
        let samples = [
            ("a.sh", "#!/bin/bash\n# c\nif [ -f \"$HOME/x\" ]; then echo ${NAME} 42; fi\n"),
            ("a.yml", "services:\n  web:\n    image: \"nginx:1.27\" # pinned\n    ports:\n      - 80:80\n"),
            ("a.json", "{\"a\": [1, 2.5, true, null], \"b\": \"x\\\"y\"}"),
            ("a.html", "<!-- c --><div class=\"x\">a &amp; b</div><br/>"),
            ("a.ini", "[main]\nkey = value ; note\n"),
            ("a.py", "def f(x):\n    return 'é' + str(1)\n"),
            ("a.sql", "SELECT * FROM t WHERE id = 1; -- c\n"),
            ("a.txt", "plain"),
        ];
        for (name, text) in samples {
            let lang = detect(name, text);
            let job = highlight(text, lang, FontId::monospace(12.0), &col);
            assert_eq!(job.text, text, "{}", name);
        }
        let yml = colored("image: nginx # pinned\n", Lang::Yaml);
        assert!(yml.iter().any(|(s, c)| s == "image" && *c == col.key));
        assert!(yml.iter().any(|(s, c)| s == "# pinned" && *c == col.comment));
        let sh = colored("echo $HOME \"hi\"\n", Lang::Shell);
        assert!(sh.iter().any(|(s, c)| s == "echo" && *c == col.keyword));
        assert!(sh.iter().any(|(s, c)| s == "$HOME" && *c == col.variable));
        assert!(sh.iter().any(|(s, c)| s == "\"hi\"" && *c == col.string));
        let js = colored("{\"name\": \"x\"}", Lang::Json);
        assert!(js.iter().any(|(s, c)| s == "\"name\"" && *c == col.key));
        assert!(js.iter().any(|(s, c)| s == "\"x\"" && *c == col.string));
    }
}
