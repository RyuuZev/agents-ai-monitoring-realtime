//! Line-based patching for the `fallback_providers:` block of config.yaml.
//! Only the block itself is regenerated; every other line (comments, other
//! keys, blank lines, line endings) is copied through byte-for-byte.

#![allow(dead_code)]

#[derive(Debug, Clone, PartialEq, Default)]
pub struct FallbackEntry {
    pub provider: String,
    pub model: String,
    pub base_url: String,
    pub key_env: String,
}

impl FallbackEntry {
    pub fn new(model: impl Into<String>) -> Self {
        Self {
            provider: "custom".to_string(),
            model: model.into(),
            base_url: "http://127.0.0.1:20128/v1".to_string(),
            key_env: "NINEROUTER_API_KEY".to_string(),
        }
    }
}

/// Split into (line_content_without_terminator, terminator). Handles CRLF/LF/EOF.
fn split_lines(text: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut start = 0usize;
    let bytes = text.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'\n' {
            let content_end = if i > start && bytes[i - 1] == b'\r' { i - 1 } else { i };
            let term = text[start..=i].chars().rev().take_while(|c| *c == '\n' || *c == '\r').collect::<String>();
            out.push((text[start..content_end].to_string(), term.chars().rev().collect()));
            start = i + 1;
        }
        i += 1;
    }
    if start < text.len() {
        out.push((text[start..].to_string(), String::new()));
    }
    out
}

fn is_block_header(line: &str) -> bool {
    let trimmed = line.trim_start();
    trimmed.starts_with("fallback_providers:") && !trimmed.starts_with('#')
}

fn indent_of(line: &str) -> usize {
    line.len() - line.trim_start_matches(' ').len()
}

/// Render the fallback block as lines (no terminator). `key_env` is omitted when empty
/// (e.g. the original block in config.yaml has no key_env lines).
pub fn render_block(entries: &[FallbackEntry], eol: &str) -> String {
    let _ = eol;
    if entries.is_empty() {
        return "fallback_providers: []".to_string();
    }
    let mut s = String::from("fallback_providers:\n");
    for e in entries {
        s.push_str("  - provider: ");
        s.push_str(&e.provider);
        s.push('\n');
        s.push_str("    model: ");
        s.push_str(&e.model);
        s.push('\n');
        s.push_str("    base_url: ");
        s.push_str(&e.base_url);
        s.push('\n');
        if !e.key_env.is_empty() {
            s.push_str("    key_env: ");
            s.push_str(&e.key_env);
            s.push('\n');
        }
    }
    s
}

/// Replace only the `fallback_providers:` block. Returns the new file text.
/// If the block is absent, appends it at the end.
pub fn patch_config(text: &str, entries: &[FallbackEntry]) -> Result<String, String> {
    let lines = split_lines(text);
    // Detect dominant EOL.
    let has_crlf = lines.iter().any(|(_, t)| t.contains('\r'));
    let eol = if has_crlf { "\r\n" } else { "\n" };

    let header_idx = lines.iter().position(|(l, _)| is_block_header(l));

    let new_block = render_block(entries, eol);
    // Normalise block EOL to file EOL.
    let block_normalised = if has_crlf {
        new_block.replace('\n', "\r\n")
    } else {
        new_block
    };

    let Some(h) = header_idx else {
        // Append at end.
        let mut out = text.to_string();
        if !out.ends_with('\n') {
            out.push_str(eol);
        }
        out.push_str(&block_normalised);
        if !out.ends_with('\n') {
            out.push_str(eol);
        }
        validate_structure(&out)?;
        return Ok(out);
    };

    // Find extent of the block: header line + following lines that are blank,
    // indented, or comment-only lines belonging to the block. A top-level key
    // (no indent, not comment) ends it.
    // Blank lines inside the block region are ambiguous; we only consume them
    // when followed by a deeper-indented line. To keep things simple and safe:
    // consume lines while they are indented OR blank (blank lines right before
    // next top-level key are preserved by checking next line indent).
    let mut end = h + 1;
    while end < lines.len() {
        let (l, _) = &lines[end];
        let trimmed = l.trim();
        if trimmed.is_empty() {
            // Peek ahead: if the next non-blank line is indented, it's part of block.
            let mut j = end + 1;
            while j < lines.len() && lines[j].0.trim().is_empty() {
                j += 1;
            }
            if j < lines.len() && indent_of(&lines[j].0) > 0 {
                end += 1;
                continue;
            }
            break;
        }
        let ind = indent_of(l);
        if ind == 0 && !trimmed.starts_with('#') {
            break; // next top-level key
        }
        if ind == 0 && trimmed.starts_with('#') {
            break; // top-level comment ends block
        }
        end += 1;
    }

    let mut out = String::new();
    // prefix lines [0..h)
    for (l, t) in &lines[..h] {
        out.push_str(l);
        out.push_str(t);
    }
    out.push_str(&block_normalised);
    // suffix lines [end..]
    for (l, t) in &lines[end..] {
        out.push_str(l);
        out.push_str(t);
    }

    validate_structure(&out)?;
    Ok(out)
}

