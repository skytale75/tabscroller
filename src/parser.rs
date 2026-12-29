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
    pub end_line_index: Option<usize>,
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

/// Strictly parses a 'M:SS' or 'SS' time string into non-negative seconds.
pub fn parse_strict_time_to_seconds(time_str: &str) -> Option<i32> {
    let s = time_str.trim();
    if s.is_empty() {
        return None;
    }
    match s.split_once(':') {
        None => {
            if !s.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            s.parse::<i32>().ok()
        }
        Some((mins_str, secs_str)) => {
            if secs_str.contains(':')
                || mins_str.is_empty()
                || secs_str.is_empty()
                || !mins_str.bytes().all(|b| b.is_ascii_digit())
                || !secs_str.bytes().all(|b| b.is_ascii_digit())
            {
                return None;
            }
            let mins = mins_str.parse::<i32>().ok()?;
            let secs = secs_str.parse::<i32>().ok()?;
            if secs >= 60 {
                return None;
            }
            mins.checked_mul(60)?.checked_add(secs)
        }
    }
}

/// Validates loop start/end text inputs and returns `(start_seconds, end_seconds)`.
/// An empty start defaults to `0`. If `max_seconds` is positive, `end` is clamped to it.
pub fn parse_loop_bounds(
    start_str: &str,
    end_str: &str,
    max_seconds: Option<i32>,
) -> Result<(i32, i32), &'static str> {
    let start = if start_str.trim().is_empty() {
        0
    } else {
        parse_strict_time_to_seconds(start_str)
            .ok_or("Invalid loop start time (use M:SS or SS)")?
    };
    let mut end = parse_strict_time_to_seconds(end_str)
        .ok_or("Invalid loop end time (use M:SS or SS)")?;
    if let Some(max) = max_seconds.filter(|&m| m > 0) {
        if start >= max {
            return Err("Loop start time must be before song end");
        }
        if end > max {
            end = max;
        }
    }
    if end <= start {
        return Err("Loop end time must be after start time");
    }
    Ok((start, end))
}

