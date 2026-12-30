use gtk4::cairo;
use gtk4::gdk_pixbuf::{Colorspace, Pixbuf};
use gtk4::glib;
use std::collections::HashMap;
#[cfg(test)]
use std::collections::HashSet;
use std::f64::consts::PI;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{OnceLock, RwLock};

const COMPLETE_CHORD_DATA: &str = include_str!("../chords.complete.json");

/// Standard tuning pitch classes (C=0 .. B=11) from low E (left) to high E (right).
#[cfg(test)]
const OPEN_STRING_PITCHES: [u8; 6] = [4, 9, 2, 7, 11, 4];

const FRET_ROWS: usize = 5;
pub const GRID_COLUMNS: usize = 6;

/// Default dimensions for chord cards in preview and exported JPEG.
pub const PREVIEW_CARD_WIDTH: f64 = 186.0;
pub const PREVIEW_CARD_HEIGHT: f64 = 269.0;
pub const EXPORT_CARD_WIDTH: i32 = 300;
pub const EXPORT_CARD_HEIGHT: i32 = 434;
/// Dimensions and horizontal grid metrics for the compact interactive chord editor fretboard.
pub const EDITOR_DIAGRAM_WIDTH: i32 = 468;
pub const EDITOR_DIAGRAM_HEIGHT: i32 = 264;
pub const EDITOR_STRING_COL_WIDTH: i32 = 64;
pub const EDITOR_GRID_SIDE_MARGIN: i32 = 42;
const EXPORT_PADDING: i32 = 32;
const EXPORT_GAP: i32 = 24;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Barre {
    pub fret: u8,
    pub from_string: usize, // inclusive, 0 = low E
    pub to_string: usize,   // inclusive, 5 = high E
    pub finger: u8,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChordVoicing {
    /// `-1` = muted (`X`), `0` = open (`O`), `1..=15` = fret number.
    /// Ordered from low E (index 0, left) to high E (index 5, right).
    pub frets: [i8; 6],
    /// Finger numbers (`1..=4`) for fretted strings, `None` for open/muted.
    pub fingers: [Option<u8>; 6],
    /// Optional barre indicator across consecutive strings.
    pub barre: Option<Barre>,
}

impl ChordVoicing {
    pub const fn new(
        frets: [i8; 6],
        fingers: [Option<u8>; 6],
        barre: Option<Barre>,
    ) -> Self {
        Self {
            frets,
            fingers,
            barre,
        }
    }

    /// Lowest fretted note (`> 0`), or `0` if all sounded strings are open.
    pub fn min_fretted_fret(&self) -> u8 {
        self.frets
            .iter()
            .filter(|&&f| f > 0)
            .map(|&f| f as u8)
            .min()
            .unwrap_or(0)
    }

    /// Highest fretted note (`> 0`), or `0` if all sounded strings are open.
    pub fn max_fretted_fret(&self) -> u8 {
        self.frets
            .iter()
            .filter(|&&f| f > 0)
            .map(|&f| f as u8)
            .max()
            .unwrap_or(0)
    }

    /// Starting fret of the 5-row diagram window. Returns `1` whenever all fretted notes fit in 1..=5.
    pub fn base_fret(&self) -> u8 {
        let max_fret = self.max_fretted_fret();
        if max_fret <= FRET_ROWS as u8 {
            1
        } else {
            self.min_fretted_fret().max(1)
        }
    }

    /// Fret span between lowest and highest fretted notes.
    #[cfg(test)]
    pub fn fret_span(&self) -> u8 {
        let min_f = self.min_fretted_fret();
        let max_f = self.max_fretted_fret();
        if min_f == 0 {
            0
        } else {
            max_f.saturating_sub(min_f)
        }
    }

    /// Number of muted strings.
    #[cfg(test)]
    pub fn muted_count(&self) -> usize {
        self.frets.iter().filter(|&&f| f < 0).count()
    }

    /// Number of open strings.
    #[cfg(test)]
    pub fn open_count(&self) -> usize {
        self.frets.iter().filter(|&&f| f == 0).count()
    }

    /// Stable string key for persistence (e.g. `"-1,-1,0,2,3,2"`).
    pub fn signature(&self) -> String {
        self.frets
            .iter()
            .map(|f| f.to_string())
            .collect::<Vec<_>>()
            .join(",")
    }

    /// Returns the sort key placing open / closest-to-1st-fret voicings first.
    #[cfg(test)]
    fn position_sort_key(&self) -> (u8, u8, u8, usize, i8) {
        let base = self.base_fret();
        let min_f = self.min_fretted_fret();
        let max_f = self.max_fretted_fret();
        // Prefer lowest base fret, then lowest max fret, then smallest span,
        // then fewer muted strings, then more open strings.
        (
            base,
            max_f,
            self.fret_span(),
            self.muted_count(),
            -(self.open_count() as i8) + if min_f == 0 { -2 } else { 0 },
        )
    }

    /// Transposes all fretted (and optionally open) notes up by `semitones`.
    /// Muted strings stay muted. When `use_barre` is true, open strings become barred at `semitones`.
    #[cfg(test)]
    fn transpose(&self, semitones: i8, barre_from_string: Option<usize>) -> Option<Self> {
        if semitones <= 0 {
            return Some(self.clone());
        }
        let mut new_frets = [-1i8; 6];
        let mut new_fingers = [None; 6];
        let mut min_new = 99i8;
        let mut max_new = 0i8;

        for i in 0..6 {
            let f = self.frets[i];
            if f < 0 {
                new_frets[i] = -1;
                new_fingers[i] = None;
            } else {
                let nf = f + semitones;
                if nf > 15 {
                    return None;
                }
                new_frets[i] = nf;
                min_new = min_new.min(nf);
                max_new = max_new.max(nf);
                if f == 0 {
                    new_fingers[i] = Some(1);
                } else {
                    new_fingers[i] = self.fingers[i];
                }
            }
        }

        if max_new - min_new > 4 {
            return None;
        }

        let barre = if let Some(from) = barre_from_string {
            let barre_fret = new_frets[from];
            if barre_fret > 0 {
                let mut to = from;
                for i in from..6 {
                    if new_frets[i] == barre_fret {
                        to = i;
                    }
                }
                if to > from {
                    Some(Barre {
                        fret: barre_fret as u8,
                        from_string: from,
                        to_string: to,
                        finger: 1,
                    })
                } else {
                    None
                }
            } else {
                None
            }
        } else {
            None
        };

        Some(Self {
            frets: new_frets,
            fingers: new_fingers,
            barre,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ChordQuality {
    Major,
    Minor,
    Dom7,
    Maj7,
    Min7,
    Dim,
    Dim7,
    Aug,
    Sus2,
    Sus4,
    Dom7Sus4,
    Maj6,
    Min6,
    Dom9,
    Maj9,
    Min9,
    Add9,
    Power5,
    HalfDim7, // m7b5
    SixNine,
    Dom11,
    Dom13,
    Min11,
    MinMaj7,
}

impl ChordQuality {
    #[cfg(test)]
    fn intervals(self) -> &'static [u8] {
        match self {
            ChordQuality::Major => &[0, 4, 7],
            ChordQuality::Minor => &[0, 3, 7],
            ChordQuality::Dom7 => &[0, 4, 7, 10],
            ChordQuality::Maj7 => &[0, 4, 7, 11],
            ChordQuality::Min7 => &[0, 3, 7, 10],
            ChordQuality::Dim => &[0, 3, 6],
            ChordQuality::Dim7 => &[0, 3, 6, 9],
            ChordQuality::Aug => &[0, 4, 8],
            ChordQuality::Sus2 => &[0, 2, 7],
            ChordQuality::Sus4 => &[0, 5, 7],
            ChordQuality::Dom7Sus4 => &[0, 5, 7, 10],
            ChordQuality::Maj6 => &[0, 4, 7, 9],
            ChordQuality::Min6 => &[0, 3, 7, 9],
            ChordQuality::Dom9 => &[0, 4, 7, 10, 2],
            ChordQuality::Maj9 => &[0, 4, 7, 11, 2],
            ChordQuality::Min9 => &[0, 3, 7, 10, 2],
            ChordQuality::Add9 => &[0, 4, 7, 2],
            ChordQuality::Power5 => &[0, 7],
            ChordQuality::HalfDim7 => &[0, 3, 6, 10],
            ChordQuality::SixNine => &[0, 4, 7, 9, 2],
            ChordQuality::Dom11 => &[0, 4, 7, 10, 2, 5],
            ChordQuality::Dom13 => &[0, 4, 7, 10, 2, 9],
            ChordQuality::Min11 => &[0, 3, 7, 10, 2, 5],
            ChordQuality::MinMaj7 => &[0, 3, 7, 11],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg(test)]
struct ParsedChord {
    root: u8,
    quality: ChordQuality,
    bass: Option<u8>,
}

fn parse_note(s: &str) -> Option<(u8, usize)> {
    let mut chars = s.chars();
    let letter = chars.next()?;
    let base = match letter {
        'C' => 0i8,
        'D' => 2,
        'E' => 4,
        'F' => 5,
        'G' => 7,
        'A' => 9,
        'B' => 11,
        _ => return None,
    };
    let mut consumed = letter.len_utf8();
    let mut semitone = base;
    if let Some(acc) = chars.next() {
        match acc {
            '#' | '♯' => {
                semitone += 1;
                consumed += acc.len_utf8();
            }
            'b' | '♭' => {
                semitone -= 1;
                consumed += acc.len_utf8();
            }
            _ => {}
        }
    }
    Some(((semitone.rem_euclid(12)) as u8, consumed))
}

fn parse_quality(suffix: &str) -> Option<ChordQuality> {
    let s = suffix.trim();
    match s {
        "" | "maj" | "MAJ" | "Maj" | "M" => Some(ChordQuality::Major),
        "m" | "min" | "MIN" | "Min" | "-" => Some(ChordQuality::Minor),
        "7" | "dom7" | "DOM7" => Some(ChordQuality::Dom7),
        "maj7" | "MAJ7" | "Maj7" | "M7" | "Δ" | "Δ7" => Some(ChordQuality::Maj7),
        "m7" | "min7" | "MIN7" | "Min7" => Some(ChordQuality::Min7),
        "dim" | "DIM" | "°" => Some(ChordQuality::Dim),
        "dim7" | "DIM7" | "°7" => Some(ChordQuality::Dim7),
        "aug" | "AUG" | "+" => Some(ChordQuality::Aug),
        "sus2" | "SUS2" => Some(ChordQuality::Sus2),
        "sus" | "sus4" | "SUS" | "SUS4" => Some(ChordQuality::Sus4),
        "7sus4" | "7sus" | "7SUS4" => Some(ChordQuality::Dom7Sus4),
        "6" | "maj6" | "M6" => Some(ChordQuality::Maj6),
        "m6" | "min6" => Some(ChordQuality::Min6),
        "9" => Some(ChordQuality::Dom9),
        "maj9" | "MAJ9" | "Maj9" | "M9" => Some(ChordQuality::Maj9),
        "m9" | "min9" => Some(ChordQuality::Min9),
        "add9" | "ADD9" | "2" => Some(ChordQuality::Add9),
        "5" => Some(ChordQuality::Power5),
        "m7b5" | "m7♭5" | "ø" | "ø7" => Some(ChordQuality::HalfDim7),
        "6/9" => Some(ChordQuality::SixNine),
        "11" => Some(ChordQuality::Dom11),
        "13" => Some(ChordQuality::Dom13),
        "m11" | "min11" => Some(ChordQuality::Min11),
        "mMaj7" | "mM7" | "mmaj7" | "m(maj7)" => Some(ChordQuality::MinMaj7),
        "madd9" => Some(ChordQuality::Min9),
        _ => {
            // Reasonable fallback for extended/altered labels
            let lower = s.to_ascii_lowercase();
            if lower.starts_with("maj7") || lower.starts_with("maj9") {
                Some(ChordQuality::Maj7)
            } else if lower.starts_with("m7b5") {
                Some(ChordQuality::HalfDim7)
            } else if lower.starts_with("m7") {
                Some(ChordQuality::Min7)
            } else if lower.starts_with("m9") {
                Some(ChordQuality::Min9)
            } else if lower.starts_with("m6") {
                Some(ChordQuality::Min6)
            } else if lower.starts_with("m") && !lower.starts_with("maj") {
                Some(ChordQuality::Minor)
            } else if lower.contains("sus4") {
                Some(ChordQuality::Sus4)
            } else if lower.contains("sus2") {
                Some(ChordQuality::Sus2)
            } else if lower.contains("dim") {
                Some(ChordQuality::Dim)
            } else if lower.contains("aug") {
                Some(ChordQuality::Aug)
            } else if lower.contains("add9") {
                Some(ChordQuality::Add9)
            } else if lower.contains('7') {
                Some(ChordQuality::Dom7)
            } else {
                None
            }
        }
    }
}

#[cfg(test)]
fn parse_chord_symbol(name: &str) -> Option<ParsedChord> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return None;
    }

    // Special-case "6/9" so we don't mistake "/9" for a slash bass note.
    let (main_part, bass) = if trimmed.ends_with("6/9") {
        (trimmed, None)
    } else if let Some((left, right)) = trimmed.split_once('/') {
        let bass_note = parse_note(right).map(|(n, _)| n);
        (left, bass_note)
    } else {
        (trimmed, None)
    };

    let (root, consumed) = parse_note(main_part)?;
    let suffix = &main_part[consumed..];
    let quality = parse_quality(suffix)?;
    Some(ParsedChord {
        root,
        quality,
        bass,
    })
}

/// Formats a chord name for the diagram header, matching `Chord_Sample.png` ("D Major").
pub fn chord_display_name(raw_name: &str) -> String {
    let trimmed = raw_name.trim();
    if let Some((root_note, consumed)) = parse_note(trimmed) {
        let _ = root_note;
        let root_str = &trimmed[..consumed];
        let rest = &trimmed[consumed..];
        if rest.is_empty() {
            return format!("{} Major", root_str);
        }
        if rest == "m" || rest == "min" {
            return format!("{} Minor", root_str);
        }
    }
    trimmed.to_string()
}

#[cfg(test)]
fn voicing(frets: [i8; 6], fingers: [u8; 6]) -> ChordVoicing {
    let mut f_opt = [None; 6];
    for i in 0..6 {
        if frets[i] > 0 && fingers[i] > 0 {
            f_opt[i] = Some(fingers[i]);
        }
    }
    ChordVoicing::new(frets, f_opt, None)
}

#[cfg(test)]
fn barre_voicing(
    frets: [i8; 6],
    fingers: [u8; 6],
    barre_fret: u8,
    from_string: usize,
    to_string: usize,
    barre_finger: u8,
) -> ChordVoicing {
    let mut v = voicing(frets, fingers);
    v.barre = Some(Barre {
        fret: barre_fret,
        from_string,
        to_string,
        finger: barre_finger,
    });
    v
}

/// Movable shape anchored on its base root pitch.
#[cfg(test)]
struct MovableTemplate {
    base_root_pitch: u8, // pitch class at open/shape position (semitones=0)
    frets: [i8; 6],
    fingers: [u8; 6],
    barre_from: Option<usize>,
    /// If true, allow `semitones == 0` as an open chord; otherwise require `semitones >= 1`.
    allow_open: bool,
}

#[cfg(test)]
fn movable_templates(quality: ChordQuality) -> Vec<MovableTemplate> {
    let mut t = Vec::new();
    match quality {
        ChordQuality::Major => {
            // E-shape (root on low E)
            t.push(MovableTemplate {
                base_root_pitch: 4,
                frets: [0, 2, 2, 1, 0, 0],
                fingers: [1, 3, 4, 2, 1, 1],
                barre_from: Some(0),
                allow_open: false,
            });
            // A-shape (root on A)
            t.push(MovableTemplate {
                base_root_pitch: 9,
                frets: [-1, 0, 2, 2, 2, 0],
                fingers: [0, 1, 2, 3, 4, 1],
                barre_from: Some(1),
                allow_open: false,
            });
            // D-shape (root on D)
            t.push(MovableTemplate {
                base_root_pitch: 2,
                frets: [-1, -1, 0, 2, 3, 2],
                fingers: [0, 0, 1, 2, 4, 3],
                barre_from: None,
                allow_open: false,
            });
        }
        ChordQuality::Minor => {
            // Em-shape (root on low E)
            t.push(MovableTemplate {
                base_root_pitch: 4,
                frets: [0, 2, 2, 0, 0, 0],
                fingers: [1, 3, 4, 1, 1, 1],
                barre_from: Some(0),
                allow_open: false,
            });
            // Am-shape (root on A)
            t.push(MovableTemplate {
                base_root_pitch: 9,
                frets: [-1, 0, 2, 2, 1, 0],
                fingers: [0, 1, 3, 4, 2, 1],
                barre_from: Some(1),
                allow_open: false,
            });
            // Dm-shape (root on D)
            t.push(MovableTemplate {
                base_root_pitch: 2,
                frets: [-1, -1, 0, 2, 3, 1],
                fingers: [0, 0, 1, 3, 4, 2],
                barre_from: None,
                allow_open: false,
            });
        }
        ChordQuality::Dom7 => {
            // E7-shape
            t.push(MovableTemplate {
                base_root_pitch: 4,
                frets: [0, 2, 0, 1, 0, 0],
                fingers: [1, 3, 1, 2, 1, 1],
                barre_from: Some(0),
                allow_open: false,
            });
            // A7-shape
            t.push(MovableTemplate {
                base_root_pitch: 9,
                frets: [-1, 0, 2, 0, 2, 0],
                fingers: [0, 1, 3, 1, 4, 1],
                barre_from: Some(1),
                allow_open: false,
            });
        }
        ChordQuality::Maj7 => {
            // E-rooted maj7: 1 - 3 2 1 - (x=muted A, or 0 - 1 1 0 -)
            t.push(MovableTemplate {
                base_root_pitch: 4,
                frets: [0, -1, 1, 1, 0, -1],
                fingers: [1, 0, 3, 4, 2, 0],
                barre_from: None,
                allow_open: false,
            });
            // A-shape maj7
            t.push(MovableTemplate {
                base_root_pitch: 9,
                frets: [-1, 0, 2, 1, 2, 0],
                fingers: [0, 1, 3, 2, 4, 1],
                barre_from: Some(1),
                allow_open: false,
            });
            // D-shape maj7
            t.push(MovableTemplate {
                base_root_pitch: 2,
                frets: [-1, -1, 0, 2, 2, 2],
                fingers: [0, 0, 1, 2, 3, 4],
                barre_from: None,
                allow_open: false,
            });
        }
        ChordQuality::Min7 => {
            // Em7-shape (root on low E)
            t.push(MovableTemplate {
                base_root_pitch: 4,
                frets: [0, 2, 0, 0, 0, 0],
                fingers: [1, 3, 1, 1, 1, 1],
                barre_from: Some(0),
                allow_open: false,
            });
            // Am7-shape (root on A)
            t.push(MovableTemplate {
                base_root_pitch: 9,
                frets: [-1, 0, 2, 0, 1, 0],
                fingers: [0, 1, 3, 1, 2, 1],
                barre_from: Some(1),
                allow_open: false,
            });
        }
        ChordQuality::Dim => {
            t.push(MovableTemplate {
                base_root_pitch: 9,
                frets: [-1, 0, 1, 2, 1, -1],
                fingers: [0, 1, 2, 4, 3, 0],
                barre_from: None,
                allow_open: true,
            });
            t.push(MovableTemplate {
                base_root_pitch: 2,
                frets: [-1, -1, 0, 1, 3, 1],
                fingers: [0, 0, 1, 2, 4, 3],
                barre_from: None,
                allow_open: true,
            });
        }
        ChordQuality::Dim7 => {
            t.push(MovableTemplate {
                base_root_pitch: 4,
                frets: [0, -1, -1, 0, -1, 0],
                fingers: [1, 0, 0, 2, 0, 3],
                barre_from: None,
                allow_open: false,
            });
            t.push(MovableTemplate {
                base_root_pitch: 10, // Bbdim7 = x12020
                frets: [-1, 1, 2, 0, 2, -1],
                fingers: [0, 2, 3, 1, 4, 0],
                barre_from: None,
                allow_open: true,
            });
            t.push(MovableTemplate {
                base_root_pitch: 2, // Ddim7 = xx0101
                frets: [-1, -1, 0, 1, 0, 1],
                fingers: [0, 0, 1, 3, 2, 4],
                barre_from: None,
                allow_open: true,
            });
        }
        ChordQuality::Aug => {
            t.push(MovableTemplate {
                base_root_pitch: 4,
                frets: [0, 3, 2, 1, 1, 0],
                fingers: [1, 4, 3, 2, 2, 1],
                barre_from: None,
                allow_open: true,
            });
            t.push(MovableTemplate {
                base_root_pitch: 4, // Eaug = xx2110
                frets: [-1, -1, 2, 1, 1, 0],
                fingers: [0, 0, 4, 2, 3, 1],
                barre_from: None,
                allow_open: true,
            });
        }
        ChordQuality::Sus2 => {
            t.push(MovableTemplate {
                base_root_pitch: 9,
                frets: [-1, 0, 2, 2, 0, 0],
                fingers: [0, 1, 3, 4, 1, 1],
                barre_from: Some(1),
                allow_open: false,
            });
            t.push(MovableTemplate {
                base_root_pitch: 2,
                frets: [-1, -1, 0, 2, 3, 0],
                fingers: [0, 0, 1, 3, 4, 1],
                barre_from: None,
                allow_open: false,
            });
        }
        ChordQuality::Sus4 => {
            t.push(MovableTemplate {
                base_root_pitch: 4,
                frets: [0, 2, 2, 2, 0, 0],
                fingers: [1, 2, 3, 4, 1, 1],
                barre_from: Some(0),
                allow_open: false,
            });
            t.push(MovableTemplate {
                base_root_pitch: 9,
                frets: [-1, 0, 2, 2, 3, 0],
                fingers: [0, 1, 2, 3, 4, 1],
                barre_from: Some(1),
                allow_open: false,
            });
        }
        ChordQuality::Dom7Sus4 => {
            t.push(MovableTemplate {
                base_root_pitch: 4,
                frets: [0, 2, 0, 2, 0, 0],
                fingers: [1, 3, 1, 4, 1, 1],
                barre_from: Some(0),
                allow_open: false,
            });
            t.push(MovableTemplate {
                base_root_pitch: 9,
                frets: [-1, 0, 2, 0, 3, 0],
                fingers: [0, 1, 3, 1, 4, 1],
                barre_from: Some(1),
                allow_open: false,
            });
        }
        ChordQuality::Maj6 => {
            t.push(MovableTemplate {
                base_root_pitch: 4,
                frets: [0, 2, 2, 1, 2, 0],
                fingers: [1, 2, 3, 1, 4, 1],
                barre_from: Some(0),
                allow_open: false,
            });
            t.push(MovableTemplate {
                base_root_pitch: 9,
                frets: [-1, 0, 2, 2, 2, 2],
                fingers: [0, 1, 2, 2, 2, 2],
                barre_from: Some(1),
                allow_open: false,
            });
        }
        ChordQuality::Min6 => {
            t.push(MovableTemplate {
                base_root_pitch: 4,
                frets: [0, 2, 2, 0, 2, 0],
                fingers: [1, 2, 3, 1, 4, 1],
                barre_from: Some(0),
                allow_open: false,
            });
            t.push(MovableTemplate {
                base_root_pitch: 9,
                frets: [-1, 0, 2, 2, 1, 2],
                fingers: [0, 1, 2, 3, 1, 4],
                barre_from: Some(1),
                allow_open: false,
            });
        }
        ChordQuality::Dom9 => {
            t.push(MovableTemplate {
                base_root_pitch: 0, // C9 = x32333
                frets: [-1, 3, 2, 3, 3, 3],
                fingers: [0, 2, 1, 3, 3, 3],
                barre_from: None,
                allow_open: true,
            });
            t.push(MovableTemplate {
                base_root_pitch: 4, // E9 = 020102
                frets: [0, 2, 0, 1, 0, 2],
                fingers: [1, 3, 1, 2, 1, 4],
                barre_from: Some(0),
                allow_open: false,
            });
        }
        ChordQuality::Maj9 => {
            t.push(MovableTemplate {
                base_root_pitch: 0, // Cmaj9 = x3243x
                frets: [-1, 3, 2, 4, 3, -1],
                fingers: [0, 2, 1, 4, 3, 0],
                barre_from: None,
                allow_open: true,
            });
        }
        ChordQuality::Min9 => {
            t.push(MovableTemplate {
                base_root_pitch: 0, // Cm9 = x3133x
                frets: [-1, 3, 1, 3, 3, -1],
                fingers: [0, 2, 1, 3, 4, 0],
                barre_from: None,
                allow_open: true,
            });
            t.push(MovableTemplate {
                base_root_pitch: 0, // Cm9 = x31333
                frets: [-1, 3, 1, 3, 3, 3],
                fingers: [0, 2, 1, 3, 3, 3],
                barre_from: None,
                allow_open: true,
            });
            t.push(MovableTemplate {
                base_root_pitch: 4, // Em9-shape barre = 131113 (Fm9)
                frets: [0, 2, 0, 0, 0, 2],
                fingers: [1, 3, 1, 1, 1, 4],
                barre_from: Some(0),
                allow_open: false,
            });
            t.push(MovableTemplate {
                base_root_pitch: 4, // D-string root m9 = xx3143 (Fm9)
                frets: [-1, -1, 2, 0, 3, 2],
                fingers: [0, 0, 2, 1, 4, 3],
                barre_from: None,
                allow_open: false,
            });
        }
        ChordQuality::Add9 => {
            t.push(MovableTemplate {
                base_root_pitch: 0, // Cadd9 = x32030
                frets: [-1, 3, 2, 0, 3, 0],
                fingers: [0, 2, 1, 0, 3, 0],
                barre_from: None,
                allow_open: true,
            });
            t.push(MovableTemplate {
                base_root_pitch: 7, // Gadd9 = 320203
                frets: [3, 2, 0, 2, 0, 3],
                fingers: [2, 1, 0, 3, 0, 4],
                barre_from: None,
                allow_open: true,
            });
        }
        ChordQuality::Power5 => {
            t.push(MovableTemplate {
                base_root_pitch: 4,
                frets: [0, 2, 2, -1, -1, -1],
                fingers: [1, 3, 4, 0, 0, 0],
                barre_from: None,
                allow_open: true,
            });
            t.push(MovableTemplate {
                base_root_pitch: 9,
                frets: [-1, 0, 2, 2, -1, -1],
                fingers: [0, 1, 3, 4, 0, 0],
                barre_from: None,
                allow_open: true,
            });
        }
        ChordQuality::HalfDim7 => {
            t.push(MovableTemplate {
                base_root_pitch: 11, // Bm7b5 = x2323x
                frets: [-1, 2, 3, 2, 3, -1],
                fingers: [0, 1, 3, 2, 4, 0],
                barre_from: None,
                allow_open: true,
            });
            t.push(MovableTemplate {
                base_root_pitch: 6, // F#m7b5 = 2x221x
                frets: [2, -1, 2, 2, 1, -1],
                fingers: [2, 0, 3, 4, 1, 0],
                barre_from: None,
                allow_open: true,
            });
        }
        ChordQuality::SixNine => {
            t.push(MovableTemplate {
                base_root_pitch: 0, // C6/9 = x32233
                frets: [-1, 3, 2, 2, 3, 3],
                fingers: [0, 2, 1, 1, 3, 4],
                barre_from: None,
                allow_open: true,
            });
        }
        ChordQuality::Dom11 => {
            t.push(MovableTemplate {
                base_root_pitch: 0, // C11 = x33333
                frets: [-1, 3, 3, 3, 3, 3],
                fingers: [0, 1, 1, 1, 1, 1],
                barre_from: Some(1),
                allow_open: true,
            });
        }
        ChordQuality::Dom13 => {
            t.push(MovableTemplate {
                base_root_pitch: 5, // F13 = 1x123x
                frets: [1, -1, 1, 2, 3, -1],
                fingers: [1, 0, 2, 3, 4, 0],
                barre_from: None,
                allow_open: true,
            });
        }
        ChordQuality::Min11 => {
            t.push(MovableTemplate {
                base_root_pitch: 5, // Fm11 = 1x1111
                frets: [1, -1, 1, 1, 1, 1],
                fingers: [1, 0, 1, 1, 1, 1],
                barre_from: Some(0),
                allow_open: true,
            });
        }
        ChordQuality::MinMaj7 => {
            t.push(MovableTemplate {
                base_root_pitch: 9, // Am(maj7) = x02110
                frets: [-1, 0, 2, 1, 1, 0],
                fingers: [0, 1, 4, 2, 3, 1],
                barre_from: Some(1),
                allow_open: false,
            });
        }
    }
    t
}

/// Curated open and classic voicings for common chords (default position matches `Chord_Sample.png`).
#[cfg(test)]
fn curated_voicings(parsed: ParsedChord) -> Vec<ChordVoicing> {
    let mut out = Vec::new();
    match (parsed.root, parsed.quality, parsed.bass) {
        // --- Major open & classic ---
        (0, ChordQuality::Major, None) => {
            // C
            out.push(voicing([-1, 3, 2, 0, 1, 0], [0, 3, 2, 0, 1, 0]));
            out.push(voicing([3, 3, 2, 0, 1, 0], [3, 4, 2, 0, 1, 0]));
        }
        (2, ChordQuality::Major, None) => {
            // D — exact match to Chord_Sample.png: X X O 1 3 2
            out.push(voicing([-1, -1, 0, 2, 3, 2], [0, 0, 0, 1, 3, 2]));
        }
        (4, ChordQuality::Major, None) => {
            // E
            out.push(voicing([0, 2, 2, 1, 0, 0], [0, 2, 3, 1, 0, 0]));
        }
        (5, ChordQuality::Major, None) => {
            // F
            out.push(barre_voicing([1, 3, 3, 2, 1, 1], [1, 3, 4, 2, 1, 1], 1, 0, 5, 1));
            out.push(barre_voicing([-1, -1, 3, 2, 1, 1], [0, 0, 3, 2, 1, 1], 1, 4, 5, 1));
            out.push(voicing([-1, 3, 3, 2, 1, 1], [0, 3, 4, 2, 1, 1]));
        }
        (7, ChordQuality::Major, None) => {
            // G
            out.push(voicing([3, 2, 0, 0, 0, 3], [2, 1, 0, 0, 0, 3]));
            out.push(voicing([3, 2, 0, 0, 3, 3], [2, 1, 0, 0, 3, 4]));
        }
        (9, ChordQuality::Major, None) => {
            // A
            out.push(voicing([-1, 0, 2, 2, 2, 0], [0, 0, 1, 2, 3, 0]));
        }
        (11, ChordQuality::Major, None) => {
            // B
            out.push(barre_voicing([-1, 2, 4, 4, 4, 2], [0, 1, 2, 3, 4, 1], 2, 1, 5, 1));
            out.push(voicing([-1, -1, 4, 4, 4, 2], [0, 0, 2, 3, 4, 1]));
        }
        (10, ChordQuality::Major, None) => {
            // Bb
            out.push(barre_voicing([-1, 1, 3, 3, 3, 1], [0, 1, 2, 3, 4, 1], 1, 1, 5, 1));
            out.push(voicing([-1, -1, 3, 3, 3, 1], [0, 0, 2, 3, 4, 1]));
        }

        // --- Minor open & classic ---
        (2, ChordQuality::Minor, None) => {
            // Dm
            out.push(voicing([-1, -1, 0, 2, 3, 1], [0, 0, 0, 2, 3, 1]));
        }
        (4, ChordQuality::Minor, None) => {
            // Em
            out.push(voicing([0, 2, 2, 0, 0, 0], [0, 2, 3, 0, 0, 0]));
            out.push(voicing([0, 2, 2, 0, 0, 3], [0, 1, 2, 0, 0, 4]));
        }
        (9, ChordQuality::Minor, None) => {
            // Am
            out.push(voicing([-1, 0, 2, 2, 1, 0], [0, 0, 2, 3, 1, 0]));
        }
        (11, ChordQuality::Minor, None) => {
            // Bm
            out.push(barre_voicing([-1, 2, 4, 4, 3, 2], [0, 1, 3, 4, 2, 1], 2, 1, 5, 1));
            out.push(voicing([-1, -1, 4, 4, 3, 2], [0, 0, 3, 4, 2, 1]));
        }
        (6, ChordQuality::Minor, None) => {
            // F#m
            out.push(barre_voicing([2, 4, 4, 2, 2, 2], [1, 3, 4, 1, 1, 1], 2, 0, 5, 1));
            out.push(barre_voicing([-1, -1, 4, 2, 2, 2], [0, 0, 3, 1, 1, 1], 2, 3, 5, 1));
        }

        // --- Dominant 7 ---
        (0, ChordQuality::Dom7, None) => {
            out.push(voicing([-1, 3, 2, 3, 1, 0], [0, 3, 2, 4, 1, 0]));
        }
        (2, ChordQuality::Dom7, None) => {
            out.push(voicing([-1, -1, 0, 2, 1, 2], [0, 0, 0, 2, 1, 3]));
        }
        (4, ChordQuality::Dom7, None) => {
            out.push(voicing([0, 2, 0, 1, 0, 0], [0, 2, 0, 1, 0, 0]));
            out.push(voicing([0, 2, 2, 1, 3, 0], [0, 2, 3, 1, 4, 0]));
        }
        (7, ChordQuality::Dom7, None) => {
            out.push(voicing([3, 2, 0, 0, 0, 1], [3, 2, 0, 0, 0, 1]));
        }
        (9, ChordQuality::Dom7, None) => {
            out.push(voicing([-1, 0, 2, 0, 2, 0], [0, 0, 1, 0, 2, 0]));
            out.push(voicing([-1, 0, 2, 2, 2, 3], [0, 0, 1, 1, 1, 3]));
        }
        (11, ChordQuality::Dom7, None) => {
            out.push(voicing([-1, 2, 1, 2, 0, 2], [0, 2, 1, 3, 0, 4]));
        }

        // --- Major 7 ---
        (0, ChordQuality::Maj7, None) => {
            out.push(voicing([-1, 3, 2, 0, 0, 0], [0, 3, 2, 0, 0, 0]));
        }
        (2, ChordQuality::Maj7, None) => {
            out.push(barre_voicing([-1, -1, 0, 2, 2, 2], [0, 0, 0, 1, 1, 1], 2, 3, 5, 1));
            out.push(voicing([-1, -1, 0, 2, 2, 2], [0, 0, 0, 1, 2, 3]));
        }
        (4, ChordQuality::Maj7, None) => {
            out.push(voicing([0, 2, 1, 1, 0, 0], [0, 3, 1, 2, 0, 0]));
        }
        (5, ChordQuality::Maj7, None) => {
            // Fmaj7 / FM7
            out.push(voicing([-1, -1, 3, 2, 1, 0], [0, 0, 3, 2, 1, 0]));
            out.push(voicing([-1, 3, 3, 2, 1, 0], [0, 3, 4, 2, 1, 0]));
            out.push(voicing([1, 0, 2, 2, 1, 0], [1, 0, 3, 4, 2, 0]));
        }
        (7, ChordQuality::Maj7, None) => {
            out.push(voicing([3, 2, 0, 0, 0, 2], [3, 2, 0, 0, 0, 1]));
            out.push(voicing([3, -1, 0, 0, 0, 2], [2, 0, 0, 0, 0, 1]));
        }
        (9, ChordQuality::Maj7, None) => {
            out.push(voicing([-1, 0, 2, 1, 2, 0], [0, 0, 2, 1, 3, 0]));
        }

        // --- Minor 7 ---
        (2, ChordQuality::Min7, None) => {
            out.push(barre_voicing([-1, -1, 0, 2, 1, 1], [0, 0, 0, 2, 1, 1], 1, 4, 5, 1));
        }
        (4, ChordQuality::Min7, None) => {
            out.push(voicing([0, 2, 0, 0, 0, 0], [0, 2, 0, 0, 0, 0]));
            out.push(voicing([0, 2, 2, 0, 3, 0], [0, 1, 2, 0, 3, 0]));
            out.push(voicing([0, 2, 2, 0, 3, 3], [0, 1, 2, 0, 3, 4]));
        }
        (6, ChordQuality::Min7, None) => {
            // F#m7
            out.push(barre_voicing([2, 4, 2, 2, 2, 2], [1, 3, 1, 1, 1, 1], 2, 0, 5, 1));
            out.push(voicing([2, -1, 2, 2, 2, 0], [1, 0, 2, 3, 4, 0]));
            out.push(voicing([2, 0, 2, 2, 2, 0], [1, 0, 2, 3, 4, 0]));
        }
        (9, ChordQuality::Min7, None) => {
            out.push(voicing([-1, 0, 2, 0, 1, 0], [0, 0, 2, 0, 1, 0]));
            out.push(voicing([-1, 0, 2, 2, 1, 3], [0, 0, 2, 3, 1, 4]));
        }
        (11, ChordQuality::Min7, None) => {
            out.push(voicing([-1, 2, 0, 2, 0, 2], [0, 1, 0, 2, 0, 3]));
            out.push(barre_voicing([-1, 2, 4, 2, 3, 2], [0, 1, 3, 1, 2, 1], 2, 1, 5, 1));
        }

        // --- 6ths ---
        (0, ChordQuality::Maj6, None) => {
            out.push(voicing([-1, 3, 2, 2, 1, 0], [0, 4, 2, 3, 1, 0]));
        }
        (2, ChordQuality::Maj6, None) => {
            // D6
            out.push(voicing([-1, -1, 0, 2, 0, 2], [0, 0, 0, 1, 0, 2]));
            out.push(voicing([-1, 0, 0, 2, 0, 2], [0, 0, 0, 1, 0, 2]));
        }
        (4, ChordQuality::Maj6, None) => {
            out.push(voicing([0, 2, 2, 1, 2, 0], [0, 2, 3, 1, 4, 0]));
        }
        (7, ChordQuality::Maj6, None) => {
            out.push(voicing([3, 2, 0, 0, 0, 0], [2, 1, 0, 0, 0, 0]));
        }
        (9, ChordQuality::Maj6, None) => {
            out.push(barre_voicing([-1, 0, 2, 2, 2, 2], [0, 0, 1, 1, 1, 1], 2, 2, 5, 1));
        }
        (2, ChordQuality::Min6, None) => {
            out.push(voicing([-1, -1, 0, 2, 0, 1], [0, 0, 0, 2, 0, 1]));
        }
        (4, ChordQuality::Min6, None) => {
            out.push(voicing([0, 2, 2, 0, 2, 0], [0, 1, 2, 0, 3, 0]));
        }
        (9, ChordQuality::Min6, None) => {
            out.push(voicing([-1, 0, 2, 2, 1, 2], [0, 0, 2, 3, 1, 4]));
        }

        // --- Suspended & add9 ---
        (2, ChordQuality::Sus2, None) => {
            out.push(voicing([-1, -1, 0, 2, 3, 0], [0, 0, 0, 1, 3, 0]));
        }
        (2, ChordQuality::Sus4, None) => {
            out.push(voicing([-1, -1, 0, 2, 3, 3], [0, 0, 0, 1, 2, 3]));
        }
        (9, ChordQuality::Sus2, None) => {
            out.push(voicing([-1, 0, 2, 2, 0, 0], [0, 0, 1, 2, 0, 0]));
        }
        (9, ChordQuality::Sus4, None) => {
            out.push(voicing([-1, 0, 2, 2, 3, 0], [0, 0, 1, 2, 3, 0]));
        }
        (4, ChordQuality::Sus4, None) => {
            out.push(voicing([0, 2, 2, 2, 0, 0], [0, 2, 3, 4, 0, 0]));
        }
        (0, ChordQuality::Add9, None) => {
            out.push(voicing([-1, 3, 2, 0, 3, 0], [0, 2, 1, 0, 3, 0]));
            out.push(voicing([-1, 3, 2, 0, 3, 3], [0, 2, 1, 0, 3, 4]));
        }
        (7, ChordQuality::Add9, None) => {
            out.push(voicing([3, 2, 0, 2, 0, 3], [2, 1, 0, 3, 0, 4]));
        }

        // --- Minor 9 ---
        (4, ChordQuality::Min9, None) => {
            // Em9: E, G, B, D, F#
            out.push(voicing([0, 2, 0, 0, 0, 2], [0, 1, 0, 0, 0, 2]));
            out.push(voicing([0, 2, 0, 0, 3, 2], [0, 1, 0, 0, 3, 2]));
            out.push(voicing([0, 2, 2, 0, 3, 2], [0, 1, 2, 0, 4, 3]));
            out.push(voicing([0, 2, 4, 0, 3, 0], [0, 1, 3, 0, 2, 0]));
            out.push(voicing([-1, -1, 2, 0, 3, 2], [0, 0, 1, 0, 3, 2]));
            out.push(voicing([0, 7, 5, 7, 7, 0], [0, 2, 1, 3, 4, 0]));
        }

        // --- Common Slash Chords ---
        (2, ChordQuality::Major, Some(6)) => {
            // D/F#
            out.push(voicing([2, -1, 0, 2, 3, 2], [1, 0, 0, 2, 4, 3]));
            out.push(voicing([2, 0, 0, 2, 3, 2], [1, 0, 0, 2, 4, 3]));
            out.push(voicing([2, 0, 0, 2, 3, -1], [1, 0, 0, 2, 3, 0]));
        }
        (2, ChordQuality::Major, Some(1)) => {
            // D/C#
            out.push(voicing([-1, 4, 0, 2, 3, 2], [0, 3, 0, 1, 4, 2]));
            out.push(barre_voicing([-1, 4, 4, 2, 3, 2], [0, 3, 4, 1, 2, 1], 2, 3, 5, 1));
        }
        (2, ChordQuality::Major, Some(11)) => {
            // D/B
            out.push(voicing([-1, 2, 0, 2, 3, 2], [0, 1, 0, 2, 4, 3]));
            out.push(voicing([-1, 2, 0, 2, 3, -1], [0, 1, 0, 2, 3, 0]));
        }
        (7, ChordQuality::Major, Some(11)) => {
            // G/B
            out.push(voicing([-1, 2, 0, 0, 3, 3], [0, 1, 0, 0, 3, 4]));
            out.push(voicing([-1, 2, 0, 0, 0, 3], [0, 1, 0, 0, 0, 3]));
        }
        (7, ChordQuality::Major, Some(6)) => {
            // G/F#
            out.push(voicing([2, 2, 0, 0, 3, 3], [1, 2, 0, 0, 3, 4]));
            out.push(voicing([2, -1, 0, 0, 0, 3], [1, 0, 0, 0, 0, 3]));
        }
        (0, ChordQuality::Major, Some(7)) => {
            // C/G
            out.push(voicing([3, 3, 2, 0, 1, 0], [3, 4, 2, 0, 1, 0]));
        }
        (0, ChordQuality::Major, Some(4)) => {
            // C/E
            out.push(voicing([0, 3, 2, 0, 1, 0], [0, 3, 2, 0, 1, 0]));
        }
        (0, ChordQuality::Major, Some(11)) => {
            // C/B
            out.push(voicing([-1, 2, 2, 0, 1, 0], [0, 2, 3, 0, 1, 0]));
        }
        (9, ChordQuality::Minor, Some(7)) => {
            // Am/G
            out.push(voicing([3, 0, 2, 2, 1, 0], [4, 0, 2, 3, 1, 0]));
        }
        (9, ChordQuality::Minor, Some(6)) => {
            // Am/F#
            out.push(voicing([2, 0, 2, 2, 1, 0], [2, 0, 3, 4, 1, 0]));
        }
        (9, ChordQuality::Major, Some(1)) => {
            // A/C#
            out.push(barre_voicing([-1, 4, 2, 2, 2, 0], [0, 3, 1, 1, 1, 0], 2, 2, 4, 1));
        }
        (4, ChordQuality::Major, Some(8)) => {
            // E/G#
            out.push(voicing([4, 2, 2, 1, 0, 0], [4, 2, 3, 1, 0, 0]));
        }
        (5, ChordQuality::Major, Some(0)) => {
            // F/C
            out.push(voicing([-1, 3, 3, 2, 1, 1], [0, 3, 4, 2, 1, 1]));
        }
        (5, ChordQuality::Major, Some(9)) => {
            // F/A
            out.push(voicing([-1, 0, 3, 2, 1, 1], [0, 0, 3, 2, 1, 1]));
        }
        (2, ChordQuality::Minor, Some(5)) => {
            // Dm/F
            out.push(voicing([1, -1, 0, 2, 3, 1], [1, 0, 0, 2, 4, 1]));
        }
        (2, ChordQuality::Minor, Some(0)) => {
            // Dm/C
            out.push(voicing([-1, 3, 0, 2, 3, 1], [0, 3, 0, 2, 4, 1]));
        }
        (4, ChordQuality::Minor, Some(2)) => {
            // Em/D
            out.push(voicing([-1, -1, 0, 0, 0, 0], [0, 0, 0, 0, 0, 0]));
            out.push(voicing([-1, -1, 0, 4, 5, 3], [0, 0, 0, 2, 4, 1]));
        }
        (4, ChordQuality::Minor, Some(7)) => {
            // Em/G
            out.push(voicing([3, 2, 2, 0, 0, 0], [3, 1, 2, 0, 0, 0]));
        }
        _ => {}
    }
    out
}

/// Attempts to adapt a base chord voicing to place `target_bass` on the lowest sounded string.
#[cfg(test)]
fn adapt_voicing_for_bass(base: &ChordVoicing, target_bass: u8) -> Option<ChordVoicing> {
    // 1. Check if muting lower strings reveals the target bass note with at least 3 strings left
    for start in 0..=3 {
        let f = base.frets[start];
        if f >= 0 {
            let pitch = (OPEN_STRING_PITCHES[start] + f as u8) % 12;
            if pitch == target_bass {
                let mut frets = base.frets;
                let mut fingers = base.fingers;
                for i in 0..start {
                    frets[i] = -1;
                    fingers[i] = None;
                }
                let sounded = frets.iter().filter(|&&x| x >= 0).count();
                if sounded >= 3 {
                    let barre = base.barre.filter(|b| b.to_string > start).map(|mut b| {
                        b.from_string = b.from_string.max(start);
                        b
                    });
                    return Some(ChordVoicing::new(frets, fingers, barre));
                }
            }
        }
    }

    // 2. Try fretting/opening the target bass note on string 0 (low E) or string 1 (A)
    let min_f = base.min_fretted_fret() as i8;
    let max_f = base.max_fretted_fret() as i8;
    for bass_string in [0usize, 1usize] {
        let open_pitch = OPEN_STRING_PITCHES[bass_string];
        let mut candidate_fret = (target_bass as i8 - open_pitch as i8).rem_euclid(12);
        if candidate_fret > 12 {
            continue;
        }
        // Shift by octave if closer to the voicing position? No, keep within fret 0..=12.
        if min_f > 0 {
            let eff_min = if candidate_fret == 0 { min_f } else { min_f.min(candidate_fret) };
            let eff_max = max_f.max(candidate_fret);
            if eff_max - eff_min > 4 {
                candidate_fret += 12;
                if candidate_fret > 12 {
                    continue;
                }
                let eff_min2 = min_f.min(candidate_fret);
                let eff_max2 = max_f.max(candidate_fret);
                if eff_max2 - eff_min2 > 4 {
                    continue;
                }
            }
        }
        let mut frets = base.frets;
        let mut fingers = base.fingers;
        for i in 0..bass_string {
            frets[i] = -1;
            fingers[i] = None;
        }
        frets[bass_string] = candidate_fret;
        fingers[bass_string] = if candidate_fret == 0 { None } else { Some(1) };
        return Some(ChordVoicing::new(frets, fingers, None));
    }

    None
}

/// Returns the voicings listed for `chord_name` in `chords.complete.json`.
pub fn get_chord_voicings(chord_name: &str) -> Vec<ChordVoicing> {
    let name = normalize_chord_name(chord_name);
    if let Some(voicings) = user_chord_data()
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .get(&name)
    {
        return voicings.clone();
    }
    let data = complete_chord_data();
    if let Some(voicings) = data.get(&name) {
        return voicings.clone();
    }

    // Normalize common aliases such as FM7 -> Fmaj7 and Unicode accidentals.
    if let Some((root, consumed)) = parse_note(&name) {
        let root_text = normalize_note_spelling(&name[..consumed]);
        let rest = &name[consumed..];
        let (quality_text, bass_text) = if rest.ends_with("6/9") {
            (rest, None)
        } else if let Some((quality, bass)) = rest.split_once('/') {
            (quality, Some(bass))
        } else {
            (rest, None)
        };
        if let Some(quality) = parse_quality(quality_text) {
            let suffix = match quality {
                ChordQuality::Major => "",
                ChordQuality::Minor => "m",
                ChordQuality::Dom7 => "7",
                ChordQuality::Maj7 => "maj7",
                ChordQuality::Min7 => "m7",
                ChordQuality::Dim => "dim",
                ChordQuality::Dim7 => "dim7",
                ChordQuality::Aug => "aug",
                ChordQuality::Sus2 => "sus2",
                ChordQuality::Sus4 => "sus4",
                ChordQuality::Dom7Sus4 => "7sus4",
                ChordQuality::Maj6 => "6",
                ChordQuality::Min6 => "m6",
                ChordQuality::Dom9 => "9",
                ChordQuality::Maj9 => "maj9",
                ChordQuality::Min9 => "m9",
                ChordQuality::Add9 => "add9",
                ChordQuality::Power5 => "5",
                ChordQuality::HalfDim7 => "m7b5",
                ChordQuality::SixNine => "6/9",
                ChordQuality::Dom11 => "11",
                ChordQuality::Dom13 => "13",
                ChordQuality::Min11 => "m11",
                ChordQuality::MinMaj7 => "mMaj7",
            };
            let root_name = pitch_spelling(root, &root_text);
            let key = if let Some(bass) = bass_text {
                match parse_note(bass) {
                    Some((pitch, len)) if len == bass.len() => {
                        format!("{}{}/{}", root_name, suffix, pitch_spelling(pitch, bass))
                    }
                    _ => return Vec::new(),
                }
            } else {
                format!("{}{}", root_name, suffix)
            };
            if let Some(voicings) = user_chord_data()
                .read()
                .unwrap_or_else(|e| e.into_inner())
                .get(&key)
            {
                return voicings.clone();
            }
            if let Some(voicings) = data.get(&key) {
                return voicings.clone();
            }
        }
    }
    Vec::new()
}

/// Converts card-style names such as `D Major` to their song chord token (`D`).
pub fn normalize_chord_name(name: &str) -> String {
    let trimmed = name.trim();
    if let Some(root) = trimmed.strip_suffix(" Major") {
        return root.trim().to_string();
    }
    if let Some(root) = trimmed.strip_suffix(" Minor") {
        return format!("{}m", root.trim());
    }
    trimmed.to_string()
}

fn split_chord_values(text: &str) -> Result<Vec<String>, String> {
    let compact: Vec<char> = text.chars().filter(|c| !c.is_whitespace()).collect();
    if compact.len() == 6 && compact.iter().all(|c| c.is_ascii_digit() || *c == 'x' || *c == 'X') {
        return Ok(compact.into_iter().map(|c| c.to_string()).collect());
    }
    let values: Vec<String> = text
        .split(|c: char| c.is_whitespace() || c == ',' || c == '|')
        .filter(|v| !v.is_empty())
        .map(str::to_string)
        .collect();
    if values.len() == 6 {
        Ok(values)
    } else {
        Err("Enter exactly six string values, from low E to high E.".to_string())
    }
}

/// Parses six fret values only (`x` for muted or `0..=24`), from low E to high E.
pub fn parse_frets_only(frets_text: &str) -> Result<[i8; 6], String> {
    let fret_values = split_chord_values(frets_text)?;
    let mut frets = [-1i8; 6];
    for i in 0..6 {
        let fret_value = fret_values[i].trim();
        frets[i] = if fret_value.eq_ignore_ascii_case("x") {
            -1
        } else {
            let fret = fret_value
                .parse::<i8>()
                .map_err(|_| "Frets must be x or a fret number from 0 to 24.")?;
            if !(0..=24).contains(&fret) {
                return Err("Frets must be x or a fret number from 0 to 24.".to_string());
            }
            fret
        };
    }
    Ok(frets)
}

/// Parses six frets and six finger values. Compact notation (e.g. `xx0232`) and
/// separated values (e.g. `x x 12 10 9 8`) are both accepted.
pub fn parse_chord_voicing(frets_text: &str, fingers_text: &str) -> Result<ChordVoicing, String> {
    let frets = parse_frets_only(frets_text)?;
    let finger_values = split_chord_values(fingers_text)?;
    let mut fingers = [None; 6];
    for i in 0..6 {
        let finger_value = finger_values[i].trim();
        let finger = if finger_value.eq_ignore_ascii_case("x") {
            0
        } else {
            finger_value
                .parse::<u8>()
                .map_err(|_| "Fingers must be x, 0, or a finger number from 1 to 4.")?
        };
        if finger > 4 {
            return Err("Fingers must be x, 0, or a finger number from 1 to 4.".to_string());
        }
        if frets[i] > 0 && finger == 0 {
            return Err("Every fretted string needs a finger number from 1 to 4.".to_string());
        }
        if frets[i] <= 0 && finger != 0 {
            return Err("Open or muted strings must use x or 0 for the finger.".to_string());
        }
        if finger > 0 {
            fingers[i] = Some(finger);
        }
    }
    Ok(ChordVoicing::new(frets, fingers, None))
}

pub fn user_chord_names() -> Vec<String> {
    let mut names: Vec<String> = user_chord_data()
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .keys()
        .cloned()
        .collect();
    names.sort();
    names
}

/// Returns `true` if `chord_name` has been saved or customized in `user_chords.json`.
pub fn is_user_chord(chord_name: &str) -> bool {
    let name = normalize_chord_name(chord_name);
    user_chord_data()
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .contains_key(&name)
}

/// Formats a voicing back into `(frets_text, fingers_text)` strings accepted by `parse_chord_voicing`.
pub fn format_voicing_inputs(voicing: &ChordVoicing) -> (String, String) {
    let needs_spaces = voicing.frets.iter().any(|&f| f >= 10);
    let sep = if needs_spaces { " " } else { "" };
    let frets = voicing
        .frets
        .iter()
        .map(|&f| if f < 0 { "x".to_string() } else { f.to_string() })
        .collect::<Vec<_>>()
        .join(sep);
    let fingers = (0..6)
        .map(|i| {
            if voicing.frets[i] < 0 {
                "x".to_string()
            } else {
                voicing.fingers[i].unwrap_or(0).to_string()
            }
        })
        .collect::<Vec<_>>()
        .join(sep);
    (frets, fingers)
}

fn validate_user_chord_name(raw_name: &str) -> Result<String, String> {
    let name = normalize_chord_name(raw_name);
    if name.is_empty() {
        return Err("Enter a chord name.".to_string());
    }
    if name.chars().any(|c| c.is_control() || c == '\\' || c == '"') {
        return Err("Chord names cannot contain quotes, backslashes, or line breaks.".to_string());
    }
    Ok(name)
}

fn write_user_chord_data(data: &HashMap<String, Vec<ChordVoicing>>) -> Result<(), String> {
    let serialized = serialize_chord_data(data);
    let path = user_chord_data_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Could not create chord data folder: {}", e))?;
    }
    fs::write(path, serialized).map_err(|e| format!("Could not save user chords: {}", e))
}

fn apply_user_chord_update(
    updated_data: &mut HashMap<String, Vec<ChordVoicing>>,
    base_voicings_for_new: Vec<ChordVoicing>,
    original_name: &str,
    new_name: &str,
    variant_index: usize,
    voicing: ChordVoicing,
) -> Result<bool, String> {
    let Some(original_voicings) = updated_data.get_mut(original_name) else {
        return Err(format!("Custom chord '{}' was not found.", original_name));
    };
    if variant_index >= original_voicings.len() {
        return Err(format!(
            "Variant {} no longer exists for '{}'.",
            variant_index + 1,
            original_name
        ));
    }

    if original_name == new_name {
        original_voicings[variant_index] = voicing;
        return Ok(false);
    }

    original_voicings.remove(variant_index);
    let removed_original = original_voicings.is_empty();
    if removed_original {
        updated_data.remove(original_name);
    }

    let target_voicings = updated_data
        .entry(new_name.to_string())
        .or_insert(base_voicings_for_new);
    target_voicings.push(voicing);
    Ok(removed_original)
}

/// Replaces one voicing of a user-added chord (or moves it if renamed) and overwrites `user_chords.json`.
/// Returns `(saved_name, original_chord_removed)`.
pub fn update_user_chord_voicing(
    original_name: &str,
    new_name: &str,
    variant_index: usize,
    voicing: ChordVoicing,
) -> Result<(String, bool), String> {
    let original_name = normalize_chord_name(original_name);
    let new_name = validate_user_chord_name(new_name)?;
    let base_voicings_for_new = if original_name == new_name {
        Vec::new()
    } else {
        get_chord_voicings(&new_name)
    };

    let mut user_data = user_chord_data()
        .write()
        .unwrap_or_else(|e| e.into_inner());
    let mut updated_data = user_data.clone();
    let removed_original = apply_user_chord_update(
        &mut updated_data,
        base_voicings_for_new,
        &original_name,
        &new_name,
        variant_index,
        voicing,
    )?;
    write_user_chord_data(&updated_data)?;
    *user_data = updated_data;
    Ok((new_name, removed_original))
}

fn apply_user_chord_delete(
    updated_data: &mut HashMap<String, Vec<ChordVoicing>>,
    chord_name: &str,
    variant_index: Option<usize>,
) -> Result<bool, String> {
    match variant_index {
        None => {
            if updated_data.remove(chord_name).is_none() {
                return Err(format!("Custom chord '{}' was not found.", chord_name));
            }
            Ok(true)
        }
        Some(idx) => {
            let Some(voicings) = updated_data.get_mut(chord_name) else {
                return Err(format!("Custom chord '{}' was not found.", chord_name));
            };
            if idx >= voicings.len() {
                return Err(format!(
                    "Variant {} no longer exists for '{}'.",
                    idx + 1,
                    chord_name
                ));
            }
            voicings.remove(idx);
            let removed_all = voicings.is_empty();
            if removed_all {
                updated_data.remove(chord_name);
            }
            Ok(removed_all)
        }
    }
}

/// Deletes a user-added chord completely, or only a single variant when `variant_index` is `Some`.
/// Returns `true` when the entire chord entry was removed from `user_chords.json`.
pub fn delete_user_chord(name: &str, variant_index: Option<usize>) -> Result<bool, String> {
    let name = normalize_chord_name(name);
    let mut user_data = user_chord_data()
        .write()
        .unwrap_or_else(|e| e.into_inner());
    let mut updated_data = user_data.clone();
    let removed_all = apply_user_chord_delete(&mut updated_data, &name, variant_index)?;
    write_user_chord_data(&updated_data)?;
    *user_data = updated_data;
    Ok(removed_all)
}

/// Adds a voicing to a chord, or replaces its saved voicings when requested.
pub fn save_user_chord(
    name: &str,
    voicing: ChordVoicing,
    replace_all: bool,
) -> Result<String, String> {
    let name = validate_user_chord_name(name)?;
    let existing_voicings = get_chord_voicings(&name);

    let mut user_data = user_chord_data()
        .write()
        .unwrap_or_else(|e| e.into_inner());
    let mut updated_data = user_data.clone();
    let mut voicings = if replace_all {
        Vec::new()
    } else {
        existing_voicings
    };
    voicings.push(voicing);
    updated_data.insert(name.clone(), voicings);
    write_user_chord_data(&updated_data)?;
    *user_data = updated_data;
    Ok(name)
}

fn user_chord_data() -> &'static RwLock<HashMap<String, Vec<ChordVoicing>>> {
    static DATA: OnceLock<RwLock<HashMap<String, Vec<ChordVoicing>>>> = OnceLock::new();
    DATA.get_or_init(|| {
        let path = user_chord_data_path();
        let data = fs::read_to_string(path)
            .ok()
            .and_then(|content| parse_complete_chord_data(&content))
            .unwrap_or_default();
        RwLock::new(data)
    })
}

fn user_chord_data_path() -> PathBuf {
    if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()) {
        return PathBuf::from(xdg).join("music_scroller").join("user_chords.json");
    }
    if let Some(home) = std::env::var_os("HOME").filter(|v| !v.is_empty()) {
        return PathBuf::from(home)
            .join(".config")
            .join("music_scroller")
            .join("user_chords.json");
    }
    PathBuf::from(".music_scroller_user_chords.json")
}

fn serialize_chord_data(data: &HashMap<String, Vec<ChordVoicing>>) -> String {
    let mut names: Vec<&String> = data.keys().collect();
    names.sort();
    let mut out = String::from("{");
    for (idx, name) in names.iter().enumerate() {
        if idx > 0 { out.push(','); }
        out.push('"');
        out.push_str(&name.replace('\\', "\\\\").replace('"', "\\\""));
        out.push_str("\":[");
        for (v_idx, voicing) in data[*name].iter().enumerate() {
            if v_idx > 0 { out.push(','); }
            out.push_str("{\"positions\":[");
            for i in 0..6 {
                if i > 0 { out.push(','); }
                let fret = if voicing.frets[i] < 0 { "x".to_string() } else { voicing.frets[i].to_string() };
                out.push('"'); out.push_str(&fret); out.push('"');
            }
            out.push_str("],\"fingerings\":[[");
            for i in 0..6 {
                if i > 0 { out.push(','); }
                out.push('"');
                out.push_str(&voicing.fingers[i].unwrap_or(0).to_string());
                out.push('"');
            }
            out.push_str("]]}");
        }
        out.push(']');
    }
    out.push('}');
    out
}

fn normalize_note_spelling(note: &str) -> String {
    note.replace('♯', "#").replace('♭', "b")
}

fn pitch_spelling(pitch: u8, original: &str) -> String {
    let normalized = normalize_note_spelling(original);
    if parse_note(&normalized).is_some_and(|(p, n)| p == pitch && n == normalized.len()) {
        return normalized;
    }
    ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"]
        [pitch as usize]
        .to_string()
}

fn complete_chord_data() -> &'static HashMap<String, Vec<ChordVoicing>> {
    static DATA: OnceLock<HashMap<String, Vec<ChordVoicing>>> = OnceLock::new();
    DATA.get_or_init(|| {
        parse_complete_chord_data(COMPLETE_CHORD_DATA)
            .expect("chords.complete.json must contain valid six-string voicings")
    })
}