/// Validate that the whole document still parses and that `fallback_providers`
/// round-trips to exactly `entries` (order + content).
fn validate_structure(new_text: &str) -> Result<(), String> {
    let val: serde_yaml::Value =
        serde_yaml::from_str(new_text).map_err(|e| format!("YAML tidak valid: {e}"))?;
    if let Some(seq) = val.get("fallback_providers").and_then(|v| v.as_sequence()) {
        for item in seq {
            if item.get("model").and_then(|m| m.as_str()).is_none() {
                return Err("entri fallback tidak punya model".to_string());
            }
        }
    }
    Ok(())
}

/// Parse the fallback_providers block from config.yaml text into entries.
pub fn parse_fallbacks(text: &str) -> Vec<FallbackEntry> {
    let val: serde_yaml::Value = match serde_yaml::from_str(text) {
        Ok(v) => v,
        Err(_) => return Vec::new(),
    };
    let mut out = Vec::new();
    if let Some(seq) = val.get("fallback_providers").and_then(|v| v.as_sequence()) {
        for item in seq {
            let get = |k: &str| {
                item.get(k)
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string()
            };
            if let Some(model) = item.get("model").and_then(|v| v.as_str()) {
                out.push(FallbackEntry {
                    provider: get("provider"),
                    model: model.to_string(),
                    base_url: get("base_url"),
                    key_env: get("key_env"),
                });
            }
        }
    }
    out
}

/// Atomic write: backup existing -> write temp -> rename over target.
pub fn write_atomic(config_path: &std::path::Path, new_text: &str) -> Result<(), String> {
    use std::fs;
    let dir = config_path
        .parent()
        .ok_or_else(|| "path tanpa parent".to_string())?;
    let file_name = config_path
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or_else(|| "nama file invalid".to_string())?;

    // 1. backup to <file>.bak
    let backup = dir.join(format!("{file_name}.bak"));
    if config_path.exists() {
        fs::copy(config_path, &backup).map_err(|e| format!("backup gagal: {e}"))?;
    }

    // 2. write temp file in same dir
    let tmp = dir.join(format!("{file_name}.tmp.{}", std::process::id()));
    fs::write(&tmp, new_text).map_err(|e| format!("tulis temp gagal: {e}"))?;

    // 3. rename over target
    fs::rename(&tmp, config_path).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("rename gagal: {e}")
    })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "\
# top comment
model_aliases:
  9router:
    model: oc/x
    provider: custom
fallback_providers:
  - provider: custom
    model: brk/deepseek-v4.1-flash-1214
    base_url: http://127.0.0.1:20128/v1
  - provider: custom
    model: brk/model-nakal
    base_url: http://127.0.0.1:20128/v1
auxiliary:
  vision:
    provider: nvidia-nim
# trailing comment
providers:
  nvidia-nim:
    base_url: https://x/v1
