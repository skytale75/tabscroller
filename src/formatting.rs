use std::fs;
use std::path::{Path, PathBuf};

pub const DEFAULT_CHORD_COLOR: &str = "#89B4FA";
pub const DEFAULT_METRONOME_VOLUME: f32 = 1.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum FormatKind {
    Bold,
    Italic,
    Underline,
}

impl FormatKind {
    fn code(self) -> &'static str {
        match self {
            FormatKind::Bold => "B",
            FormatKind::Italic => "I",
            FormatKind::Underline => "U",
        }
    }

    fn from_code(s: &str) -> Option<Self> {
        match s {
            "B" => Some(FormatKind::Bold),
            "I" => Some(FormatKind::Italic),
            "U" => Some(FormatKind::Underline),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormatRange {
    pub kind: FormatKind,
    pub start: i32,
    pub end: i32,
}

/// Sorts ranges by kind and start offset, drops empty/invalid ranges, and merges overlapping or adjacent ranges.
pub fn normalize_ranges(mut ranges: Vec<FormatRange>) -> Vec<FormatRange> {
    ranges.retain(|r| r.start >= 0 && r.end > r.start);
    ranges.sort_by_key(|r| (r.kind, r.start, r.end));

    let mut merged: Vec<FormatRange> = Vec::with_capacity(ranges.len());
    for range in ranges {
        if let Some(last) = merged.last_mut() {
            if last.kind == range.kind && range.start <= last.end {
                if range.end > last.end {
                    last.end = range.end;
                }
                continue;
            }
        }
        merged.push(range);
    }
    merged
}

pub fn serialize_formatting(ranges: &[FormatRange]) -> String {
    let normalized = normalize_ranges(ranges.to_vec());
    if normalized.is_empty() {
        return String::new();
    }
    let mut out = String::from("# music_scroller formatting sidecar v1\n");
    for r in normalized {
        out.push_str(&format!("{} {} {}\n", r.kind.code(), r.start, r.end));
    }
    out
}

pub fn parse_formatting(content: &str) -> Vec<FormatRange> {
    let mut ranges = Vec::new();
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let mut parts = trimmed.split_whitespace();
        let Some(kind) = parts.next().and_then(FormatKind::from_code) else {
            continue;
        };
        let Some(start) = parts.next().and_then(|s| s.parse::<i32>().ok()) else {
            continue;
        };
        let Some(end) = parts.next().and_then(|s| s.parse::<i32>().ok()) else {
            continue;
        };
        if start >= 0 && end > start {
            ranges.push(FormatRange { kind, start, end });
        }
    }
    normalize_ranges(ranges)
}

/// Returns the sidecar formatting file path for a given song file (e.g. `song.txt` -> `song.txt.fmt`).
pub fn format_sidecar_path(song_path: &Path) -> PathBuf {
    let mut file_name = song_path
        .file_name()
        .map(|s| s.to_os_string())
        .unwrap_or_default();
    file_name.push(".fmt");
    match song_path.parent() {
        Some(parent) => parent.join(file_name),
        None => PathBuf::from(file_name),
    }
}

/// Saves formatting ranges to the song's sidecar file. Removes the sidecar file if there are no ranges.
pub fn save_formatting_sidecar(song_path: &Path, ranges: &[FormatRange]) -> std::io::Result<()> {
    let sidecar = format_sidecar_path(song_path);
    let serialized = serialize_formatting(ranges);
    if serialized.is_empty() {
        if sidecar.exists() {
            fs::remove_file(sidecar)?;
        }
        return Ok(());
    }
    fs::write(sidecar, serialized)
}

/// Loads formatting ranges from the song's sidecar file, returning an empty list if absent or unreadable.
pub fn load_formatting_sidecar(song_path: &Path) -> Vec<FormatRange> {
    let sidecar = format_sidecar_path(song_path);
    match fs::read_to_string(&sidecar) {
        Ok(content) => parse_formatting(&content),
        Err(_) => Vec::new(),
    }
}

pub fn default_config_path() -> PathBuf {
    if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME") {
        if !xdg.is_empty() {
            return PathBuf::from(xdg).join("music_scroller").join("config.txt");
        }
    }
    if let Some(home) = std::env::var_os("HOME") {
        if !home.is_empty() {
            return PathBuf::from(home)
                .join(".config")
                .join("music_scroller")
                .join("config.txt");
        }
    }
    PathBuf::from(".music_scroller_config")
}