fn parse_complete_chord_data(source: &str) -> Option<HashMap<String, Vec<ChordVoicing>>> {
    let mut json = JsonCursor { bytes: source.as_bytes(), pos: 0 };
    json.expect(b'{')?;
    let mut chords = HashMap::new();
    loop {
        json.skip_ws();
        if json.consume(b'}') { break; }
        if !chords.is_empty() { json.expect(b',')?; }
        let name = json.string()?;
        json.expect(b':')?;
        json.expect(b'[')?;
        let mut voicings = Vec::new();
        loop {
            json.skip_ws();
            if json.consume(b']') { break; }
            if !voicings.is_empty() { json.expect(b',')?; }
            json.expect(b'{')?;
            if json.string()?.as_str() != "positions" { return None; }
            json.expect(b':')?;
            let positions = json.string_array()?;
            json.expect(b',')?;
            if json.string()?.as_str() != "fingerings" { return None; }
            json.expect(b':')?;
            json.expect(b'[')?;
            let fingers = json.string_array()?;
            json.expect(b']')?;
            json.expect(b'}')?;
            if positions.len() != 6 || fingers.len() != 6 { return None; }
            let mut frets = [-1i8; 6];
            let mut finger_numbers = [None; 6];
            for i in 0..6 {
                frets[i] = if positions[i].eq_ignore_ascii_case("x") {
                    -1
                } else {
                    positions[i].parse::<i8>().ok()?
                };
                let finger = fingers[i].parse::<u8>().ok()?;
                if finger > 0 { finger_numbers[i] = Some(finger); }
            }
            voicings.push(ChordVoicing::new(frets, finger_numbers, None));
        }
        chords.insert(name, voicings);
    }
    json.skip_ws();
    (json.pos == json.bytes.len()).then_some(chords)
}

