//! Legal documents (ToS / Privacy) — parity C# `LegalDocument` + `RawTextFetcher` + repository.

use std::collections::HashMap;
use std::sync::Mutex;

const MAX_BYTES: usize = 512 * 1024;
const TIMEOUT_MS: u64 = 12_000;
const UA: &str = "DemarVpn-Windows";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LegalDocument {
    Terms,
    Privacy,
}

impl LegalDocument {
    pub fn url(self) -> &'static str {
        match self {
            Self::Terms => {
                "https://raw.githubusercontent.com/demartltd/tos-pp/refs/heads/main/ToS.md"
            }
            Self::Privacy => {
                "https://raw.githubusercontent.com/demartltd/tos-pp/refs/heads/main/pp.md"
            }
        }
    }

    pub fn from_index(i: i32) -> Option<Self> {
        match i {
            0 => Some(Self::Terms),
            1 => Some(Self::Privacy),
            _ => None,
        }
    }
}

static CACHE: Mutex<Option<HashMap<LegalDocument, String>>> = Mutex::new(None);

fn cache() -> std::sync::MutexGuard<'static, Option<HashMap<LegalDocument, String>>> {
    CACHE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Pure decode for tests — parity C# `RawTextFetcher.Decode`.
pub fn decode(status: u16, bytes: &[u8]) -> Result<String, String> {
    if !(200..300).contains(&status) {
        return Err(format!("HTTP {status}"));
    }
    if bytes.len() > MAX_BYTES {
        return Err("Response too large".into());
    }
    let text = std::str::from_utf8(bytes)
        .map_err(|_| "Document empty or invalid".to_string())?
        .trim();
    if text.is_empty() {
        return Err("Document empty or invalid".into());
    }
    Ok(text.to_string())
}

fn fetch(url: &str) -> Result<String, String> {
    if !url.starts_with("https://") {
        return Err("Only HTTPS URLs are allowed".into());
    }
    let resp = ureq::Agent::config_builder()
        .timeout_global(Some(std::time::Duration::from_millis(TIMEOUT_MS)))
        .build()
        .new_agent()
        .get(url)
        .header("Accept", "text/plain, text/markdown, */*")
        .header("User-Agent", UA)
        .header("Cache-Control", "no-cache, no-store")
        .call()
        .map_err(|e| e.to_string())?;
    let status = resp.status().as_u16();
    let bytes = resp
        .into_body()
        .read_to_vec()
        .map_err(|e| e.to_string())?;
    decode(status, &bytes)
}

pub fn load(doc: LegalDocument) -> Result<String, String> {
    {
        let guard = cache();
        if let Some(map) = guard.as_ref() {
            if let Some(hit) = map.get(&doc) {
                return Ok(hit.clone());
            }
        }
    }
    let md = fetch(doc.url())?;
    let mut guard = cache();
    guard.get_or_insert_with(HashMap::new).insert(doc, md.clone());
    Ok(md)
}

/// Document chunk for UI (parity C# MarkdownBlocks).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DocChunk {
    Text(String),
    /// AT1=1 … AT3=3 — rendered larger / semibold like WinUI.
    Heading { level: u8, text: String },
    /// Thematic break `---` → 1px rule.
    Rule,
    TableRow { header: bool, col0: String, col1: String },
}

fn is_table_sep(line: &str) -> bool {
    let t = line.trim();
    t.contains('|')
        && t.chars()
            .all(|c| matches!(c, '|' | ':' | '-' | ' '))
        && t.chars().filter(|&c| c == '-').count() >= 2
}

fn is_rule(line: &str) -> bool {
    let t = line.trim();
    if t.contains('|') || t.len() < 3 {
        return false;
    }
    let marks: String = t.chars().filter(|c| !c.is_whitespace()).collect();
    marks.len() >= 3
        && marks
            .chars()
            .all(|c| c == '-' || c == '*' || c == '_')
}

fn heading_line(line: &str) -> Option<(u8, &str)> {
    let t = line.trim_end();
    if let Some(rest) = t.strip_prefix("### ") {
        return Some((3, rest.trim()));
    }
    if let Some(rest) = t.strip_prefix("## ") {
        return Some((2, rest.trim()));
    }
    if let Some(rest) = t.strip_prefix("# ") {
        return Some((1, rest.trim()));
    }
    None
}

fn is_list_item(line: &str) -> bool {
    let t = line.trim_start();
    if t.starts_with("- ") || t.starts_with("* ") || t.starts_with("+ ") {
        return true;
    }
    let mut chars = t.chars();
    let mut saw_digit = false;
    while let Some(c) = chars.next() {
        if c.is_ascii_digit() {
            saw_digit = true;
            continue;
        }
        return saw_digit && c == '.' && chars.next() == Some(' ');
    }
    false
}

/// Split a text run into paragraphs / list items (spacing in UI).
fn push_text_blocks(text: &str, out: &mut Vec<DocChunk>) {
    let mut para: Vec<&str> = Vec::new();
    let flush_para = |para: &mut Vec<&str>, out: &mut Vec<DocChunk>| {
        if para.is_empty() {
            return;
        }
        let body = para.join("\n");
        para.clear();
        if !body.trim().is_empty() {
            out.push(DocChunk::Text(body));
        }
    };
    for line in text.lines() {
        if line.trim().is_empty() {
            flush_para(&mut para, out);
            continue;
        }
        if is_list_item(line) {
            flush_para(&mut para, out);
            out.push(DocChunk::Text(line.to_string()));
            continue;
        }
        para.push(line);
    }
    flush_para(&mut para, out);
}