pub fn is_valid_hex_color(s: &str) -> bool {
    let bytes = s.trim().as_bytes();
    if bytes.len() != 7 && bytes.len() != 4 {
        return false;
    }
    bytes[0] == b'#' && bytes[1..].iter().all(|b| b.is_ascii_hexdigit())
}

pub fn rgba_channels_to_hex(r: f32, g: f32, b: f32) -> String {
    let to_u8 = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    format!("#{:02X}{:02X}{:02X}", to_u8(r), to_u8(g), to_u8(b))
}

fn parse_config_value<'a>(content: &'a str, target_key: &str) -> Option<&'a str> {
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if let Some((key, value)) = trimmed.split_once('=') {
            if key.trim() == target_key {
                return Some(value.trim());
            }
        }
    }
    None
}

fn save_config_value(config_path: &Path, target_key: &str, value: &str) -> std::io::Result<()> {
    if let Some(parent) = config_path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }

    let mut lines: Vec<String> = Vec::new();
    let mut updated = false;
    if let Ok(existing) = fs::read_to_string(config_path) {
        for line in existing.lines() {
            if let Some((key, _)) = line.split_once('=') {
                if key.trim() == target_key {
                    lines.push(format!("{}={}", target_key, value));
                    updated = true;
                    continue;
                }
            }
            lines.push(line.to_string());
        }
    }
    if !updated {
        lines.push(format!("{}={}", target_key, value));
    }
    let mut out = lines.join("\n");
    out.push('\n');
    fs::write(config_path, out)
}

pub fn parse_chord_color(content: &str) -> Option<String> {
    let color = parse_config_value(content, "chord_color")?;
    is_valid_hex_color(color).then(|| color.to_ascii_uppercase())
}

pub fn load_chord_color(config_path: &Path) -> String {
    fs::read_to_string(config_path)
        .ok()
        .and_then(|content| parse_chord_color(&content))
        .unwrap_or_else(|| DEFAULT_CHORD_COLOR.to_string())
}

pub fn save_chord_color(config_path: &Path, hex_color: &str) -> std::io::Result<()> {
    if !is_valid_hex_color(hex_color) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("Invalid hex color: {}", hex_color),
        ));
    }
    save_config_value(config_path, "chord_color", &hex_color.to_ascii_uppercase())
}

pub fn parse_metronome_volume(content: &str) -> Option<f32> {
    let raw = parse_config_value(content, "metronome_volume")?;
    let val = raw.parse::<f32>().ok()?;
    val.is_finite().then(|| val.clamp(0.0, 1.0))
}

pub fn load_metronome_volume(config_path: &Path) -> f32 {
    fs::read_to_string(config_path)
        .ok()
        .and_then(|content| parse_metronome_volume(&content))
        .unwrap_or(DEFAULT_METRONOME_VOLUME)
}

pub fn save_metronome_volume(config_path: &Path, volume: f32) -> std::io::Result<()> {
    if !volume.is_finite() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("Invalid metronome volume: {}", volume),
        ));
    }
    let clamped = volume.clamp(0.0, 1.0);
    save_config_value(config_path, "metronome_volume", &format!("{:.2}", clamped))
}

pub fn load_metronome_offset(config_path: &Path) -> i32 {
    fs::read_to_string(config_path)
        .ok()
        .and_then(|content| parse_config_value(&content, "metronome_offset")?.parse::<i32>().ok())
        .map(|offset| offset.clamp(-5, 5))
        .unwrap_or(0)
}