struct JsonCursor<'a> { bytes: &'a [u8], pos: usize }

impl JsonCursor<'_> {
    fn skip_ws(&mut self) {
        while self.bytes.get(self.pos).is_some_and(u8::is_ascii_whitespace) { self.pos += 1; }
    }
    fn consume(&mut self, byte: u8) -> bool {
        self.skip_ws();
        if self.bytes.get(self.pos) == Some(&byte) { self.pos += 1; true } else { false }
    }
    fn expect(&mut self, byte: u8) -> Option<()> { self.consume(byte).then_some(()) }
    fn string(&mut self) -> Option<String> {
        self.skip_ws();
        if self.bytes.get(self.pos) != Some(&b'"') { return None; }
        self.pos += 1;
        let start = self.pos;
        let mut out: Option<Vec<u8>> = None;
        while let Some(&b) = self.bytes.get(self.pos) {
            match b {
                b'"' => {
                    let value = match out {
                        None => std::str::from_utf8(&self.bytes[start..self.pos]).ok()?.to_string(),
                        Some(bytes) => String::from_utf8(bytes).ok()?,
                    };
                    self.pos += 1;
                    return Some(value);
                }
                b'\\' => {
                    let buf = out.get_or_insert_with(|| self.bytes[start..self.pos].to_vec());
                    self.pos += 1;
                    let esc = *self.bytes.get(self.pos)?;
                    match esc {
                        b'"' => buf.push(b'"'),
                        b'\\' => buf.push(b'\\'),
                        b'/' => buf.push(b'/'),
                        b'b' => buf.push(0x08),
                        b'f' => buf.push(0x0C),
                        b'n' => buf.push(b'\n'),
                        b'r' => buf.push(b'\r'),
                        b't' => buf.push(b'\t'),
                        _ => return None,
                    }
                    self.pos += 1;
                }
                _ => {
                    if let Some(buf) = out.as_mut() {
                        buf.push(b);
                    }
                    self.pos += 1;
                }
            }
        }
        None
    }
    fn string_array(&mut self) -> Option<Vec<String>> {
        self.expect(b'[')?;
        let mut values = Vec::new();
        loop {
            self.skip_ws();
            if self.consume(b']') { return Some(values); }
            if !values.is_empty() { self.expect(b',')?; }
            values.push(self.string()?);
        }
    }
}

