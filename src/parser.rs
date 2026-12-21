use regex::Regex;
use std::sync::OnceLock;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScrollEvent {
    pub time_seconds: i32,
    pub line_index: usize, // 0-based line index in the buffer
}

#[derive(Debug, Default, Clone)]
pub struct ParsedSong {
    pub bpm: Option<u32>,
    pub track: Option<String>,
    pub cc: Option<String>,
    pub total_time_seconds: Option<i32>,
    pub scroll_events: Vec<ScrollEvent>,
}

/// Converts a time string 'M:SS' or 'SS' to seconds.
pub fn parse_time_to_seconds(time_str: &str) -> i32 {
    let s = time_str.trim();
    if s.is_empty() {
        return 0;
    }
    let parts: Vec<&str> = s.split(':').collect();
    match parts.len() {
        1 => parts[0].parse::<i32>().unwrap_or(0),
        2 => {
            let mins = parts[0].parse::<i32>().unwrap_or(0);
            let secs = parts[1].parse::<i32>().unwrap_or(0);
            mins * 60 + secs
        }
        _ => 0,
    }
}

/// Converts seconds to a 'M:SS' formatted string.
pub fn format_seconds_to_time(seconds: i32) -> String {
    let s = seconds.max(0);
    let mins = s / 60;
    let secs = s % 60;
    format!("{}:{:02}", mins, secs)
}

/// Parses metadata and scroll markers from text content.
pub fn parse_song_content(content: &str) -> ParsedSong {
    let bpm_re = Regex::new(r"BPM:\s*(\d+)").unwrap();
    let track_re = Regex::new(r"TRACK:\s*(.+)").unwrap();
    let cc_re = Regex::new(r"(?m)^CC(?::\s*|\s+)(.+)").unwrap();
    let time_re = Regex::new(r"TIME:\s*(.+)").unwrap();
    let marker_re = Regex::new(r"#:\s*(.*)").unwrap();

    let bpm = bpm_re
        .captures(content)
        .and_then(|c| c.get(1))
        .and_then(|m| m.as_str().trim().parse::<u32>().ok());

    let track = track_re
        .captures(content)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().trim().to_string());

    let cc = cc_re
        .captures(content)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().trim().to_string())
        .filter(|s| !s.is_empty());

    let total_time_seconds = time_re
        .captures(content)
        .and_then(|c| c.get(1))
        .map(|m| parse_time_to_seconds(m.as_str().trim()));

    let mut scroll_events = Vec::new();
    for (line_idx, line) in content.lines().enumerate() {
        if let Some(caps) = marker_re.captures(line) {
            if let Some(m) = caps.get(1) {
                let time_str = m.as_str().trim();
                if time_str.eq_ignore_ascii_case("f") {
                    continue;
                }
                let time_sec = parse_time_to_seconds(time_str);
                if time_sec >= 0 {
                    scroll_events.push(ScrollEvent {
                        time_seconds: time_sec,
                        line_index: line_idx,
                    });
                }
            }
        }
    }
    scroll_events.sort_by_key(|e| e.time_seconds);

    ParsedSong {
        bpm,
        track,
        cc,
        total_time_seconds,
        scroll_events,
    }
}

fn chord_token_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"^[A-G][#b♯♭]?(?:(?:maj|min|MAJ|MIN|Maj|Min|dim|aug|sus|add|dom|DOM|m|M|[°ø+Δ])?\d{0,2}(?:sus[24]?|add\d{1,2}|maj\d{0,2}|min\d{0,2}|dim\d{0,2}|aug\d{0,2}|[#b♯♭]\d{1,2}|no\d)*)*(?:/(?:[A-G][#b♯♭]?|\d))?$",
        )
        .unwrap()
    })
}

fn tab_line_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^[A-Ga-g][#b]?\|").unwrap())
}

fn repeat_token_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^[xX]\d+$").unwrap())
}

fn is_chord_separator_token(token: &str) -> bool {
    if matches!(token, "N.C." | "NC" | "n.c." | "nc") {
        return true;
    }
    if repeat_token_regex().is_match(token) {
        return true;
    }
    !token.is_empty()
        && token
            .chars()
            .all(|c| matches!(c, '|' | ':' | '-' | '–' | '—' | '/' | '\\' | '~' | '.' | '*' | '>'))
}

fn is_chord_token(raw_token: &str) -> bool {
    let trimmed = raw_token
        .trim_matches(|c| matches!(c, '(' | ')' | ','))
        .trim_end_matches(|c| matches!(c, '~' | '*' | '.' | '\\' | '/'));
    if trimmed.is_empty() {
        return false;
    }
    chord_token_regex().is_match(trimmed)
}

/// Returns `true` if a single line (without trailing newline) is dedicated to chords.
pub fn is_chord_line(line: &str) -> bool {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return false;
    }

    // Ignore metadata, section headers, and tablature lines
    let upper = trimmed.to_ascii_uppercase();
    if trimmed.starts_with('[')
        || trimmed.starts_with("#:")
        || upper.starts_with("BPM:")
        || upper.starts_with("TIME:")
        || upper.starts_with("TRACK:")
        || upper.starts_with("CC:")
        || upper.starts_with("CC ")
        || upper.starts_with("CAPO")
        || upper.starts_with("TUNING:")
        || upper.starts_with("PAGE ")
        || tab_line_regex().is_match(trimmed)
    {
        return false;
    }

    let mut has_chord = false;
    for token in trimmed.split_whitespace() {
        let unwrapped = token.trim_matches(|c| matches!(c, '(' | ')' | ','));
        if unwrapped.is_empty() || is_chord_separator_token(unwrapped) {
            continue;
        }
        if is_chord_token(token) {
            has_chord = true;
        } else {
            return false;
        }
    }
    has_chord
}