pub fn save_metronome_offset(config_path: &Path, offset: i32) -> std::io::Result<()> {
    save_config_value(
        config_path,
        "metronome_offset",
        &offset.clamp(-5, 5).to_string(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_normalize_and_roundtrip_formatting() {
        let ranges = vec![
            FormatRange {
                kind: FormatKind::Bold,
                start: 10,
                end: 20,
            },
            FormatRange {
                kind: FormatKind::Bold,
                start: 15,
                end: 25,
            },
            FormatRange {
                kind: FormatKind::Bold,
                start: 25,
                end: 30,
            },
            FormatRange {
                kind: FormatKind::Italic,
                start: 5,
                end: 12,
            },
            FormatRange {
                kind: FormatKind::Underline,
                start: 7,
                end: 7,
            },
            FormatRange {
                kind: FormatKind::Underline,
                start: 1,
                end: 4,
            },
        ];

        let serialized = serialize_formatting(&ranges);
        let parsed = parse_formatting(&serialized);
        assert_eq!(
            parsed,
            vec![
                FormatRange {
                    kind: FormatKind::Bold,
                    start: 10,
                    end: 30
                },
                FormatRange {
                    kind: FormatKind::Italic,
                    start: 5,
                    end: 12
                },
                FormatRange {
                    kind: FormatKind::Underline,
                    start: 1,
                    end: 4
                },
            ]
        );
    }

    #[test]
    fn test_format_sidecar_path() {
        assert_eq!(
            format_sidecar_path(Path::new("/tmp/songs/Believe.txt")),
            PathBuf::from("/tmp/songs/Believe.txt.fmt")
        );
        assert_eq!(
            format_sidecar_path(Path::new("play.txt")),
            PathBuf::from("play.txt.fmt")
        );
    }

    #[test]
    fn test_sidecar_save_load_and_cleanup() {
        let dir = std::env::temp_dir().join("music_scroller_fmt_test");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let song = dir.join("song.txt");
        let sidecar = format_sidecar_path(&song);

        let ranges = vec![FormatRange {
            kind: FormatKind::Bold,
            start: 0,
            end: 5,
        }];
        save_formatting_sidecar(&song, &ranges).unwrap();
        assert!(sidecar.exists());
        assert_eq!(load_formatting_sidecar(&song), ranges);

        // Saving empty ranges removes sidecar
        save_formatting_sidecar(&song, &[]).unwrap();
        assert!(!sidecar.exists());
        assert!(load_formatting_sidecar(&song).is_empty());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_chord_color_persistence() {
        let dir = std::env::temp_dir().join("music_scroller_cfg_test");
        let _ = fs::remove_dir_all(&dir);
        let cfg = dir.join("config.txt");

        assert_eq!(load_chord_color(&cfg), DEFAULT_CHORD_COLOR);
        save_chord_color(&cfg, "#f5c2e7").unwrap();
        assert_eq!(load_chord_color(&cfg), "#F5C2E7");

        // Preserve unrelated lines when updating chord_color
        fs::write(&cfg, "other=123\nchord_color=#112233\n").unwrap();
        save_chord_color(&cfg, "#aabbcc").unwrap();
        let contents = fs::read_to_string(&cfg).unwrap();
        assert!(contents.contains("other=123"));
        assert!(contents.contains("chord_color=#AABBCC"));

        assert_eq!(rgba_channels_to_hex(1.0, 0.5, 0.0), "#FF8000");
        assert!(is_valid_hex_color("#89B4FA"));
        assert!(is_valid_hex_color("#abc"));
        assert!(!is_valid_hex_color("blue"));
        assert!(!is_valid_hex_color("#12345"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_metronome_volume_persistence() {
        let dir = std::env::temp_dir().join("music_scroller_vol_cfg_test");
        let _ = fs::remove_dir_all(&dir);
        let cfg = dir.join("config.txt");

        assert_eq!(load_metronome_volume(&cfg), DEFAULT_METRONOME_VOLUME);
        save_metronome_volume(&cfg, 0.42).unwrap();
        assert!((load_metronome_volume(&cfg) - 0.42).abs() < 1e-6);

        // Clamp values outside 0.0..=1.0
        save_metronome_volume(&cfg, 1.5).unwrap();
        assert_eq!(load_metronome_volume(&cfg), 1.0);
        save_metronome_volume(&cfg, -0.3).unwrap();
        assert_eq!(load_metronome_volume(&cfg), 0.0);

        // Reject non-finite values
        assert!(save_metronome_volume(&cfg, f32::NAN).is_err());
        assert!(save_metronome_volume(&cfg, f32::INFINITY).is_err());

        // Invalid stored value falls back to default; out-of-range stored value clamps
        assert_eq!(parse_metronome_volume("metronome_volume=abc"), None);
        assert_eq!(parse_metronome_volume("metronome_volume=NaN"), None);
        assert_eq!(parse_metronome_volume("metronome_volume=2.0"), Some(1.0));
        assert_eq!(parse_metronome_volume("metronome_volume=-1.0"), Some(0.0));

        // Preserve unrelated settings like chord_color
        fs::write(&cfg, "chord_color=#112233\nmetronome_volume=0.80\n").unwrap();
        save_metronome_volume(&cfg, 0.55).unwrap();
        let contents = fs::read_to_string(&cfg).unwrap();
        assert!(contents.contains("chord_color=#112233"));
        assert!(contents.contains("metronome_volume=0.55"));

        let _ = fs::remove_dir_all(&dir);
    }
}