/// Returns the sidecar path storing selected chord variants for a song (e.g. `song.txt.chords`).
pub fn chord_variants_sidecar_path(song_path: &Path) -> PathBuf {
    let mut file_name = song_path
        .file_name()
        .map(|s| s.to_os_string())
        .unwrap_or_default();
    file_name.push(".chords");
    match song_path.parent() {
        Some(parent) => parent.join(file_name),
        None => PathBuf::from(file_name),
    }
}

/// Loads saved chord variant signatures (`chord_name -> "-1,-1,0,2,3,2"`).
pub fn load_chord_variants(song_path: &Path) -> HashMap<String, String> {
    let sidecar = chord_variants_sidecar_path(song_path);
    let Ok(content) = fs::read_to_string(sidecar) else {
        return HashMap::new();
    };
    parse_chord_variants(&content)
}

pub fn parse_chord_variants(content: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if let Some((chord, sig)) = trimmed.split_once('=') {
            let k = chord.trim();
            let v = sig.trim();
            if !k.is_empty() && !v.is_empty() {
                map.insert(k.to_string(), v.to_string());
            }
        }
    }
    map
}

pub fn serialize_chord_variants(selections: &HashMap<String, String>) -> String {
    if selections.is_empty() {
        return String::new();
    }
    let mut keys: Vec<&String> = selections.keys().collect();
    keys.sort();
    let mut out = String::from("# music_scroller chord variants v1\n");
    for k in keys {
        out.push_str(&format!("{}={}\n", k, selections[k]));
    }
    out
}