fn split_cells(line: &str) -> Vec<String> {
    let t = line.trim().trim_matches('|');
    t.split('|').map(|c| plain_inline(c.trim())).collect()
}

fn plain_inline(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(start) = rest.find('[') {
        out.push_str(&rest[..start]);
        rest = &rest[start + 1..];
        let Some(mid) = rest.find("](") else {
            out.push('[');
            continue;
        };
        let label = &rest[..mid];
        rest = &rest[mid + 2..];
        let Some(end) = rest.find(')') else {
            out.push('[');
            out.push_str(label);
            out.push_str("](");
            continue;
        };
        out.push_str(label);
        rest = &rest[end + 1..];
    }
    out.push_str(rest);
    out
}

fn pair_cells(cells: &[String]) -> (String, String) {
    let c0 = cells.first().cloned().unwrap_or_default();
    let c1 = if cells.len() <= 2 {
        cells.get(1).cloned().unwrap_or_default()
    } else {
        cells[1..].join(" · ")
    };
    (c0, c1)
}

/// Split markdown into text / headings / HR / pipe-table rows (for Slint).
pub fn chunks(md: &str) -> Vec<DocChunk> {
    let lines: Vec<&str> = md.lines().collect();
    let mut out = Vec::new();
    let mut buf: Vec<&str> = Vec::new();
    let mut i = 0;

    let flush = |buf: &mut Vec<&str>, out: &mut Vec<DocChunk>| {
        if buf.is_empty() {
            return;
        }
        let text = buf.join("\n");
        buf.clear();
        push_text_blocks(&text, out);
    };

    while i < lines.len() {
        let line = lines[i];
        let has_pipe = line.contains('|');
        let next_sep = i + 1 < lines.len() && is_table_sep(lines[i + 1]);
        if has_pipe && next_sep {
            flush(&mut buf, &mut out);
            let (h0, h1) = pair_cells(&split_cells(line));
            out.push(DocChunk::TableRow {
                header: true,
                col0: h0,
                col1: h1,
            });
            i += 2;
            while i < lines.len() && lines[i].contains('|') && !is_table_sep(lines[i]) {
                let (c0, c1) = pair_cells(&split_cells(lines[i]));
                out.push(DocChunk::TableRow {
                    header: false,
                    col0: c0,
                    col1: c1,
                });
                i += 1;
            }
            continue;
        }
        if is_rule(line) {
            flush(&mut buf, &mut out);
            out.push(DocChunk::Rule);
            i += 1;
            continue;
        }
        if let Some((level, text)) = heading_line(line) {
            flush(&mut buf, &mut out);
            out.push(DocChunk::Heading {
                level,
                text: text.to_string(),
            });
            i += 1;
            continue;
        }
        buf.push(line);
        i += 1;
    }
    flush(&mut buf, &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls_point_to_tos_pp_repo() {
        assert!(LegalDocument::Terms.url().starts_with("https://"));
        assert!(LegalDocument::Terms.url().ends_with("ToS.md"));
        assert!(LegalDocument::Privacy.url().ends_with("pp.md"));
    }

    #[test]
    fn decode_accepts_utf8_body() {
        assert_eq!(
            decode(200, b"# Terms\n\nHello").unwrap(),
            "# Terms\n\nHello"
        );
    }

    #[test]
    fn decode_rejects_non_200() {
        assert!(decode(404, b"# x").unwrap_err().contains("404"));
    }

    #[test]
    fn decode_rejects_empty() {
        assert!(decode(200, b"   \n").is_err());
    }

    #[test]
    fn decode_rejects_invalid_utf8() {
        assert!(decode(200, &[0xFF, 0xFE]).is_err());
    }

    #[test]
    fn cache_hit_skips_network() {
        let mut guard = cache();
        let map = guard.get_or_insert_with(HashMap::new);
        map.insert(LegalDocument::Terms, "# cached".into());
        drop(guard);
        assert_eq!(load(LegalDocument::Terms).unwrap(), "# cached");
        cache().as_mut().map(|m| m.remove(&LegalDocument::Terms));
    }

    #[test]
    fn chunks_headings_and_rules() {
        let parts = chunks("# Title\n\n---\n\nBody\n\n## Section");
        assert_eq!(
            parts[0],
            DocChunk::Heading {
                level: 1,
                text: "Title".into(),
            }
        );
        assert_eq!(parts[1], DocChunk::Rule);
        assert!(matches!(parts[2], DocChunk::Text(_)));
        assert_eq!(
            parts[3],
            DocChunk::Heading {
                level: 2,
                text: "Section".into(),
            }
        );
    }

    #[test]
    fn chunks_extracts_pipe_table() {
        let md = "Intro\n\n| A | B |\n|---|---|\n| 1 | 2 |\n\nOutro";
        let parts = chunks(md);
        assert!(matches!(parts[0], DocChunk::Text(_)));
        assert_eq!(
            parts[1],
            DocChunk::TableRow {
                header: true,
                col0: "A".into(),
                col1: "B".into(),
            }
        );
        assert_eq!(
            parts[2],
            DocChunk::TableRow {
                header: false,
                col0: "1".into(),
                col1: "2".into(),
            }
        );
        assert!(matches!(parts[3], DocChunk::Text(_)));
    }
}