/// Finds `(start_byte, end_byte)` ranges for all lines dedicated to chords,
/// preserving exact byte offsets for both LF and CRLF line endings.
pub fn find_chord_line_byte_ranges(text: &str) -> Vec<(usize, usize)> {
    let mut ranges = Vec::new();
    let bytes = text.as_bytes();
    let mut line_start = 0;

    for (i, &b) in bytes.iter().enumerate() {
        if b == b'\n' {
            let line_end = if i > line_start && bytes[i - 1] == b'\r' {
                i - 1
            } else {
                i
            };
            if is_chord_line(&text[line_start..line_end]) {
                ranges.push((line_start, line_end));
            }
            line_start = i + 1;
        }
    }

    if line_start < text.len() {
        let line_end = if text.ends_with('\r') {
            text.len() - 1
        } else {
            text.len()
        };
        if is_chord_line(&text[line_start..line_end]) {
            ranges.push((line_start, line_end));
        }
    }

    ranges
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_time_parsing() {
        assert_eq!(parse_time_to_seconds("0:00"), 0);
        assert_eq!(parse_time_to_seconds("0:11"), 11);
        assert_eq!(parse_time_to_seconds("3:49"), 229);
        assert_eq!(parse_time_to_seconds("600"), 600);
        assert_eq!(parse_time_to_seconds(""), 0);
        assert_eq!(parse_time_to_seconds("invalid"), 0);
    }

    #[test]
    fn test_time_formatting() {
        assert_eq!(format_seconds_to_time(0), "0:00");
        assert_eq!(format_seconds_to_time(11), "0:11");
        assert_eq!(format_seconds_to_time(229), "3:49");
        assert_eq!(format_seconds_to_time(600), "10:00");
    }

    #[test]
    fn test_song_parsing() {
        let content = "BPM: 76\nTIME: 3:49\nTRACK: Free.mp3\nCC: free.png\n#: 0:00\n[Intro]\n#: 0:11\n#: f\n";
        let parsed = parse_song_content(content);
        assert_eq!(parsed.bpm, Some(76));
        assert_eq!(parsed.total_time_seconds, Some(229));
        assert_eq!(parsed.track, Some("Free.mp3".to_string()));
        assert_eq!(parsed.cc, Some("free.png".to_string()));
        assert_eq!(parsed.scroll_events.len(), 2);
        assert_eq!(parsed.scroll_events[0].time_seconds, 0);
        assert_eq!(parsed.scroll_events[0].line_index, 4);
        assert_eq!(parsed.scroll_events[1].time_seconds, 11);
        assert_eq!(parsed.scroll_events[1].line_index, 6);
    }

    #[test]
    fn test_cc_parsing_variants() {
        let with_space = "CC Believe_b&d.png\n";
        assert_eq!(
            parse_song_content(with_space).cc,
            Some("Believe_b&d.png".to_string())
        );

        let with_crlf = "BPM: 64\r\nCC: christmasisland.jpg\r\n";
        assert_eq!(
            parse_song_content(with_crlf).cc,
            Some("christmasisland.jpg".to_string())
        );

        let empty_cc = "CC:   \n";
        assert_eq!(parse_song_content(empty_cc).cc, None);

        let non_matching = "CCCP: something.jpg\n   CC: indented.jpg\n";
        assert_eq!(parse_song_content(non_matching).cc, None);
    }

    #[test]
    fn test_is_chord_line_matches_real_songs() {
        let chord_lines = [
            "G",
            " D/F#",
            " Em",
            " G                     G7",
            " C                          D                      G",
            "       Am                   Em7",
            "C    Fmaj7",
            "(C) (Dm) (Em) (Fmaj7)",
            "C    Dm Em    Fmaj7",
            "D           B7              E7                    A /",
            "A                                                      D  A \\",
            "D           D/C#  D/B      A",
            "FM7   Bb   FM7   Bb   A",
            "F#m                       Bm    F#m                           Bm",
            "| G | C | D | G | x2",
            "C  G/B  Am  F  N.C.",
            "Asus2  Dsus4  Cadd9  Bdim7  Caug",
        ];
        for line in chord_lines {
            assert!(is_chord_line(line), "Expected chord line: {:?}", line);
        }

        let non_chord_lines = [
            "",
            "   ",
            "[Intro]",
            "[Chorus]",
            "#: 0:00",
            "BPM: 76",
            "TIME: 3:49",
            "TRACK: Free.mp3",
            "CC: believe.jpg",
            "Capo 2",
            "Tuning: E A D G B E",
            "Page 1/3",
            "e|-----0-----|",
            "E|------------------------------------------------|",
            "                   D D U D",
            "   >     >     >    >     >     >    >     >     >",
            "-----------------------------------------------------------------------------",
            "************************************",
            "Old man Wrigley lived in that white house,",
            "And ever be",
            "Am I wrong",
            "A sunny day",
            "No, we don't have a lot of money  x7",
        ];
        for line in non_chord_lines {
            assert!(!is_chord_line(line), "Expected non-chord line: {:?}", line);
        }
    }

    #[test]
    fn test_find_chord_line_byte_ranges_crlf_and_lf() {
        let text = "BPM: 64\r\nG    D\r\nHello world\nC   Fmaj7";
        let ranges = find_chord_line_byte_ranges(text);
        let extracted: Vec<&str> = ranges.iter().map(|&(s, e)| &text[s..e]).collect();
        assert_eq!(extracted, vec!["G    D", "C   Fmaj7"]);
    }
}