/// Saves selected chord variant signatures to `song.txt.chords`. Removes the file if empty.
pub fn save_chord_variants(
    song_path: &Path,
    selections: &HashMap<String, String>,
) -> std::io::Result<()> {
    let sidecar = chord_variants_sidecar_path(song_path);
    let serialized = serialize_chord_variants(selections);
    if serialized.is_empty() {
        if sidecar.exists() {
            fs::remove_file(sidecar)?;
        }
        return Ok(());
    }
    fs::write(sidecar, serialized)
}

/// Computes the `.jpg` export path next to the open song `.txt` file,
/// falling back to `<app_dir>/songs/chords.jpg` when no song file is open.
pub fn chord_export_path(app_dir: &Path, song_path: Option<&Path>) -> PathBuf {
    let stem = song_path
        .and_then(|p| p.file_stem())
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("chords");
    let target_dir = song_path
        .and_then(|p| p.parent())
        .filter(|d| !d.as_os_str().is_empty())
        .map(Path::to_path_buf)
        .unwrap_or_else(|| app_dir.join("songs"));
    target_dir.join(format!("{}.jpg", stem))
}

fn draw_centered_text(cr: &cairo::Context, text: &str, cx: f64, cy: f64) {
    if let Ok(ext) = cr.text_extents(text) {
        let x = cx - (ext.width() / 2.0 + ext.x_bearing());
        let y = cy - (ext.height() / 2.0 + ext.y_bearing());
        cr.move_to(x, y);
        let _ = cr.show_text(text);
    }
}