/// Parses metadata and scroll markers from text content.
pub fn parse_song_content(content: &str) -> ParsedSong {
    let bpm_re = Regex::new(r"(?m)^BPM:[ \t]*(\d+)").unwrap();
    let track_re = Regex::new(r"(?m)^TRACK:[ \t]*([^\r\n]+)").unwrap();
    let cc_re = Regex::new(r"(?m)^CC(?::[ \t]*|[ \t]+)([^\r\n]+)").unwrap();
    let time_re = Regex::new(r"(?m)^TIME:[ \t]*(\d+(?::\d{1,2})?)[ \t]*\r?$").unwrap();
    let marker_re = Regex::new(r"(?m)^[ \t]*#:[ \t]*(\d+(?::\d{1,2})?|[fF])[ \t]*\r?$").unwrap();
    let bracket_marker_re =
        Regex::new(r"^[ \t]*\[(?:[^\r\n\]]*[ \t]+)?(\d+:\d{2})[ \t]*\]").unwrap();
    let end_marker_re =
        Regex::new(r"(?i)^[ \t]*\[[ \t]*end[ \t]*\][ \t]*\r?$").unwrap();

    let bpm = bpm_re
        .captures(content)
        .and_then(|c| c.get(1))
        .and_then(|m| m.as_str().trim().parse::<u32>().ok());

    let track = track_re
        .captures(content)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().trim().to_string())
        .filter(|s| !s.is_empty());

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
    let mut end_line_index = None;
    for (line_idx, line) in content.lines().enumerate() {
        if end_marker_re.is_match(line) {
            if end_line_index.is_none() {
                end_line_index = Some(line_idx);
            }
            continue;
        }
        if let Some(caps) = bracket_marker_re.captures(line) {
            if let Some(m) = caps.get(1) {
                if let Some(time_sec) = parse_strict_time_to_seconds(m.as_str().trim()) {
                    scroll_events.push(ScrollEvent {
                        time_seconds: time_sec,
                        line_index: line_idx,
                    });
                }
            }
        } else if let Some(caps) = marker_re.captures(line) {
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
        end_line_index,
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

fn clean_chord_token(raw_token: &str) -> &str {
    raw_token
        .trim_matches(|c| matches!(c, '(' | ')' | ','))
        .trim_end_matches(|c| matches!(c, '~' | '*' | '.' | '\\' | '/'))
}

fn is_chord_token(raw_token: &str) -> bool {
    let trimmed = clean_chord_token(raw_token);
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

/// Extracts unique chord symbols from all chord-only lines in the order they first appear.
pub fn extract_unique_chords(text: &str) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    let mut chords = Vec::new();

    for (start, end) in find_chord_line_byte_ranges(text) {
        let line = &text[start..end];
        for raw_token in line.split_whitespace() {
            let unwrapped = raw_token.trim_matches(|c| matches!(c, '(' | ')' | ','));
            if unwrapped.is_empty() || is_chord_separator_token(unwrapped) {
                continue;
            }
            let chord = clean_chord_token(raw_token);
            if !chord.is_empty() && chord_token_regex().is_match(chord) {
                if seen.insert(chord.to_string()) {
                    chords.push(chord.to_string());
                }
            }
        }
    }

    chords
}

/// Returns the chord symbol at character column `char_col` inside `line`,
/// or `None` if `line` is not a chord line or `char_col` is not over a chord token.
pub fn chord_at_line_column(line: &str, char_col: usize) -> Option<String> {
    let clean_line = line.trim_end_matches(['\r', '\n']);
    if !is_chord_line(clean_line) {
        return None;
    }

    let mut col = 0usize;
    let mut chars = clean_line.char_indices().peekable();
    while let Some(&(start_byte, ch)) = chars.peek() {
        if ch.is_whitespace() {
            chars.next();
            col += 1;
            continue;
        }
        let token_start_col = col;
        let mut end_byte = start_byte + ch.len_utf8();
        chars.next();
        col += 1;
        while let Some(&(b, c)) = chars.peek() {
            if c.is_whitespace() {
                break;
            }
            end_byte = b + c.len_utf8();
            chars.next();
            col += 1;
        }
        let token_end_col = col; // exclusive

        if char_col >= token_start_col && char_col < token_end_col {
            let raw_token = &clean_line[start_byte..end_byte];
            let unwrapped = raw_token.trim_matches(|c| matches!(c, '(' | ')' | ','));
            if unwrapped.is_empty() || is_chord_separator_token(unwrapped) {
                return None;
            }
            let chord = clean_chord_token(raw_token);
            if !chord.is_empty() && chord_token_regex().is_match(chord) {
                return Some(chord.to_string());
            }
            return None;
        }
    }

    None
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
    fn test_parse_strict_time_to_seconds() {
        assert_eq!(parse_strict_time_to_seconds("0"), Some(0));
        assert_eq!(parse_strict_time_to_seconds("45"), Some(45));
        assert_eq!(parse_strict_time_to_seconds("1:05"), Some(65));
        assert_eq!(parse_strict_time_to_seconds(" 2:30 "), Some(150));
        assert_eq!(parse_strict_time_to_seconds(""), None);
        assert_eq!(parse_strict_time_to_seconds("abc"), None);
        assert_eq!(parse_strict_time_to_seconds("-5"), None);
        assert_eq!(parse_strict_time_to_seconds("1:60"), None);
        assert_eq!(parse_strict_time_to_seconds("1:2:3"), None);
        assert_eq!(parse_strict_time_to_seconds(":30"), None);
        assert_eq!(parse_strict_time_to_seconds("1:"), None);
    }

    #[test]
    fn test_parse_loop_bounds() {
        assert_eq!(parse_loop_bounds("", "0:30", Some(180)), Ok((0, 30)));
        assert_eq!(parse_loop_bounds("0:15", "1:00", Some(180)), Ok((15, 60)));
        assert_eq!(parse_loop_bounds("2:00", "5:00", Some(180)), Ok((120, 180)));
        assert!(parse_loop_bounds("1:00", "0:30", Some(180)).is_err());
        assert!(parse_loop_bounds("0:30", "0:30", Some(180)).is_err());
        assert!(parse_loop_bounds("3:00", "3:10", Some(180)).is_err());
        assert!(parse_loop_bounds("0:10", "", Some(180)).is_err());
        assert!(parse_loop_bounds("bad", "0:30", Some(180)).is_err());
        assert!(parse_loop_bounds("0:10", "bad", Some(180)).is_err());
    }

    #[test]
    fn test_end_marker_parsing() {
        let content = "[Intro 0:00]\nD G\n[Outro 1:00]\nD\n[end]\nSome trailing notes\n[END]\n";
        let parsed = parse_song_content(content);
        assert_eq!(parsed.end_line_index, Some(4));

        let with_ws = "[Intro 0:00]\nD\n  [ End ]  \nNotes\n";
        assert_eq!(parse_song_content(with_ws).end_line_index, Some(2));

        let without_end = "[Intro 0:00]\n[The End]\n[Ending]\n";
        assert_eq!(parse_song_content(without_end).end_line_index, None);
    }

    #[test]
    fn test_bracket_section_timestamps() {
        let content = "\
BPM: 102
[Intro 0:00]
D  Em7
[Accents]
[Verse 1 0:20]
Some lyric
[Chorus 0:49] 2x
[Bridge ]
[Bridge 2:10 ]
[Chorus 2:45]
[12:34]
[Verse 2]
[Bad 1:99]
Lyrics with [1:23] in the middle
[Outro]
";
        let parsed = parse_song_content(content);
        assert_eq!(
            parsed.scroll_events,
            vec![
                ScrollEvent { time_seconds: 0, line_index: 1 },
                ScrollEvent { time_seconds: 20, line_index: 4 },
                ScrollEvent { time_seconds: 49, line_index: 6 },
                ScrollEvent { time_seconds: 130, line_index: 8 },
                ScrollEvent { time_seconds: 165, line_index: 9 },
                ScrollEvent { time_seconds: 754, line_index: 10 },
            ]
        );
    }

    #[test]
    fn test_mixed_bracket_and_legacy_timestamps() {
        let content = "#: 0:00\n[Intro]\n[Verse 1 0:20]\n#: 0:45\n[Bridge 2:10]\n";
        let parsed = parse_song_content(content);
        assert_eq!(
            parsed.scroll_events,
            vec![
                ScrollEvent { time_seconds: 0, line_index: 0 },
                ScrollEvent { time_seconds: 20, line_index: 2 },
                ScrollEvent { time_seconds: 45, line_index: 3 },
                ScrollEvent { time_seconds: 130, line_index: 4 },
            ]
        );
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
    fn test_metadata_ignores_prose_mentions() {
        let content = "\
Below is an example.\n\
TIME: BPM: TRACK: and CC: all define properties loaded when you open the file.\n\
\n\
TIME: 4:23\n\
BPM: 102\n\
TRACK: House at Pooh Corner.mp3\n\
CC: HouseAtPoohCorner.jpg\n";
        let parsed = parse_song_content(content);
        assert_eq!(parsed.total_time_seconds, Some(263));
        assert_eq!(parsed.bpm, Some(102));
        assert_eq!(parsed.track, Some("House at Pooh Corner.mp3".to_string()));
        assert_eq!(parsed.cc, Some("HouseAtPoohCorner.jpg".to_string()));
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
    fn test_blank_metadata_headers_do_not_bleed_across_lines() {
        let content = "CC: Drive.jpg\nTIME:\nBPM:\nTRACK:\nTUNING:\nCAPO:\n";
        let parsed = parse_song_content(content);
        assert_eq!(parsed.cc, Some("Drive.jpg".to_string()));
        assert_eq!(parsed.total_time_seconds, None);
        assert_eq!(parsed.bpm, None);
        assert_eq!(parsed.track, None);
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

    #[test]
    fn test_extract_unique_chords_order_and_dedup() {
        let text = "\
TIME: 3:00
BPM: 102
[Intro]
    D               Em7             F#m7            G
e|--------2-------|--------0-------|--------2-------|--------3-------|
[Verse]
D           Em        F#m       Bm
Some lyrics with A and C
       G           A         D
| G | C | D | G | x2
(C) (Dm) (Em) (Fmaj7)  N.C.
D  D/C#  D/B  A /
";
        assert_eq!(
            extract_unique_chords(text),
            vec!["D", "Em7", "F#m7", "G", "Em", "F#m", "Bm", "A", "C", "Dm", "Fmaj7", "D/C#", "D/B"]
        );
    }

    #[test]
    fn test_chord_at_line_column() {
        let line = "   D/F#    (Em7)   |   G   N.C.   A/";
        assert_eq!(chord_at_line_column(line, 0), None);
        assert_eq!(chord_at_line_column(line, 2), None);
        assert_eq!(chord_at_line_column(line, 3), Some("D/F#".to_string()));
        assert_eq!(chord_at_line_column(line, 6), Some("D/F#".to_string()));
        assert_eq!(chord_at_line_column(line, 7), None);
        assert_eq!(chord_at_line_column(line, 11), Some("Em7".to_string()));
        assert_eq!(chord_at_line_column(line, 15), Some("Em7".to_string()));
        assert_eq!(chord_at_line_column(line, 19), None); // '|'
        assert_eq!(chord_at_line_column(line, 23), Some("G".to_string()));
        assert_eq!(chord_at_line_column(line, 27), None); // 'N.C.'
        assert_eq!(chord_at_line_column(line, 34), Some("A".to_string()));
        assert_eq!(chord_at_line_column(line, 40), None); // past end

        // Non-chord lines must never return a chord
        assert_eq!(chord_at_line_column("Am I wrong", 0), None);
        assert_eq!(chord_at_line_column("BPM: 102", 0), None);
        assert_eq!(chord_at_line_column("[Verse]", 1), None);
    }
}