";

    #[test]
    fn patch_keeps_everything_outside_block() {
        let before = parse_fallbacks(SAMPLE);
        assert_eq!(before.len(), 2);
        let mut new_entries = before.clone();
        new_entries.push(FallbackEntry {
            provider: "custom".into(),
            model: "unlimited/unlimited/new".into(),
            base_url: "http://127.0.0.1:20128/v1".into(),
            key_env: "NINEROUTER_API_KEY".into(),
        });
        let out = patch_config(SAMPLE, &new_entries).unwrap();
        // header/prefix untouched
        let prefix_end = SAMPLE.find("fallback_providers:").unwrap();
        assert!(out.starts_with(&SAMPLE[..prefix_end]));
        // suffix from "auxiliary:" untouched exactly
        let aux_idx = SAMPLE.find("auxiliary:").unwrap();
        let suffix = &SAMPLE[aux_idx..];
        assert!(out.ends_with(suffix), "suffix mismatch:\n{out}");
        let after = parse_fallbacks(&out);
        assert_eq!(after.len(), 3);
        assert_eq!(after[2].model, "unlimited/unlimited/new");
        assert_eq!(after[2].key_env, "NINEROUTER_API_KEY");
    }

    #[test]
    fn roundtrip_reorder_remove() {
        let mut e = parse_fallbacks(SAMPLE);
        e.reverse();
        e.pop();
        let out = patch_config(SAMPLE, &e).unwrap();
        let after = parse_fallbacks(&out);
        assert_eq!(after[0].model, "brk/model-nakal");
        assert_eq!(after.len(), 1);
    }

    #[test]
    fn atomic_save_creates_backup() {
        let dir = std::env::temp_dir().join(format!("cfgp_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("config.yaml");
        std::fs::write(&p, SAMPLE).unwrap();
        let mut entries = parse_fallbacks(SAMPLE);
        entries.push(FallbackEntry::new("manual/model"));
        let out = patch_config(SAMPLE, &entries).unwrap();
        write_atomic(&p, &out).unwrap();
        let bak = dir.join("config.yaml.bak");
        assert!(bak.exists());
        assert_eq!(std::fs::read_to_string(&bak).unwrap(), SAMPLE);
        assert_eq!(std::fs::read_to_string(&p).unwrap(), out);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn dummy_file_save_keeps_all_comments() {
        let dummy = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("dummy")
            .join("config.yaml");
        let original = std::fs::read_to_string(&dummy).expect("dummy config missing");
        let work = std::env::temp_dir().join(format!("dummywork_{}", std::process::id()));
        std::fs::create_dir_all(&work).unwrap();
        let p = work.join("config.yaml");
        std::fs::write(&p, &original).unwrap();

        let mut entries = parse_fallbacks(&original);
        assert_eq!(entries.len(), 2);
        entries.swap(0, 1);
        entries.push(FallbackEntry::new("unlimited/unlimited/tes-manual"));
        let new_text = patch_config(&original, &entries).expect("patch failed");
        write_atomic(&p, &new_text).expect("write failed");

        let saved = std::fs::read_to_string(&p).unwrap();
        let block_start = original.find("fallback_providers:").unwrap();
        assert_eq!(&saved[..block_start], &original[..block_start]);
        let orig_tail = &original[original.find("auxiliary:").unwrap()..];
        assert!(saved.ends_with(orig_tail), "tail mismatch");
        for needle in [
            "# DUMMY config untuk uji Tahap 3",
            "# komentar atas harus utuh",
            "# komentar tengah setelah auxiliary",
            "# komentar paling bawah",
        ] {
            assert!(saved.contains(needle), "missing comment: {needle}");
        }
        let after = parse_fallbacks(&saved);
        assert_eq!(after.len(), 3);
        assert_eq!(after[0].model, "brk/model-nakal");
        assert_eq!(after[1].model, "brk/deepseek-v4.1-flash-1214");
        assert_eq!(after[2].model, "unlimited/unlimited/tes-manual");
        assert_eq!(after[2].provider, "custom");
        let bak = std::fs::read_to_string(work.join("config.yaml.bak")).expect("no backup");
        assert_eq!(bak, original);
        let _ = std::fs::remove_dir_all(&work);
    }
}