fn draw_rounded_rect(cr: &cairo::Context, x: f64, y: f64, w: f64, h: f64, r: f64) {
    let r = r.min(w / 2.0).min(h / 2.0);
    cr.new_sub_path();
    cr.arc(x + w - r, y + r, r, -PI / 2.0, 0.0);
    cr.arc(x + w - r, y + h - r, r, 0.0, PI / 2.0);
    cr.arc(x + r, y + h - r, r, PI / 2.0, PI);
    cr.arc(x + r, y + r, r, PI, 3.0 * PI / 2.0);
    cr.close_path();
}

/// Draws a single chord diagram card modeled directly after `Chord_Sample.png`.
/// Strings run left-to-right: low E (6th) -> A -> D -> G -> B -> high E (1st).
pub fn draw_chord_card(
    cr: &cairo::Context,
    chord_name: &str,
    voicing: Option<&ChordVoicing>,
    width: f64,
    height: f64,
) {
    // Normalize coordinate space to Chord_Sample.png's 427 x 617 proportions
    const MODEL_W: f64 = 427.0;
    const MODEL_H: f64 = 617.0;
    let _ = cr.save();
    cr.scale(width / MODEL_W, height / MODEL_H);

    // Card background
    cr.set_source_rgb(1.0, 1.0, 1.0);
    cr.rectangle(0.0, 0.0, MODEL_W, MODEL_H);
    let _ = cr.fill();

    // Outer thin dark border frame
    cr.set_source_rgb(0.08, 0.11, 0.16);
    cr.set_line_width(2.0);
    cr.rectangle(1.0, 1.0, MODEL_W - 2.0, MODEL_H - 2.0);
    let _ = cr.stroke();

    // Title header (e.g. "D Major")
    let title = chord_display_name(chord_name);
    cr.select_font_face("Sans", cairo::FontSlant::Normal, cairo::FontWeight::Bold);
    let mut title_size = 34.0;
    cr.set_font_size(title_size);
    while title_size > 20.0 {
        if let Ok(ext) = cr.text_extents(&title) {
            if ext.width() <= MODEL_W - 44.0 {
                break;
            }
        }
        title_size -= 2.0;
        cr.set_font_size(title_size);
    }
    cr.set_source_rgb(0.07, 0.11, 0.17);
    draw_centered_text(cr, &title, MODEL_W / 2.0, 38.0);

    // Divider line beneath header
    cr.set_source_rgb(0.79, 0.82, 0.86);
    cr.set_line_width(2.0);
    cr.move_to(20.0, 64.0);
    cr.line_to(MODEL_W - 20.0, 64.0);
    let _ = cr.stroke();

    // Fretboard grid geometry matching Chord_Sample.png
    let grid_left = 64.0;
    let grid_right = 363.0;
    let grid_top = 221.0;
    let grid_bottom = 540.0;
    let grid_w = grid_right - grid_left;
    let grid_h = grid_bottom - grid_top;
    let string_gap = grid_w / 5.0;
    let fret_gap = grid_h / FRET_ROWS as f64;

    let Some(v) = voicing else {
        cr.select_font_face("Sans", cairo::FontSlant::Normal, cairo::FontWeight::Normal);
        cr.set_font_size(22.0);
        cr.set_source_rgb(0.45, 0.48, 0.54);
        draw_centered_text(cr, "No diagram", MODEL_W / 2.0, (grid_top + grid_bottom) / 2.0 - 16.0);
        draw_centered_text(cr, "available", MODEL_W / 2.0, (grid_top + grid_bottom) / 2.0 + 16.0);
        let _ = cr.restore();
        return;
    };

    let base_fret = v.base_fret();

    // Vertical string lines (low E on left -> high E on right)
    cr.set_source_rgb(0.09, 0.13, 0.20);
    cr.set_line_width(2.0);
    for s in 0..6 {
        let x = grid_left + s as f64 * string_gap;
        cr.move_to(x, grid_top);
        cr.line_to(x, grid_bottom);
        let _ = cr.stroke();
    }

    // Horizontal fret lines
    for f in 0..=FRET_ROWS {
        let y = grid_top + f as f64 * fret_gap;
        if f == 0 && base_fret == 1 {
            // Thick nut bar at 1st fret
            cr.set_line_width(5.5);
            cr.move_to(grid_left - 1.0, y);
            cr.line_to(grid_right + 1.0, y);
            let _ = cr.stroke();
        } else {
            cr.set_line_width(2.0);
            cr.move_to(grid_left, y);
            cr.line_to(grid_right, y);
            let _ = cr.stroke();
        }
    }

    // Fret position label when shifted above the 1st fret (e.g. "3fr")
    if base_fret > 1 {
        cr.select_font_face("Sans", cairo::FontSlant::Normal, cairo::FontWeight::Bold);
        cr.set_font_size(20.0);
        cr.set_source_rgb(0.09, 0.13, 0.20);
        let label = format!("{}fr", base_fret);
        draw_centered_text(cr, &label, 31.0, grid_top + fret_gap * 0.5);
    }

    // Muted (X) and Open (O) symbols above the nut
    let marker_y = 183.0;
    cr.set_source_rgb(0.0, 0.0, 0.0);
    for s in 0..6 {
        let x = grid_left + s as f64 * string_gap;
        match v.frets[s] {
            f if f < 0 => {
                // Bold X
                let arm = 7.5;
                cr.set_line_width(3.4);
                cr.move_to(x - arm, marker_y - arm);
                cr.line_to(x + arm, marker_y + arm);
                cr.move_to(x + arm, marker_y - arm);
                cr.line_to(x - arm, marker_y + arm);
                let _ = cr.stroke();
            }
            0 => {
                // Hollow O circle
                cr.set_line_width(2.5);
                cr.arc(x, marker_y, 10.5, 0.0, 2.0 * PI);
                let _ = cr.stroke();
            }
            _ => {}
        }
    }

    // Barre pill (if present and visible in the 5-row window)
    let dot_r = 20.5;
    if let Some(barre) = v.barre {
        let rel = barre.fret as i32 - base_fret as i32 + 1;
        if (1..=FRET_ROWS as i32).contains(&rel) {
            let cy = grid_top + (rel as f64 - 0.5) * fret_gap;
            let x1 = grid_left + barre.from_string as f64 * string_gap - dot_r;
            let x2 = grid_left + barre.to_string as f64 * string_gap + dot_r;
            cr.set_source_rgb(0.0, 0.0, 0.0);
            draw_rounded_rect(cr, x1, cy - dot_r * 0.85, x2 - x1, dot_r * 1.7, dot_r * 0.85);
            let _ = cr.fill();

            // White barre finger number centered at the left end of the barre
            cr.set_source_rgb(1.0, 1.0, 1.0);
            cr.select_font_face("Sans", cairo::FontSlant::Normal, cairo::FontWeight::Bold);
            cr.set_font_size(20.0);
            let bx = grid_left + barre.from_string as f64 * string_gap;
            draw_centered_text(cr, &barre.finger.to_string(), bx, cy);
        }
    }

    // Solid black finger dots with white finger numbers
    cr.select_font_face("Sans", cairo::FontSlant::Normal, cairo::FontWeight::Bold);
    cr.set_font_size(20.0);
    for s in 0..6 {
        let fret = v.frets[s];
        if fret <= 0 {
            continue;
        }
        // Skip drawing an individual dot for strings already covered by the barre at the exact same fret
        if let Some(barre) = v.barre {
            if fret == barre.fret as i8 && s >= barre.from_string && s <= barre.to_string {
                continue;
            }
        }
        let rel = fret as i32 - base_fret as i32 + 1;
        if !(1..=FRET_ROWS as i32).contains(&rel) {
            continue;
        }
        let cx = grid_left + s as f64 * string_gap;
        let cy = grid_top + (rel as f64 - 0.5) * fret_gap;

        cr.set_source_rgb(0.0, 0.0, 0.0);
        cr.arc(cx, cy, dot_r, 0.0, 2.0 * PI);
        let _ = cr.fill();

        if let Some(finger) = v.fingers[s] {
            cr.set_source_rgb(1.0, 1.0, 1.0);
            draw_centered_text(cr, &finger.to_string(), cx, cy);
        }
    }

    // Bottom summary row aligned under each string: X, O, or finger number
    let bottom_label_y = 571.0;
    cr.select_font_face("Sans", cairo::FontSlant::Normal, cairo::FontWeight::Bold);
    cr.set_font_size(19.0);
    cr.set_source_rgb(0.11, 0.16, 0.24);
    for s in 0..6 {
        let cx = grid_left + s as f64 * string_gap;
        let label = match v.frets[s] {
            f if f < 0 => "X".to_string(),
            0 => "O".to_string(),
            _ => v.fingers[s]
                .map(|fg| fg.to_string())
                .unwrap_or_else(|| v.frets[s].to_string()),
        };
        draw_centered_text(cr, &label, cx, bottom_label_y);
    }

    let _ = cr.restore();
}

/// Draws a compact fretboard-only preview for the interactive chord editor dialog.
/// Strings are centered inside six equal columns of `EDITOR_STRING_COL_WIDTH` starting at
/// `EDITOR_GRID_SIDE_MARGIN` so dropdown widgets above and below line up with each string.
pub fn draw_chord_editor_fretboard(
    cr: &cairo::Context,
    voicing: &ChordVoicing,
    width: f64,
    height: f64,
) {
    let model_w = EDITOR_DIAGRAM_WIDTH as f64;
    let model_h = EDITOR_DIAGRAM_HEIGHT as f64;
    let _ = cr.save();
    cr.scale(width / model_w, height / model_h);

    // Card background
    cr.set_source_rgb(1.0, 1.0, 1.0);
    cr.rectangle(0.0, 0.0, model_w, model_h);
    let _ = cr.fill();

    // Outer thin border
    cr.set_source_rgb(0.08, 0.11, 0.16);
    cr.set_line_width(1.5);
    cr.rectangle(0.75, 0.75, model_w - 1.5, model_h - 1.5);
    let _ = cr.stroke();

    let string_gap = EDITOR_STRING_COL_WIDTH as f64;
    let grid_left = EDITOR_GRID_SIDE_MARGIN as f64 + string_gap / 2.0;
    let grid_right = grid_left + 5.0 * string_gap;
    let grid_top = 22.0;
    let grid_bottom = model_h - 22.0;
    let fret_gap = (grid_bottom - grid_top) / FRET_ROWS as f64;
    let base_fret = voicing.base_fret();

    // Vertical string lines (low E on left -> high E on right)
    cr.set_source_rgb(0.09, 0.13, 0.20);
    cr.set_line_width(2.0);
    for s in 0..6 {
        let x = grid_left + s as f64 * string_gap;
        cr.move_to(x, grid_top);
        cr.line_to(x, grid_bottom);
        let _ = cr.stroke();
    }

    // Horizontal fret lines
    for f in 0..=FRET_ROWS {
        let y = grid_top + f as f64 * fret_gap;
        if f == 0 && base_fret == 1 {
            cr.set_line_width(5.5);
            cr.move_to(grid_left - 1.0, y);
            cr.line_to(grid_right + 1.0, y);
            let _ = cr.stroke();
        } else {
            cr.set_line_width(2.0);
            cr.move_to(grid_left, y);
            cr.line_to(grid_right, y);
            let _ = cr.stroke();
        }
    }

    // Fret position label when shifted above the 1st fret (e.g. "3fr")
    if base_fret > 1 {
        cr.select_font_face("Sans", cairo::FontSlant::Normal, cairo::FontWeight::Bold);
        cr.set_font_size(17.0);
        cr.set_source_rgb(0.09, 0.13, 0.20);
        let label = format!("{}fr", base_fret);
        draw_centered_text(cr, &label, grid_left / 2.0, grid_top + fret_gap * 0.5);
    }

    let dot_r = 16.5;
    if let Some(barre) = voicing.barre {
        let rel = barre.fret as i32 - base_fret as i32 + 1;
        if (1..=FRET_ROWS as i32).contains(&rel) {
            let cy = grid_top + (rel as f64 - 0.5) * fret_gap;
            let x1 = grid_left + barre.from_string as f64 * string_gap - dot_r;
            let x2 = grid_left + barre.to_string as f64 * string_gap + dot_r;
            cr.set_source_rgb(0.0, 0.0, 0.0);
            draw_rounded_rect(cr, x1, cy - dot_r * 0.85, x2 - x1, dot_r * 1.7, dot_r * 0.85);
            let _ = cr.fill();

            cr.set_source_rgb(1.0, 1.0, 1.0);
            cr.select_font_face("Sans", cairo::FontSlant::Normal, cairo::FontWeight::Bold);
            cr.set_font_size(17.0);
            let bx = grid_left + barre.from_string as f64 * string_gap;
            draw_centered_text(cr, &barre.finger.to_string(), bx, cy);
        }
    }

    // Finger dots with optional finger numbers
    cr.select_font_face("Sans", cairo::FontSlant::Normal, cairo::FontWeight::Bold);
    cr.set_font_size(17.0);
    for s in 0..6 {
        let fret = voicing.frets[s];
        if fret <= 0 {
            continue;
        }
        if let Some(barre) = voicing.barre {
            if fret == barre.fret as i8 && s >= barre.from_string && s <= barre.to_string {
                continue;
            }
        }
        let rel = fret as i32 - base_fret as i32 + 1;
        if !(1..=FRET_ROWS as i32).contains(&rel) {
            continue;
        }
        let cx = grid_left + s as f64 * string_gap;
        let cy = grid_top + (rel as f64 - 0.5) * fret_gap;

        cr.set_source_rgb(0.0, 0.0, 0.0);
        cr.arc(cx, cy, dot_r, 0.0, 2.0 * PI);
        let _ = cr.fill();

        if let Some(finger) = voicing.fingers[s] {
            cr.set_source_rgb(1.0, 1.0, 1.0);
            draw_centered_text(cr, &finger.to_string(), cx, cy);
        }
    }

    let _ = cr.restore();
}

fn save_surface_to_jpeg(
    surface: &mut cairo::ImageSurface,
    img_w: i32,
    img_h: i32,
    output_path: &Path,
) -> Result<(), String> {
    surface.flush();
    let stride = surface.stride() as usize;
    let data = surface
        .data()
        .map_err(|e| format!("Failed to read rendered pixel data: {}", e))?;

    // Convert Cairo ARGB32 (native-endian 0xAARRGGBB) to packed RGB24 for JPEG encoding.
    let mut rgb = Vec::with_capacity((img_w * img_h * 3) as usize);
    for y in 0..img_h as usize {
        let row_start = y * stride;
        for x in 0..img_w as usize {
            let off = row_start + x * 4;
            let pixel = u32::from_ne_bytes([data[off], data[off + 1], data[off + 2], data[off + 3]]);
            let r = ((pixel >> 16) & 0xFF) as u8;
            let g = ((pixel >> 8) & 0xFF) as u8;
            let b = (pixel & 0xFF) as u8;
            rgb.push(r);
            rgb.push(g);
            rgb.push(b);
        }
    }

    if let Some(parent) = output_path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("Failed to create output directory {:?}: {}", parent, e))?;
        }
    }

    let bytes = glib::Bytes::from_owned(rgb);
    let pixbuf = Pixbuf::from_bytes(
        &bytes,
        Colorspace::Rgb,
        false,
        8,
        img_w,
        img_h,
        img_w * 3,
    );
    pixbuf
        .savev(output_path, "jpeg", &[("quality", "95")])
        .map_err(|e| format!("Failed to save JPEG {:?}: {}", output_path, e))?;

    Ok(())
}

/// Returns the cached filename for a single chord variant, e.g. `D_V_1.jpg` or `F#m_V_3.jpg`.
/// Path separators (such as `/` in `D/F#`) are replaced with `_`.
pub fn chord_cache_filename(chord_name: &str, variant_index_0based: usize) -> String {
    let safe: String = chord_name
        .trim()
        .chars()
        .map(|c| match c {
            '/' | '\\' | '\0' => '_',
            other => other,
        })
        .collect();
    format!("{}_V_{}.jpg", safe, variant_index_0based + 1)
}

/// Returns `<app_dir>/chords/<chord>_V_<n>.jpg` for the given chord and 0-based variant index.
pub fn chord_cache_path(app_dir: &Path, chord_name: &str, variant_index_0based: usize) -> PathBuf {
    app_dir
        .join("chords")
        .join(chord_cache_filename(chord_name, variant_index_0based))
}

/// Resolves the selected variant index (0-based) and voicing for `chord_name`,
/// falling back to the default variant closest to the 1st fret (index 0).
pub fn resolve_chord_variant(
    chord_name: &str,
    saved_selections: &HashMap<String, String>,
) -> (usize, Option<ChordVoicing>) {
    let voicings = get_chord_voicings(chord_name);
    if voicings.is_empty() {
        return (0, None);
    }
    let idx = saved_selections
        .get(chord_name)
        .and_then(|sig| voicings.iter().position(|v| v.signature() == *sig))
        .unwrap_or(0);
    let voicing = voicings.get(idx).cloned();
    (idx, voicing)
}

/// Writes the selected voicing to `<app_dir>/chords/<chord>_V_<n>.jpg`.
pub fn ensure_chord_variant_jpeg(
    app_dir: &Path,
    chord_name: &str,
    variant_index_0based: usize,
    voicing: Option<&ChordVoicing>,
) -> Result<PathBuf, String> {
    let path = chord_cache_path(app_dir, chord_name, variant_index_0based);
    let img_w = EXPORT_CARD_WIDTH;
    let img_h = EXPORT_CARD_HEIGHT;
    let mut surface = cairo::ImageSurface::create(cairo::Format::ARgb32, img_w, img_h)
        .map_err(|e| format!("Failed to create image surface: {}", e))?;

    {
        let cr = cairo::Context::new(&surface)
            .map_err(|e| format!("Failed to create drawing context: {}", e))?;
        draw_chord_card(&cr, chord_name, voicing, img_w as f64, img_h as f64);
    }

    save_surface_to_jpeg(&mut surface, img_w, img_h, &path)?;
    Ok(path)
}

/// Computes `(left, top)` overlay margins for a hover popup positioned above or below the pointer,
/// depending on available vertical real estate, and clamped horizontally within the container.
pub fn compute_hover_popup_position(
    pointer_x: f64,
    pointer_y: f64,
    area_w: f64,
    area_h: f64,
    popup_w: f64,
    popup_h: f64,
) -> (i32, i32) {
    let pad = 8.0;
    let gap = 14.0;

    let space_below = area_h - pointer_y - gap - pad;
    let space_above = pointer_y - gap - pad;

    let top = if space_below >= popup_h {
        pointer_y + gap
    } else if space_above >= popup_h {
        pointer_y - gap - popup_h
    } else if space_below >= space_above {
        (area_h - popup_h - pad).max(pad)
    } else {
        pad
    };

    let max_left = (area_w - popup_w - pad).max(pad);
    let left = (pointer_x - popup_w / 2.0).clamp(pad, max_left);

    (left.round() as i32, top.round() as i32)
}

/// Renders all chords into a grid (maximum 6 per row) and saves to a JPEG file.
pub fn export_chords_jpeg(
    chords: &[(String, Option<ChordVoicing>)],
    output_path: &Path,
) -> Result<(), String> {
    if chords.is_empty() {
        return Err("No chords found to export.".to_string());
    }

    let cols = chords.len().min(GRID_COLUMNS);
    let rows = (chords.len() + GRID_COLUMNS - 1) / GRID_COLUMNS;

    let img_w = EXPORT_PADDING * 2
        + cols as i32 * EXPORT_CARD_WIDTH
        + (cols.saturating_sub(1)) as i32 * EXPORT_GAP;
    let img_h = EXPORT_PADDING * 2
        + rows as i32 * EXPORT_CARD_HEIGHT
        + (rows.saturating_sub(1)) as i32 * EXPORT_GAP;

    let mut surface = cairo::ImageSurface::create(cairo::Format::ARgb32, img_w, img_h)
        .map_err(|e| format!("Failed to create image surface: {}", e))?;

    {
        let cr = cairo::Context::new(&surface)
            .map_err(|e| format!("Failed to create drawing context: {}", e))?;

        // Crisp white canvas background
        cr.set_source_rgb(1.0, 1.0, 1.0);
        cr.paint().map_err(|e| format!("Failed to paint background: {}", e))?;

        for (idx, (name, voicing)) in chords.iter().enumerate() {
            let col = idx % GRID_COLUMNS;
            let row = idx / GRID_COLUMNS;
            let x = EXPORT_PADDING + col as i32 * (EXPORT_CARD_WIDTH + EXPORT_GAP);
            let y = EXPORT_PADDING + row as i32 * (EXPORT_CARD_HEIGHT + EXPORT_GAP);

            cr.save().map_err(|e| format!("Cairo save failed: {}", e))?;
            cr.translate(x as f64, y as f64);
            draw_chord_card(
                &cr,
                name,
                voicing.as_ref(),
                EXPORT_CARD_WIDTH as f64,
                EXPORT_CARD_HEIGHT as f64,
            );
            cr.restore().map_err(|e| format!("Cairo restore failed: {}", e))?;
        }
    }

    save_surface_to_jpeg(&mut surface, img_w, img_h, output_path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_d_major_default_matches_sample() {
        let voicings = get_chord_voicings("D");
        assert!(!voicings.is_empty());
        let first = &voicings[0];
        assert_eq!(first.frets, [-1, -1, 0, 2, 3, 2]);
        assert_eq!(
            first.fingers,
            [None, None, None, Some(1), Some(3), Some(2)]
        );
        assert_eq!(first.base_fret(), 1);
    }

    #[test]
    fn test_em9_has_multiple_valid_voicings() {
        let voicings = get_chord_voicings("Em9");
        assert!(
            voicings.len() >= 6,
            "Expected at least 6 Em9 voicings, got {}",
            voicings.len()
        );
        assert_eq!(voicings[0].base_fret(), 1);

        let allowed: HashSet<u8> = [4, 7, 11, 2, 6].into_iter().collect(); // E, G, B, D, F#
        for v in &voicings {
            for (s, &f) in v.frets.iter().enumerate() {
                if f >= 0 {
                    let pitch = (OPEN_STRING_PITCHES[s] + f as u8) % 12;
                    assert!(
                        allowed.contains(&pitch),
                        "Em9 voicing {:?} has non-chord pitch {} on string {}",
                        v.frets,
                        pitch,
                        s
                    );
                }
            }
        }
        let frets: Vec<[i8; 6]> = voicings.iter().map(|v| v.frets).collect();
        for expected in [
            [0, 2, 0, 0, 0, 2],
            [0, 2, 0, 0, 3, 2],
            [0, 2, 2, 0, 3, 2],
            [0, 2, 4, 0, 3, 0],
            [-1, 7, 5, 7, 7, -1],
        ] {
            assert!(
                frets.contains(&expected),
                "Missing Em9 voicing {:?} in {:?}",
                expected,
                frets
            );
        }
    }

    #[test]
    fn test_all_song_chords_have_valid_voicings() {
        let chords = [
            "A", "A7", "Am", "B7", "Bb", "Bm", "C", "D", "D/B", "D/C#", "D/F#", "D6", "D7", "Dm",
            "E7", "Em", "Em7", "F", "F#m", "F#m7", "FM7", "Fmaj7", "G", "G7",
        ];
        for chord in chords {
            let voicings = get_chord_voicings(chord);
            assert!(!voicings.is_empty(), "Missing voicing for {}", chord);

            // Verify every sounded note belongs to the chord tones and slash bass matches
            let parsed = parse_chord_symbol(chord).unwrap();
            let mut allowed: HashSet<u8> = parsed
                .quality
                .intervals()
                .iter()
                .map(|&iv| (parsed.root + iv) % 12)
                .collect();
            if let Some(bass) = parsed.bass {
                allowed.insert(bass);
            }
            for v in &voicings {
                let mut lowest_pitch = None;
                for (s, &f) in v.frets.iter().enumerate() {
                    if f >= 0 {
                        let pitch = (OPEN_STRING_PITCHES[s] + f as u8) % 12;
                        assert!(
                            allowed.contains(&pitch),
                            "Chord {} voicing {:?} has non-chord pitch {} on string {}",
                            chord,
                            v.frets,
                            pitch,
                            s
                        );
                        if lowest_pitch.is_none() {
                            lowest_pitch = Some(pitch);
                        }
                    }
                }
                if let Some(bass) = parsed.bass {
                    assert_eq!(
                        lowest_pitch,
                        Some(bass),
                        "Slash chord {} voicing {:?} has wrong bass {:?}",
                        chord,
                        v.frets,
                        lowest_pitch
                    );
                }
            }
        }
    }

    #[test]
    fn test_default_variants_closest_to_first_fret() {
        for chord in ["C", "D", "E", "F", "G", "A", "B", "Am", "Bm", "Em", "F#m", "Bb"] {
            let voicings = get_chord_voicings(chord);
            assert!(voicings.len() >= 2, "Expected multiple variants for {}", chord);
            for w in voicings.windows(2) {
                assert!(
                    w[0].base_fret() <= w[1].base_fret(),
                    "Variants for {} not sorted closest-to-first-fret: {:?} before {:?}",
                    chord,
                    w[0].frets,
                    w[1].frets
                );
            }
        }
    }

    #[test]
    fn test_display_names() {
        assert_eq!(chord_display_name("D"), "D Major");
        assert_eq!(chord_display_name("Bb"), "Bb Major");
        assert_eq!(chord_display_name("Em"), "E Minor");
        assert_eq!(chord_display_name("F#m"), "F# Minor");
        assert_eq!(chord_display_name("Em7"), "Em7");
        assert_eq!(chord_display_name("D/F#"), "D/F#");
        assert_eq!(chord_display_name("Fmaj7"), "Fmaj7");
    }

    #[test]
    fn test_variant_sidecar_roundtrip() {
        let dir = std::env::temp_dir().join("music_scroller_chords_sidecar_test");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let song = dir.join("song.txt");
        let sidecar = chord_variants_sidecar_path(&song);

        let mut selections = HashMap::new();
        selections.insert("D".to_string(), "-1,-1,0,2,3,2".to_string());
        selections.insert("G".to_string(), "3,2,0,0,3,3".to_string());

        save_chord_variants(&song, &selections).unwrap();
        assert!(sidecar.exists());
        assert_eq!(load_chord_variants(&song), selections);

        save_chord_variants(&song, &HashMap::new()).unwrap();
        assert!(!sidecar.exists());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_chord_export_path() {
        let app_dir = Path::new("/home/mike/music_scroller");
        assert_eq!(
            chord_export_path(app_dir, Some(Path::new("/home/mike/music_scroller/songs/Play/play.txt"))),
            PathBuf::from("/home/mike/music_scroller/songs/Play/play.jpg")
        );
        assert_eq!(
            chord_export_path(app_dir, Some(Path::new("/home/mike/music_scroller/songs/free_zac_brown.txt"))),
            PathBuf::from("/home/mike/music_scroller/songs/free_zac_brown.jpg")
        );
        assert_eq!(
            chord_export_path(app_dir, None),
            PathBuf::from("/home/mike/music_scroller/songs/chords.jpg")
        );
    }

    #[test]
    fn test_export_chords_jpeg_writes_valid_file() {
        let dir = std::env::temp_dir().join("music_scroller_jpeg_export_test");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let out = dir.join("test_chords.jpg");

        let chords = vec![
            ("D".to_string(), get_chord_voicings("D").into_iter().next()),
            ("G".to_string(), get_chord_voicings("G").into_iter().next()),
            ("Em7".to_string(), get_chord_voicings("Em7").into_iter().next()),
            ("F#m7".to_string(), get_chord_voicings("F#m7").into_iter().next()),
            ("D/F#".to_string(), get_chord_voicings("D/F#").into_iter().next()),
        ];

        export_chords_jpeg(&chords, &out).unwrap();
        let bytes = fs::read(&out).unwrap();
        assert!(bytes.len() > 1000);
        // JPEG magic bytes FF D8 FF
        assert_eq!(&bytes[0..3], &[0xFF, 0xD8, 0xFF]);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_chord_cache_filename_and_path() {
        assert_eq!(chord_cache_filename("D", 0), "D_V_1.jpg");
        assert_eq!(chord_cache_filename("F#m", 2), "F#m_V_3.jpg");
        assert_eq!(chord_cache_filename("D/F#", 0), "D_F#_V_1.jpg");
        assert_eq!(
            chord_cache_path(Path::new("/home/mike/music_scroller"), "Em9", 1),
            PathBuf::from("/home/mike/music_scroller/chords/Em9_V_2.jpg")
        );
    }

    #[test]
    fn test_format_voicing_inputs_roundtrip() {
        let d_major = ChordVoicing::new(
            [-1, -1, 0, 2, 3, 2],
            [None, None, None, Some(1), Some(3), Some(2)],
            None,
        );
        let (frets, fingers) = format_voicing_inputs(&d_major);
        assert_eq!(frets, "xx0232");
        assert_eq!(fingers, "xx0132");
        assert_eq!(parse_chord_voicing(&frets, &fingers).unwrap(), d_major);

        let high = ChordVoicing::new(
            [-1, -1, 12, 10, 9, 8],
            [None, None, Some(4), Some(3), Some(2), Some(1)],
            None,
        );
        let (h_frets, h_fingers) = format_voicing_inputs(&high);
        assert_eq!(h_frets, "x x 12 10 9 8");
        assert_eq!(h_fingers, "x x 4 3 2 1");
        assert_eq!(parse_chord_voicing(&h_frets, &h_fingers).unwrap(), high);
    }

    #[test]
    fn test_apply_user_chord_update_in_place_and_rename() {
        let v1 = ChordVoicing::new([-1, -1, 0, 2, 3, 2], [None, None, None, Some(1), Some(3), Some(2)], None);
        let v2 = ChordVoicing::new([0, 3, 2, 0, 1, 0], [None, Some(3), Some(2), None, Some(1), None], None);
        let v3 = ChordVoicing::new([0, 3, 2, 0, 0, 0], [None, Some(3), Some(2), None, None, None], None);

        let mut data = HashMap::new();
        data.insert("C3/E".to_string(), vec![v1.clone(), v2.clone()]);

        // Edit second variant in place
        let removed = apply_user_chord_update(&mut data, Vec::new(), "C3/E", "C3/E", 1, v3.clone()).unwrap();
        assert!(!removed);
        assert_eq!(data["C3/E"], vec![v1.clone(), v3.clone()]);

        // Rename first variant out of C3/E into a new chord
        let removed = apply_user_chord_update(&mut data, Vec::new(), "C3/E", "MyD", 0, v1.clone()).unwrap();
        assert!(!removed);
        assert_eq!(data["C3/E"], vec![v3.clone()]);
        assert_eq!(data["MyD"], vec![v1.clone()]);

        // Rename last remaining variant removes original key
        let removed = apply_user_chord_update(&mut data, Vec::new(), "C3/E", "MyC", 0, v3.clone()).unwrap();
        assert!(removed);
        assert!(!data.contains_key("C3/E"));
        assert_eq!(data["MyC"], vec![v3]);

        // Invalid variant index returns an error
        assert!(apply_user_chord_update(&mut data, Vec::new(), "MyD", "MyD", 5, v1).is_err());
    }

    #[test]
    fn test_apply_user_chord_delete() {
        let v1 = ChordVoicing::new([-1, -1, 0, 2, 3, 2], [None, None, None, Some(1), Some(3), Some(2)], None);
        let v2 = ChordVoicing::new([0, 3, 2, 0, 1, 0], [None, Some(3), Some(2), None, Some(1), None], None);

        let mut data = HashMap::new();
        data.insert("Custom1".to_string(), vec![v1.clone(), v2.clone()]);
        data.insert("Custom2".to_string(), vec![v1.clone()]);

        // Delete one variant leaves the remaining variant
        assert!(!apply_user_chord_delete(&mut data, "Custom1", Some(0)).unwrap());
        assert_eq!(data["Custom1"], vec![v2]);

        // Deleting the last remaining variant removes the chord key
        assert!(apply_user_chord_delete(&mut data, "Custom1", Some(0)).unwrap());
        assert!(!data.contains_key("Custom1"));

        // Deleting the entire chord removes it immediately
        assert!(apply_user_chord_delete(&mut data, "Custom2", None).unwrap());
        assert!(!data.contains_key("Custom2"));

        // Deleting missing chord or out-of-range variant errors
        assert!(apply_user_chord_delete(&mut data, "Missing", None).is_err());
        data.insert("Custom3".to_string(), vec![v1]);
        assert!(apply_user_chord_delete(&mut data, "Custom3", Some(2)).is_err());
    }

    #[test]
    fn test_slash_chord_alias_lookup() {
        let expected = get_chord_voicings("Fmaj7/A");
        assert!(!expected.is_empty());
        assert_eq!(get_chord_voicings("FM7/A"), expected);
    }

    #[test]
    fn test_json_cursor_unescapes_strings() {
        let voicing = ChordVoicing::new([-1, -1, 0, 2, 3, 2], [None, None, None, Some(1), Some(3), Some(2)], None);
        let mut data = HashMap::new();
        data.insert("Test\"Chord\\Name".to_string(), vec![voicing.clone()]);
        let serialized = serialize_chord_data(&data);
        let parsed = parse_complete_chord_data(&serialized).expect("escaped chord JSON should parse");
        assert_eq!(parsed.get("Test\"Chord\\Name"), Some(&vec![voicing]));

        // Verify escaped slash and control escapes
        let mut cursor = JsonCursor {
            bytes: br#""a\/b\nc\td""#,
            pos: 0,
        };
        assert_eq!(cursor.string().as_deref(), Some("a/b\nc\td"));

        // Unknown escape is still rejected
        let mut bad_cursor = JsonCursor {
            bytes: br#""bad\qescape""#,
            pos: 0,
        };
        assert_eq!(bad_cursor.string(), None);
    }

    #[test]
    fn test_ensure_chord_variant_jpeg_overwrites_existing_file() {
        let dir = std::env::temp_dir().join("music_scroller_chord_cache_test");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let voicing = get_chord_voicings("D").into_iter().next();
        let path = chord_cache_path(&dir, "D", 0);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, b"stale").unwrap();

        let regenerated = ensure_chord_variant_jpeg(&dir, "D", 0, voicing.as_ref()).unwrap();
        assert_eq!(regenerated, path);
        let bytes = fs::read(&regenerated).unwrap();
        assert!(bytes.len() > 1000);
        assert_eq!(&bytes[0..3], &[0xFF, 0xD8, 0xFF]);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_resolve_chord_variant_default_and_saved() {
        let mut saved = HashMap::new();
        let (idx_default, v_default) = resolve_chord_variant("G", &saved);
        assert_eq!(idx_default, 0);
        assert!(v_default.is_some());

        let voicings = get_chord_voicings("G");
        assert!(voicings.len() >= 2);
        saved.insert("G".to_string(), voicings[1].signature());
        let (idx_saved, v_saved) = resolve_chord_variant("G", &saved);
        assert_eq!(idx_saved, 1);
        assert_eq!(v_saved.as_ref(), Some(&voicings[1]));

        // Unknown saved signature falls back to default index 0
        saved.insert("G".to_string(), "9,9,9,9,9,9".to_string());
        let (idx_fallback, _) = resolve_chord_variant("G", &saved);
        assert_eq!(idx_fallback, 0);
    }

    #[test]
    fn test_compute_hover_popup_position() {
        // Enough room below -> place below pointer
        let (x, y) = compute_hover_popup_position(500.0, 100.0, 1000.0, 700.0, 186.0, 269.0);
        assert_eq!(x, 407);
        assert_eq!(y, 114);

        // Near bottom -> place above pointer
        let (x2, y2) = compute_hover_popup_position(500.0, 600.0, 1000.0, 700.0, 186.0, 269.0);
        assert_eq!(x2, 407);
        assert_eq!(y2, 317);

        // Near right & left edges -> clamp horizontally
        let (xl, _) = compute_hover_popup_position(10.0, 100.0, 1000.0, 700.0, 186.0, 269.0);
        assert_eq!(xl, 8);
        let (xr, _) = compute_hover_popup_position(990.0, 100.0, 1000.0, 700.0, 186.0, 269.0);
        assert_eq!(xr, 806);
    }

    #[test]
    fn test_parse_frets_only() {
        assert_eq!(parse_frets_only("xx0232").unwrap(), [-1, -1, 0, 2, 3, 2]);
        assert_eq!(
            parse_frets_only("x x 12 10 9 8").unwrap(),
            [-1, -1, 12, 10, 9, 8]
        );
        assert_eq!(parse_frets_only("0,2,2,1,0,0").unwrap(), [0, 2, 2, 1, 0, 0]);
        assert!(parse_frets_only("xx023").is_err());
        assert!(parse_frets_only("x x 25 0 0 0").is_err());
    }

    #[test]
    fn test_draw_chord_editor_fretboard_renders() {
        let surface = cairo::ImageSurface::create(
            cairo::Format::ARgb32,
            EDITOR_DIAGRAM_WIDTH,
            EDITOR_DIAGRAM_HEIGHT,
        )
        .unwrap();
        let cr = cairo::Context::new(&surface).unwrap();
        let voicing = ChordVoicing::new(
            [-1, -1, 0, 2, 3, 2],
            [None, None, None, Some(1), Some(3), Some(2)],
            None,
        );
        draw_chord_editor_fretboard(
            &cr,
            &voicing,
            EDITOR_DIAGRAM_WIDTH as f64,
            EDITOR_DIAGRAM_HEIGHT as f64,
        );
    }
}
