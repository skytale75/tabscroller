mod audio;
mod chords;
mod chords_window;
mod formatting;
mod parser;

use audio::{get_audio_duration_seconds, AudioManager};
use chords::{
    compute_hover_popup_position, ensure_chord_variant_jpeg, load_chord_variants,
    resolve_chord_variant, PREVIEW_CARD_HEIGHT, PREVIEW_CARD_WIDTH,
};
use formatting::{
    default_config_path, load_chord_color, load_formatting_sidecar, load_metronome_offset,
    load_metronome_volume, normalize_ranges, rgba_channels_to_hex, save_chord_color,
    save_formatting_sidecar, save_metronome_offset, save_metronome_volume, FormatKind,
    FormatRange,
};
use parser::{
    chord_at_line_column, find_chord_line_byte_ranges, format_seconds_to_time, parse_loop_bounds,
    parse_song_content, parse_time_to_seconds, ScrollEvent,
};

use gtk4::gdk;
use gtk4::gio;
use gtk4::glib;
use gtk4::glib::translate::IntoGlib;
use gtk4::graphene;
use gtk4::pango;
use gtk4::prelude::*;
use gtk4::{
    Align, Application, ApplicationWindow, Box as GtkBox, Button, CheckButton, ColorDialog,
    ColorDialogButton, ContentFit, CssProvider, DropDown, Entry, EventControllerKey,
    EventControllerMotion, FileDialog, FileFilter, Frame, GestureClick, HeaderBar, Label,
    MenuButton, Orientation, Overlay, Picture, Popover, PositionType, PropagationPhase, Scale,
    ScrolledWindow, Separator, SpinButton, TextBuffer, TextIter, TextTag, TextView, TextWindowType,
    ToggleButton, WrapMode,
};
use regex::Regex;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::OnceLock;
use std::time::Duration;

const DEFAULT_TOTAL_TIME_SECONDS: i32 = 180;

#[derive(Clone)]
pub struct Widgets {
    pub window: ApplicationWindow,
    pub text_view: TextView,
    pub text_buffer: TextBuffer,
    pub font_tag: TextTag,
    pub chord_tag: TextTag,
    pub active_section_tag: TextTag,
    pub active_section_range: Rc<Cell<Option<(i32, i32)>>>,
    pub bracket_tag: TextTag,
    pub brace_tag: TextTag,
    pub bold_tag: TextTag,
    pub italic_tag: TextTag,
    pub underline_tag: TextTag,
    pub bold_button: ToggleButton,
    pub italic_button: ToggleButton,
    pub underline_button: ToggleButton,
    pub bold_active: Rc<Cell<bool>>,
    pub italic_active: Rc<Cell<bool>>,
    pub underline_active: Rc<Cell<bool>>,
    pub is_syncing_format_ui: Rc<Cell<bool>>,
    pub suppress_cursor_sync: Rc<Cell<bool>>,
    pub is_loading_file: Rc<Cell<bool>>,
    pub start_stop_button: Button,
    pub prev_section_button: Button,
    pub pause_button: Button,
    pub next_section_button: Button,
    pub rewind_button: Button,
    pub forward_button: Button,
    pub warmup_entry: Entry,
    pub metronome_check: CheckButton,
    pub bpm_entry: Entry,
    pub metronome_offset_spin: SpinButton,
    pub time_entry: Entry,
    pub total_time_entry: Entry,
    pub time_slider: Scale,
    pub loop_check: CheckButton,
    pub loop_start_entry: Entry,
    pub loop_end_entry: Entry,
    pub loop_play_button: Button,
    pub loop_section_check: CheckButton,
    pub loop_break_entry: Entry,
    pub mp3_check: CheckButton,
    pub mp3_path_entry: Entry,
    pub image_path_entry: Entry,
    pub font_size_dropdown: DropDown,
    pub is_updating_total_time: Rc<Cell<bool>>,
    pub is_updating_mp3: Rc<Cell<bool>>,
    pub chords_window: Rc<RefCell<Option<Rc<chords_window::ChordsWindow>>>>,
    pub selected_chord_variants: Rc<RefCell<HashMap<String, String>>>,
    pub hover_timer: Rc<RefCell<Option<glib::SourceId>>>,
    pub hover_anchor: Rc<Cell<Option<(f64, f64)>>>,
    pub hover_popup: Frame,
}

pub struct AppState {
    pub current_file_path: Option<PathBuf>,
    pub is_running: bool,
    pub is_paused: bool,
    pub current_time_seconds: i32,
    pub total_time_seconds: i32,
    pub has_explicit_time: bool,
    pub scroll_events: Vec<ScrollEvent>,
    pub end_line_index: Option<usize>,
    pub audio: AudioManager,
    pub timer_source: Option<glib::SourceId>,
    pub metronome_source: Option<glib::SourceId>,
    pub warmup_source: Option<glib::SourceId>,
    pub warmup_remaining: u32,
    pub is_loop_playing: bool,
    pub is_loop_paused: bool,
    pub loop_bounds: (i32, i32),
    pub loop_timer_source: Option<glib::SourceId>,
    pub loop_break_source: Option<glib::SourceId>,
    pub loop_break_remaining: u32,
}

const CSS_DATA: &str = "
window {
    background-color: #1e1e2e;
}

/* Enforce monospace font family across the entire text view */
textview, textview text, textview.view, textview.view text {
    background-color: #24273A;
    color: #A2DD9E;
    caret-color: #ffffff;
    font-family: 'Ubuntu Mono', 'Noto Sans Mono', 'Liberation Mono', 'DejaVu Sans Mono', monospace;
}

.running-btn {
    background-color: #2ec27e;
    color: #000000;
    font-weight: bold;
}

.running-btn:hover {
    background-color: #26a269;
    color: #000000;
}

/* Timeline scrubber slider styling */
scale.song-slider {
    margin-left: 8px;
    margin-right: 8px;
}

scale.song-slider trough {
    min-height: 8px;
    border-radius: 4px;
    background-color: #313244;
}

scale.song-slider highlight {
    min-height: 8px;
    border-radius: 4px;
    background-color: #a6da95;
}

scale.song-slider slider {
    min-width: 18px;
    min-height: 18px;
    border-radius: 9px;
    background-color: #eed49f;
    box-shadow: 0 1px 3px rgba(0, 0, 0, 0.4);
}

scale.song-slider slider:hover {
    background-color: #f5a97f;
}

togglebutton.format-btn {
    min-width: 28px;
    padding: 2px 6px;
}

togglebutton.format-btn:checked {
    background-color: #89b4fa;
    color: #1e1e2e;
}

frame.chord-hover-popup {
    background-color: #ffffff;
    border: 1px solid #141c29;
    border-radius: 4px;
    box-shadow: 0 8px 24px rgba(0, 0, 0, 0.55);
}

dropdown.chord-editor-dropdown,
dropdown.chord-editor-dropdown > button {
    min-width: 0;
    min-height: 28px;
    padding: 2px 4px;
    font-size: 13px;
}

dropdown.chord-editor-dropdown > button arrow {
    margin-left: 2px;
}
";

fn main() -> glib::ExitCode {
    let app = Application::builder()
        .application_id("com.mike.musicscroller")
        .build();

    app.connect_activate(build_ui);
    app.run()
}

fn build_ui(app: &Application) {
    // 1. Setup CSS with USER priority to override any default system fonts
    let provider = CssProvider::new();
    provider.load_from_string(CSS_DATA);
    if let Some(display) = gdk::Display::default() {
        gtk4::style_context_add_provider_for_display(
            &display,
            &provider,
            gtk4::STYLE_PROVIDER_PRIORITY_USER,
        );
    }

    // 2. Main Window
    let window = ApplicationWindow::builder()
        .application(app)
        .title("Mikes Music Scroller")
        .default_width(980)
        .default_height(680)
        .build();

    // 3. HeaderBar
    let header_bar = HeaderBar::new();
    let new_file_btn = Button::builder()
        .label("New")
        .tooltip_text("Create New Song File (Ctrl+N)")
        .build();
    let open_btn = Button::builder().label("Open").tooltip_text("Open Song File (Ctrl+O)").build();
    let save_btn = Button::builder().label("Save").tooltip_text("Save File (Ctrl+S)").build();
    let save_as_btn = Button::builder().label("Save As").tooltip_text("Save File As (Ctrl+Shift+S)").build();
    let header_reload_btn = Button::builder().label("Reload").tooltip_text("Reload File (Ctrl+R)").build();

    header_bar.pack_start(&new_file_btn);
    header_bar.pack_start(&open_btn);
    header_bar.pack_start(&save_btn);
    header_bar.pack_start(&save_as_btn);
    header_bar.pack_start(&header_reload_btn);
    window.set_titlebar(Some(&header_bar));

    // 4. Main vertical layout wrapped in an Overlay so chord hover previews can float above/below toolbars
    let root_box = GtkBox::new(Orientation::Vertical, 0);
    let root_overlay = Overlay::new();
    root_overlay.set_child(Some(&root_box));

    let hover_picture = Picture::builder()
        .can_shrink(true)
        .content_fit(ContentFit::Contain)
        .width_request(PREVIEW_CARD_WIDTH as i32)
        .height_request(PREVIEW_CARD_HEIGHT as i32)
        .can_target(false)
        .can_focus(false)
        .build();
    let hover_popup = Frame::builder()
        .child(&hover_picture)
        .halign(Align::Start)
        .valign(Align::Start)
        .visible(false)
        .can_target(false)
        .can_focus(false)
        .build();
    hover_popup.add_css_class("chord-hover-popup");
    root_overlay.add_overlay(&hover_popup);
    root_overlay.set_measure_overlay(&hover_popup, false);

    window.set_child(Some(&root_overlay));

    // --- Top Toolbar (Controls) ---
    let toolbar_box = GtkBox::new(Orientation::Horizontal, 6);
    toolbar_box.set_margin_start(8);
    toolbar_box.set_margin_end(8);
    toolbar_box.set_margin_top(6);
    toolbar_box.set_margin_bottom(4);

    let start_stop_button = Button::builder().label("Start/Stop").build();
    toolbar_box.append(&start_stop_button);

    let prev_section_button = Button::builder()
        .icon_name("media-skip-backward-symbolic")
        .tooltip_text("Previous Section")
        .build();
    toolbar_box.append(&prev_section_button);

    let pause_button = Button::builder()
        .icon_name("media-playback-pause-symbolic")
        .tooltip_text("Pause / Resume (Ctrl+Space)")
        .build();
    toolbar_box.append(&pause_button);

    let next_section_button = Button::builder()
        .icon_name("media-skip-forward-symbolic")
        .tooltip_text("Next Section")
        .build();
    toolbar_box.append(&next_section_button);

    let rewind_button = Button::builder().label("<< -10s").tooltip_text("Rewind 10 seconds").build();
    toolbar_box.append(&rewind_button);

    let forward_button = Button::builder().label("+10s >>").tooltip_text("Fast Forward 10 seconds").build();
    toolbar_box.append(&forward_button);

    let sep_ctrl = Separator::new(Orientation::Vertical);
    toolbar_box.append(&sep_ctrl);

    let warmup_label = Label::new(Some("Warmup:"));
    toolbar_box.append(&warmup_label);

    let warmup_entry = Entry::builder()
        .text("4")
        .width_chars(2)
        .max_width_chars(2)
        .max_length(2)
        .xalign(0.5)
        .build();
    toolbar_box.append(&warmup_entry);

    let sep1 = Separator::new(Orientation::Vertical);
    toolbar_box.append(&sep1);

    let metronome_check = CheckButton::builder().active(true).build();
    toolbar_box.append(&metronome_check);

    let bpm_label = Label::new(Some("BPM:"));
    toolbar_box.append(&bpm_label);

    let bpm_entry = Entry::builder()
        .text("120")
        .width_chars(3)
        .max_width_chars(3)
        .max_length(3)
        .xalign(0.5)
        .build();
    toolbar_box.append(&bpm_entry);

    let initial_metronome_offset = load_metronome_offset(&default_config_path());
    let metronome_offset_label = Label::new(Some("Offset (0.1 beat):"));
    toolbar_box.append(&metronome_offset_label);
    let metronome_offset_spin = SpinButton::with_range(-5.0, 5.0, 1.0);
    metronome_offset_spin.set_value(initial_metronome_offset as f64);
    metronome_offset_spin.set_numeric(true);
    metronome_offset_spin.set_width_chars(3);
    metronome_offset_spin.set_tooltip_text(Some(
        "Shift metronome ticks by tenths of a beat; positive delays, negative advances",
    ));
    toolbar_box.append(&metronome_offset_spin);

    let initial_metronome_volume = load_metronome_volume(&default_config_path());
    let initial_vol_percent = (initial_metronome_volume * 100.0).round();

    let vol_popover_box = GtkBox::new(Orientation::Vertical, 6);
    vol_popover_box.set_margin_start(10);
    vol_popover_box.set_margin_end(10);
    vol_popover_box.set_margin_top(8);
    vol_popover_box.set_margin_bottom(8);

    let vol_header_box = GtkBox::new(Orientation::Horizontal, 8);
    let vol_title_label = Label::new(Some("Metronome Volume"));
    vol_title_label.set_halign(gtk4::Align::Start);
    vol_title_label.set_hexpand(true);
    let vol_percent_label = Label::new(Some(&format!("{:.0}%", initial_vol_percent)));
    vol_percent_label.set_halign(gtk4::Align::End);
    vol_header_box.append(&vol_title_label);
    vol_header_box.append(&vol_percent_label);
    vol_popover_box.append(&vol_header_box);

    let metronome_volume_scale = Scale::with_range(Orientation::Horizontal, 0.0, 100.0, 1.0);
    metronome_volume_scale.set_width_request(150);
    metronome_volume_scale.set_draw_value(false);
    metronome_volume_scale.set_value(initial_vol_percent as f64);
    metronome_volume_scale.add_css_class("song-slider");
    vol_popover_box.append(&metronome_volume_scale);

    let vol_popover = Popover::new();
    vol_popover.set_child(Some(&vol_popover_box));

    let metronome_volume_button = MenuButton::builder()
        .icon_name(metronome_volume_icon(initial_metronome_volume))
        .tooltip_text(format!("Metronome Volume ({:.0}%)", initial_vol_percent))
        .popover(&vol_popover)
        .build();
    toolbar_box.append(&metronome_volume_button);

    let spacer = GtkBox::new(Orientation::Horizontal, 0);
    spacer.set_hexpand(true);
    toolbar_box.append(&spacer);

    let initial_chord_color = load_chord_color(&default_config_path());
    let chord_color_label = Label::new(Some("Chords:"));
    toolbar_box.append(&chord_color_label);

    let chord_color_dialog = ColorDialog::builder()
        .title("Select Chord Line Color")
        .with_alpha(false)
        .build();
    let chord_color_button = ColorDialogButton::new(Some(chord_color_dialog));
    chord_color_button.set_tooltip_text(Some("Change color of chord lines"));
    if let Ok(rgba) = gdk::RGBA::parse(&initial_chord_color) {
        chord_color_button.set_rgba(&rgba);
    }
    toolbar_box.append(&chord_color_button);

    let sep_fmt = Separator::new(Orientation::Vertical);
    toolbar_box.append(&sep_fmt);

    let make_format_btn = |markup: &str, tooltip: &str| {
        let lbl = Label::new(None);
        lbl.set_markup(markup);
        let btn = ToggleButton::new();
        btn.set_child(Some(&lbl));
        btn.set_tooltip_text(Some(tooltip));
        btn.set_focus_on_click(false);
        btn.add_css_class("format-btn");
        btn
    };
    let bold_button = make_format_btn("<b>B</b>", "Bold (Ctrl+B)");
    let italic_button = make_format_btn("<i>I</i>", "Italic (Ctrl+I)");
    let underline_button = make_format_btn("<u>U</u>", "Underline (Ctrl+U)");
    toolbar_box.append(&bold_button);
    toolbar_box.append(&italic_button);
    toolbar_box.append(&underline_button);

    let sep_size = Separator::new(Orientation::Vertical);
    toolbar_box.append(&sep_size);

    let font_size_label = Label::new(Some("Text Size:"));
    toolbar_box.append(&font_size_label);

    let font_sizes = ["small", "normal", "large", "extra large"];
    let font_size_dropdown = DropDown::from_strings(&font_sizes);
    font_size_dropdown.set_selected(1); // "normal"
    toolbar_box.append(&font_size_dropdown);

    root_box.append(&toolbar_box);

    // --- Timeline Scrubber Toolbar ---
    let scrubber_box = GtkBox::new(Orientation::Horizontal, 6);
    scrubber_box.set_margin_start(8);
    scrubber_box.set_margin_end(8);
    scrubber_box.set_margin_top(2);
    scrubber_box.set_margin_bottom(6);

    let time_label = Label::new(Some("Time:"));
    scrubber_box.append(&time_label);

    let time_entry = Entry::builder()
        .text("0:00")
        .width_chars(6)
        .max_width_chars(6)
        .max_length(6)
        .xalign(0.5)
        .editable(false)
        .build();
    scrubber_box.append(&time_entry);

    // Progress / Scrub Slider
    let time_slider = Scale::with_range(Orientation::Horizontal, 0.0, 180.0, 1.0);
    time_slider.set_hexpand(true);
    time_slider.add_css_class("song-slider");
    time_slider.set_draw_value(true);
    time_slider.set_value_pos(PositionType::Top);
    time_slider.set_format_value_func(|_scale, value| {
        format_seconds_to_time(value as i32)
    });
    scrubber_box.append(&time_slider);

    let total_time_label = Label::new(Some("Total Time:"));
    scrubber_box.append(&total_time_label);

    let total_time_entry = Entry::builder()
        .text("3:00")
        .width_chars(6)
        .max_width_chars(6)
        .max_length(6)
        .xalign(0.5)
        .build();
    scrubber_box.append(&total_time_entry);

    let sep_loop = Separator::new(Orientation::Vertical);
    scrubber_box.append(&sep_loop);

    let loop_check = CheckButton::builder()
        .label("LOOP")
        .active(false)
        .tooltip_text("Enable loop mode (stops main player)")
        .build();
    scrubber_box.append(&loop_check);

    let loop_start_label = Label::new(Some("Start:"));
    scrubber_box.append(&loop_start_label);

    let loop_start_entry = Entry::builder()
        .placeholder_text("0:00")
        .width_chars(6)
        .max_width_chars(6)
        .max_length(6)
        .xalign(0.5)
        .sensitive(false)
        .tooltip_text("Loop start time (M:SS or SS)")
        .build();
    scrubber_box.append(&loop_start_entry);

    let loop_end_label = Label::new(Some("End:"));
    scrubber_box.append(&loop_end_label);

    let loop_end_entry = Entry::builder()
        .placeholder_text("0:30")
        .width_chars(6)
        .max_width_chars(6)
        .max_length(6)
        .xalign(0.5)
        .sensitive(false)
        .tooltip_text("Loop end time (M:SS or SS)")
        .build();
    scrubber_box.append(&loop_end_entry);

    let loop_play_button = Button::builder()
        .label("Play")
        .sensitive(false)
        .tooltip_text("Play / Pause loop")
        .build();
    scrubber_box.append(&loop_play_button);

    let sep_section_loop = Separator::new(Orientation::Vertical);
    scrubber_box.append(&sep_section_loop);

    let loop_section_check = CheckButton::builder()
        .label("Section")
        .active(false)
        .tooltip_text("Loop the current timestamped section during playback")
        .build();
    scrubber_box.append(&loop_section_check);

    let loop_break_label = Label::new(Some("Break:"));
    scrubber_box.append(&loop_break_label);

    let loop_break_entry = Entry::builder()
        .text("0")
        .width_chars(2)
        .max_width_chars(2)
        .max_length(2)
        .xalign(0.5)
        .sensitive(false)
        .tooltip_text("Metronome break beats between loops (0 for none)")
        .build();
    scrubber_box.append(&loop_break_entry);

    root_box.append(&scrubber_box);

    // --- Center Text View ---
    let buffer = TextBuffer::new(None);
    let tag_table = buffer.tag_table();

    let font_tag = TextTag::builder()
        .name("font_size")
        .family("monospace")
        .size_points(14.0)
        .build();
    tag_table.add(&font_tag);

    let chord_tag = TextTag::builder()
        .name("chord_line")
        .family("monospace")
        .foreground(&initial_chord_color)
        .build();
    tag_table.add(&chord_tag);

    let bracket_tag = TextTag::builder()
        .family("monospace")
        .foreground("#EBA0AC")
        .background("#000000")
        .build();
    tag_table.add(&bracket_tag);

    let brace_tag = TextTag::builder()
        .family("monospace")
        .foreground("#FAB387")
        .build();
    tag_table.add(&brace_tag);

    let bold_tag = TextTag::builder()
        .name("fmt_bold")
        .weight(pango::Weight::Bold.into_glib())
        .build();
    tag_table.add(&bold_tag);

    let italic_tag = TextTag::builder()
        .name("fmt_italic")
        .style(pango::Style::Italic)
        .build();
    tag_table.add(&italic_tag);

    let underline_tag = TextTag::builder()
        .name("fmt_underline")
        .underline(pango::Underline::Single)
        .build();
    tag_table.add(&underline_tag);

    let active_section_tag = TextTag::builder()
        .name("active_section")
        .background("#000000")
        .background_set(true)
        .background_full_height(true)
        .paragraph_background("#000000")
        .paragraph_background_set(true)
        .build();
    tag_table.add(&active_section_tag);

    let text_view = TextView::builder()
        .buffer(&buffer)
        .wrap_mode(WrapMode::Word)
        .monospace(true)
        .left_margin(12)
        .right_margin(12)
        .top_margin(10)
        .bottom_margin(10)
        .vexpand(true)
        .hexpand(true)
        .build();

    let scrolled_window = ScrolledWindow::builder()
        .child(&text_view)
        .vexpand(true)
        .hexpand(true)
        .build();
    root_box.append(&scrolled_window);

    // --- Bottom Media & Image Toolbar ---
    let bottom_box = GtkBox::new(Orientation::Horizontal, 6);
    bottom_box.set_margin_start(8);
    bottom_box.set_margin_end(8);
    bottom_box.set_margin_top(6);
    bottom_box.set_margin_bottom(6);

    let media_split_box = GtkBox::new(Orientation::Horizontal, 8);
    media_split_box.set_homogeneous(true);
    media_split_box.set_hexpand(true);

    let mp3_box = GtkBox::new(Orientation::Horizontal, 6);
    let mp3_check = CheckButton::builder().label("Play MP3").active(true).build();
    mp3_box.append(&mp3_check);

    let load_mp3_button = Button::builder().label("Import MP3").build();
    mp3_box.append(&load_mp3_button);

    let mp3_path_entry = Entry::builder()
        .placeholder_text("Path to MP3 file")
        .width_chars(10)
        .hexpand(true)
        .build();
    mp3_box.append(&mp3_path_entry);
    media_split_box.append(&mp3_box);

    let image_box = GtkBox::new(Orientation::Horizontal, 6);
    let load_image_button = Button::builder()
        .label("Load Image")
        .tooltip_text("Select image file")
        .build();
    image_box.append(&load_image_button);

    let image_path_entry = Entry::builder()
        .placeholder_text("Path to image file")
        .width_chars(10)
        .hexpand(true)
        .build();
    image_box.append(&image_path_entry);

    let open_image_button = Button::builder()
        .label("Open Image")
        .tooltip_text("Open image with default viewer")
        .build();
    image_box.append(&open_image_button);
    media_split_box.append(&image_box);

    bottom_box.append(&media_split_box);

    let reload_button = Button::builder().label("Reload").build();
    bottom_box.append(&reload_button);

    let chords_button = Button::builder()
        .label("Chords")
        .tooltip_text("Open guitar chord diagram generator")
        .build();
    bottom_box.append(&chords_button);

    root_box.append(&bottom_box);

    // 5. App State and Widgets
    let is_updating_total_time = Rc::new(Cell::new(false));
    let is_updating_mp3 = Rc::new(Cell::new(false));

    let widgets = Widgets {
        window: window.clone(),
        text_view: text_view.clone(),
        text_buffer: buffer.clone(),
        font_tag,
        chord_tag,
        active_section_tag,
        active_section_range: Rc::new(Cell::new(None)),
        bracket_tag,
        brace_tag,
        bold_tag,
        italic_tag,
        underline_tag,
        bold_button: bold_button.clone(),
        italic_button: italic_button.clone(),
        underline_button: underline_button.clone(),
        bold_active: Rc::new(Cell::new(false)),
        italic_active: Rc::new(Cell::new(false)),
        underline_active: Rc::new(Cell::new(false)),
        is_syncing_format_ui: Rc::new(Cell::new(false)),
        suppress_cursor_sync: Rc::new(Cell::new(false)),
        is_loading_file: Rc::new(Cell::new(false)),
        start_stop_button: start_stop_button.clone(),
        prev_section_button: prev_section_button.clone(),
        pause_button: pause_button.clone(),
        next_section_button: next_section_button.clone(),
        rewind_button: rewind_button.clone(),
        forward_button: forward_button.clone(),
        warmup_entry: warmup_entry.clone(),
        metronome_check: metronome_check.clone(),
        bpm_entry: bpm_entry.clone(),
        metronome_offset_spin: metronome_offset_spin.clone(),
        time_entry: time_entry.clone(),
        total_time_entry: total_time_entry.clone(),
        time_slider: time_slider.clone(),
        loop_check: loop_check.clone(),
        loop_start_entry: loop_start_entry.clone(),
        loop_end_entry: loop_end_entry.clone(),
        loop_play_button: loop_play_button.clone(),
        loop_section_check: loop_section_check.clone(),
        loop_break_entry: loop_break_entry.clone(),
        mp3_check: mp3_check.clone(),
        mp3_path_entry: mp3_path_entry.clone(),
        image_path_entry: image_path_entry.clone(),
        font_size_dropdown: font_size_dropdown.clone(),
        is_updating_total_time,
        is_updating_mp3,
        chords_window: Rc::new(RefCell::new(None)),
        selected_chord_variants: Rc::new(RefCell::new(HashMap::new())),
        hover_timer: Rc::new(RefCell::new(None)),
        hover_anchor: Rc::new(Cell::new(None)),
        hover_popup: hover_popup.clone(),
    };

    let mut audio = AudioManager::new();
    audio.set_metronome_volume(initial_metronome_volume);

    let state = Rc::new(RefCell::new(AppState {
        current_file_path: None,
        is_running: false,
        is_paused: false,
        current_time_seconds: 0,
        total_time_seconds: DEFAULT_TOTAL_TIME_SECONDS,
        has_explicit_time: false,
        scroll_events: Vec::new(),
        end_line_index: None,
        audio,
        timer_source: None,
        metronome_source: None,
        warmup_source: None,
        warmup_remaining: 0,
        is_loop_playing: false,
        is_loop_paused: false,
        loop_bounds: (0, 0),
        loop_timer_source: None,
        loop_break_source: None,
        loop_break_remaining: 0,
    }));

    // Flag to prevent recursive feedback loop when timer updates the slider
    let is_updating_slider = Rc::new(Cell::new(false));

    // 6. Connect Handlers

    // Start/Stop
    let state_ss = state.clone();
    let wid_ss = widgets.clone();
    let upd_ss = is_updating_slider.clone();
    start_stop_button.connect_clicked(move |_| {
        toggle_scrolling_metronome(&state_ss, &wid_ss, &upd_ss);
    });

    // Previous Section
    let state_ps = state.clone();
    let wid_ps = widgets.clone();
    let upd_ps = is_updating_slider.clone();
    prev_section_button.connect_clicked(move |_| {
        let target = {
            let s = state_ps.borrow();
            previous_section_time(s.current_time_seconds, &s.scroll_events)
        };
        if let Some(t) = target {
            seek_to_time(t, &state_ps, &wid_ps, &upd_ps);
        }
    });

    // Pause/Resume
    let state_pr = state.clone();
    let wid_pr = widgets.clone();
    let upd_pr = is_updating_slider.clone();
    pause_button.connect_clicked(move |_| {
        pause_resume(&state_pr, &wid_pr, &upd_pr);
    });

    // Next Section
    let state_ns = state.clone();
    let wid_ns = widgets.clone();
    let upd_ns = is_updating_slider.clone();
    next_section_button.connect_clicked(move |_| {
        let target = {
            let s = state_ns.borrow();
            next_section_time(s.current_time_seconds, &s.scroll_events)
        };
        if let Some(t) = target {
            seek_to_time(t, &state_ns, &wid_ns, &upd_ns);
        }
    });

    // Slider scrub (rewind / fast-forward by dragging or clicking)
    let state_sl = state.clone();
    let wid_sl = widgets.clone();
    let upd_sl = is_updating_slider.clone();
    time_slider.connect_value_changed(move |scale| {
        if upd_sl.get() {
            return;
        }
        let target_sec = scale.value().round() as i32;
        seek_to_time(target_sec, &state_sl, &wid_sl, &upd_sl);
    });

    // Rewind -10s
    let state_rw = state.clone();
    let wid_rw = widgets.clone();
    let upd_rw = is_updating_slider.clone();
    rewind_button.connect_clicked(move |_| {
        let current = state_rw.borrow().current_time_seconds;
        let new_time = (current - 10).max(0);
        seek_to_time(new_time, &state_rw, &wid_rw, &upd_rw);
    });

    // Fast Forward +10s
    let state_fw = state.clone();
    let wid_fw = widgets.clone();
    let upd_fw = is_updating_slider.clone();
    forward_button.connect_clicked(move |_| {
        let total = state_fw.borrow().total_time_seconds;
        let current = state_fw.borrow().current_time_seconds;
        let new_time = (current + 10).min(total);
        seek_to_time(new_time, &state_fw, &wid_fw, &upd_fw);
    });

    // Total time entry change
    let state_tt = state.clone();
    let wid_tt = widgets.clone();
    total_time_entry.connect_changed(move |entry| {
        if wid_tt.is_updating_total_time.get() {
            return;
        }
        let text = entry.text();
        if text.trim().is_empty() {
            state_tt.borrow_mut().has_explicit_time = false;
            return;
        }
        let sec = parse_time_to_seconds(&text);
        if sec > 0 {
            {
                let mut state = state_tt.borrow_mut();
                state.total_time_seconds = sec;
                state.has_explicit_time = true;
            }
            wid_tt.time_slider.set_range(0.0, sec as f64);
        }
    });

    // Metronome checkbox toggle
    let bpm_entry_clone = bpm_entry.clone();
    let vol_btn_clone = metronome_volume_button.clone();
    metronome_check.connect_toggled(move |btn| {
        let active = btn.is_active();
        bpm_entry_clone.set_sensitive(active);
        vol_btn_clone.set_sensitive(active);
        if active {
            println!("Metronome enabled.");
        } else {
            println!("Metronome disabled.");
        }
    });

    let state_offset = state.clone();
    let wid_offset = widgets.clone();
    metronome_offset_spin.connect_value_changed(move |_| {
        let offset = wid_offset.metronome_offset_spin.value_as_int();
        if let Err(e) = save_metronome_offset(&default_config_path(), offset) {
            eprintln!("Error saving metronome offset config: {}", e);
        }
        let should_reschedule = {
            let state = state_offset.borrow();
            state.is_running && !state.is_paused && state.metronome_source.is_some()
        };
        if should_reschedule {
            schedule_main_metronome(&state_offset, &wid_offset);
        }
    });

    // Metronome volume slider
    let state_mv = state.clone();
    let vol_btn_mv = metronome_volume_button.clone();
    let vol_lbl_mv = vol_percent_label.clone();
    metronome_volume_scale.connect_value_changed(move |scale| {
        let percent = scale.value().round().clamp(0.0, 100.0);
        let volume = (percent / 100.0) as f32;
        state_mv.borrow_mut().audio.set_metronome_volume(volume);
        vol_btn_mv.set_icon_name(metronome_volume_icon(volume));
        let percent_text = format!("{:.0}%", percent);
        vol_lbl_mv.set_text(&percent_text);
        vol_btn_mv.set_tooltip_text(Some(&format!("Metronome Volume ({})", percent_text)));
        if let Err(e) = save_metronome_volume(&default_config_path(), volume) {
            eprintln!("Error saving metronome volume config: {}", e);
        }
    });

    // Loop mode checkbox toggle
    let state_lp = state.clone();
    let wid_lp = widgets.clone();
    let upd_lp = is_updating_slider.clone();
    loop_check.connect_toggled(move |btn| {
        let active = btn.is_active();
        if active {
            stop_all(&state_lp, &wid_lp, &upd_lp);
            wid_lp.loop_section_check.set_active(false);
            println!("Loop mode enabled.");
        } else {
            stop_loop(&state_lp, &wid_lp);
            println!("Loop mode disabled.");
        }
        wid_lp.loop_start_entry.set_sensitive(active);
        wid_lp.loop_end_entry.set_sensitive(active);
        wid_lp.loop_play_button.set_sensitive(active);
        wid_lp.loop_section_check.set_sensitive(!active);
        wid_lp.start_stop_button.set_sensitive(!active);
        wid_lp.pause_button.set_sensitive(!active);
        sync_loop_break_sensitivity(&wid_lp);
    });

    // Section loop checkbox toggle
    let wid_ls = widgets.clone();
    loop_section_check.connect_toggled(move |btn| {
        sync_loop_break_sensitivity(&wid_ls);
        if btn.is_active() {
            println!("Section loop enabled.");
        } else {
            println!("Section loop disabled.");
        }
    });

    // Loop independent Play / Pause button
    let state_lpp = state.clone();
    let wid_lpp = widgets.clone();
    let upd_lpp = is_updating_slider.clone();
    loop_play_button.connect_clicked(move |_| {
        toggle_loop_play_pause(&state_lpp, &wid_lpp, &upd_lpp);
    });

    // Chord line color picker
    let wid_cc = widgets.clone();
    chord_color_button.connect_rgba_notify(move |btn| {
        let rgba = btn.rgba();
        let hex = rgba_channels_to_hex(rgba.red(), rgba.green(), rgba.blue());
        wid_cc.chord_tag.set_property("foreground", &hex);
        if let Err(e) = save_chord_color(&default_config_path(), &hex) {
            eprintln!("Error saving chord color config: {}", e);
        }
    });

    // Formatting toolbar buttons (B / I / U)
    for (btn, kind) in [
        (&bold_button, FormatKind::Bold),
        (&italic_button, FormatKind::Italic),
        (&underline_button, FormatKind::Underline),
    ] {
        let wid_fmt = widgets.clone();
        btn.connect_toggled(move |_| {
            if wid_fmt.is_syncing_format_ui.get() {
                return;
            }
            toggle_format(&wid_fmt, kind);
        });
    }

    // Font size dropdown
    let wid_font = widgets.clone();
    let state_font = Rc::clone(&state);
    font_size_dropdown.connect_selected_notify(move |dd| {
        let size = match dd.selected() {
            0 => 11.0, // small
            1 => 14.0, // normal
            2 => 18.0, // large
            3 => 24.0, // extra large
            _ => 14.0,
        };
        wid_font.font_tag.set_property("size-points", size);
        apply_syntax_highlighting(&wid_font);
        let (current_time, events, end_line_index) = {
            let state = state_font.borrow();
            (
                state.current_time_seconds,
                state.scroll_events.clone(),
                state.end_line_index,
            )
        };
        refresh_active_section(current_time, &events, end_line_index, &wid_font);
    });

    // New file
    let state_new = state.clone();
    let wid_new = widgets.clone();
    let upd_new = is_updating_slider.clone();
    new_file_btn.connect_clicked(move |_| {
        new_file_dialog(&state_new, &wid_new, &upd_new);
    });

    // Open file
    let state_open = state.clone();
    let wid_open = widgets.clone();
    let upd_open = is_updating_slider.clone();
    open_btn.connect_clicked(move |_| {
        open_file(&state_open, &wid_open, &upd_open);
    });

    // Save file
    let state_save = state.clone();
    let wid_save = widgets.clone();
    save_btn.connect_clicked(move |_| {
        save_file(&state_save, &wid_save);
    });

    // Save file as
    let state_save_as = state.clone();
    let wid_save_as = widgets.clone();
    save_as_btn.connect_clicked(move |_| {
        save_file_as(&state_save_as, &wid_save_as);
    });

    // Reload file
    let state_rel = state.clone();
    let wid_rel = widgets.clone();
    let upd_rel = is_updating_slider.clone();
    reload_button.connect_clicked(move |_| {
        reload(&state_rel, &wid_rel, &upd_rel);
    });

    let state_rel2 = state.clone();
    let wid_rel2 = widgets.clone();
    let upd_rel2 = is_updating_slider.clone();
    header_reload_btn.connect_clicked(move |_| {
        reload(&state_rel2, &wid_rel2, &upd_rel2);
    });

    // Import MP3 into the current song folder and set the song's TRACK field.
    let state_mp3 = state.clone();
    let wid_mp3 = widgets.clone();
    load_mp3_button.connect_clicked(move |_| {
        load_mp3_dialog(&state_mp3, &wid_mp3);
    });

    // Load Image
    let wid_img = widgets.clone();
    load_image_button.connect_clicked(move |_| {
        load_image_dialog(&wid_img);
    });

    // Open Image via xdg-open
    let state_open_img = state.clone();
    let wid_open_img = widgets.clone();
    open_image_button.connect_clicked(move |_| {
        open_image_with_xdg(&state_open_img, &wid_open_img);
    });

    // Open Chord Diagrams window
    let state_chords = state.clone();
    let wid_chords = widgets.clone();
    chords_button.connect_clicked(move |_| {
        let get_snapshot: Rc<dyn Fn() -> (String, Option<PathBuf>)> = {
            let buf = wid_chords.text_buffer.clone();
            let st = state_chords.clone();
            Rc::new(move || {
                let text = buf
                    .text(&buf.start_iter(), &buf.end_iter(), false)
                    .to_string();
                let path = st.borrow().current_file_path.clone();
                (text, path)
            })
        };

        let cw = {
            let mut slot = wid_chords.chords_window.borrow_mut();
            slot.get_or_insert_with(|| {
                chords_window::ChordsWindow::new(
                    &wid_chords.window,
                    get_app_dir(),
                    Rc::clone(&wid_chords.selected_chord_variants),
                    get_snapshot.clone(),
                )
            })
            .clone()
        };

        let (text, path) = get_snapshot();
        cw.refresh(&text, path);
        cw.present();
    });

    // MP3 path manual entry change
    let state_path = state.clone();
    let wid_path = widgets.clone();
    mp3_path_entry.connect_changed(move |entry| {
        if wid_path.is_updating_mp3.get() {
            return;
        }
        let text = entry.text().trim().to_string();
        let mp3_path = (!text.is_empty()).then(|| PathBuf::from(text));
        apply_mp3_path_change(mp3_path, &state_path, &wid_path);
    });

    // Syntax highlighting on text change (with reentrancy protection)
    // and applying active typing styles (B/I/U) to newly inserted text.
    let pending_insert: Rc<Cell<Option<(i32, i32)>>> = Rc::new(Cell::new(None));
    let pending_ins_before = pending_insert.clone();
    let wid_ins_before = widgets.clone();
    buffer.connect_insert_text(move |_buf, loc, text| {
        if wid_ins_before.is_loading_file.get() {
            pending_ins_before.set(None);
            return;
        }
        let char_len = text.chars().count() as i32;
        if char_len > 0 {
            wid_ins_before.suppress_cursor_sync.set(true);
            pending_ins_before.set(Some((loc.offset(), char_len)));
        }
    });

    let is_highlighting = Rc::new(Cell::new(false));
    let is_high = is_highlighting.clone();
    let wid_hl = widgets.clone();
    let state_hl = Rc::clone(&state);
    let pending_ins_after = pending_insert.clone();
    buffer.connect_changed(move |buf| {
        if is_high.get() {
            return;
        }
        is_high.set(true);
        apply_syntax_highlighting(&wid_hl);
        if let Some((start_off, char_len)) = pending_ins_after.take() {
            let max_off = buf.char_count();
            let s = start_off.clamp(0, max_off);
            let e = start_off.saturating_add(char_len).clamp(0, max_off);
            if s < e {
                let start_iter = buf.iter_at_offset(s);
                let end_iter = buf.iter_at_offset(e);
                apply_active_format_to_range(&wid_hl, &start_iter, &end_iter);
            }
            wid_hl.suppress_cursor_sync.set(false);
        }
        if !wid_hl.is_loading_file.get() {
            let text = buf.text(&buf.start_iter(), &buf.end_iter(), false);
            let parsed = parse_song_content(&text);
            let (current_time, events, end_line_index) = {
                let mut state = state_hl.borrow_mut();
                state.scroll_events = parsed.scroll_events;
                state.end_line_index = parsed.end_line_index;
                (
                    state.current_time_seconds,
                    state.scroll_events.clone(),
                    state.end_line_index,
                )
            };
            let start = buf.start_iter();
            let end = buf.end_iter();
            buf.remove_tag(&wid_hl.active_section_tag, &start, &end);
            wid_hl.active_section_range.set(None);
            update_active_section(current_time, &events, end_line_index, &wid_hl);
        }
        is_high.set(false);
    });

    // Sync formatting state & toolbar buttons when moving cursor or changing selection
    let wid_cur = widgets.clone();
    buffer.connect_notify_local(Some("cursor-position"), move |_, _| {
        sync_format_state_from_cursor(&wid_cur);
    });

    // Text view formatting shortcuts (Capture phase so Ctrl+B/I/U override built-in TextView bindings)
    let wid_tv_key = widgets.clone();
    let tv_key_controller = EventControllerKey::new();
    tv_key_controller.set_propagation_phase(PropagationPhase::Capture);
    tv_key_controller.connect_key_pressed(move |_ctrl, keyval, _keycode, modifier| {
        hide_chord_hover(&wid_tv_key);
        let ctrl_only = modifier.contains(gdk::ModifierType::CONTROL_MASK)
            && !modifier.contains(gdk::ModifierType::ALT_MASK)
            && !modifier.contains(gdk::ModifierType::SHIFT_MASK);
        if ctrl_only {
            if keyval == gdk::Key::b || keyval == gdk::Key::B {
                toggle_format(&wid_tv_key, FormatKind::Bold);
                return glib::Propagation::Stop;
            } else if keyval == gdk::Key::i || keyval == gdk::Key::I {
                toggle_format(&wid_tv_key, FormatKind::Italic);
                return glib::Propagation::Stop;
            } else if keyval == gdk::Key::u || keyval == gdk::Key::U {
                toggle_format(&wid_tv_key, FormatKind::Underline);
                return glib::Propagation::Stop;
            }
        }
        glib::Propagation::Proceed
    });
    text_view.add_controller(tv_key_controller);

    // Chord hover preview: show cached chord JPEG after 1s hover, hide on move/leave/click/scroll
    let motion_controller = EventControllerMotion::new();
    let wid_motion = widgets.clone();
    let overlay_motion = root_overlay.clone();
    let pic_motion = hover_picture.clone();
    motion_controller.connect_motion(move |_ctrl, x, y| {
        // Ignore synthetic motion events from GTK relayout/cursor-blink at the same pointer spot
        if let Some((ax, ay)) = wid_motion.hover_anchor.get() {
            if (x - ax).abs() < 3.0 && (y - ay).abs() < 3.0 {
                return;
            }
        }
        hide_chord_hover(&wid_motion);

        let tv = &wid_motion.text_view;
        let (bx, by) = tv.window_to_buffer_coords(TextWindowType::Widget, x as i32, y as i32);
        let Some(iter) = tv.iter_at_location(bx, by) else {
            return;
        };
        let loc = tv.iter_location(&iter);
        let char_w = loc.width().max(8);
        if bx < loc.x() - 2
            || bx > loc.x() + char_w + 2
            || by < loc.y()
            || by > loc.y() + loc.height()
        {
            return;
        }

        let line_idx = iter.line();
        let char_col = iter.line_offset().max(0) as usize;
        let buf = tv.buffer();
        let Some(line_start) = buf.iter_at_line(line_idx) else {
            return;
        };
        let mut line_end = line_start;
        if !line_end.ends_line() {
            line_end.forward_to_line_end();
        }
        let line_text = buf.text(&line_start, &line_end, false);
        let Some(chord_name) = chord_at_line_column(&line_text, char_col) else {
            return;
        };

        let pt = tv
            .compute_point(&overlay_motion, &graphene::Point::new(x as f32, y as f32))
            .map(|p| (p.x() as f64, p.y() as f64))
            .unwrap_or((x, y));

        let timer_slot = Rc::clone(&wid_motion.hover_timer);
        let popup_c = wid_motion.hover_popup.clone();
        let pic_c = pic_motion.clone();
        let overlay_c = overlay_motion.clone();
        let variants_c = Rc::clone(&wid_motion.selected_chord_variants);

        let source_id = glib::timeout_add_local_once(Duration::from_secs(1), move || {
            *timer_slot.borrow_mut() = None;

            let (variant_idx, voicing) = {
                let saved = variants_c.borrow();
                resolve_chord_variant(&chord_name, &saved)
            };
            if voicing.is_none() {
                return;
            }
            let jpg_path = match ensure_chord_variant_jpeg(
                &get_app_dir(),
                &chord_name,
                variant_idx,
                voicing.as_ref(),
            ) {
                Ok(p) => p,
                Err(e) => {
                    eprintln!("Error generating hover chord image for {}: {}", chord_name, e);
                    return;
                }
            };

            pic_c.set_filename(Some(&jpg_path));
            let (left, top) = compute_hover_popup_position(
                pt.0,
                pt.1,
                overlay_c.width() as f64,
                overlay_c.height() as f64,
                PREVIEW_CARD_WIDTH,
                PREVIEW_CARD_HEIGHT,
            );
            popup_c.set_margin_start(left);
            popup_c.set_margin_top(top);
            popup_c.set_visible(true);
        });
        *wid_motion.hover_timer.borrow_mut() = Some(source_id);
        wid_motion.hover_anchor.set(Some((x, y)));
    });

    let wid_leave = widgets.clone();
    motion_controller.connect_leave(move |ctrl| {
        if !ctrl.contains_pointer() {
            hide_chord_hover(&wid_leave);
        }
    });
    text_view.add_controller(motion_controller);

    let click_controller = GestureClick::new();
    click_controller.set_propagation_phase(PropagationPhase::Capture);
    let wid_click = widgets.clone();
    click_controller.connect_pressed(move |_g, _n, _x, _y| {
        hide_chord_hover(&wid_click);
    });
    text_view.add_controller(click_controller);

    let wid_vscroll = widgets.clone();
    scrolled_window.vadjustment().connect_value_changed(move |_| {
        hide_chord_hover(&wid_vscroll);
    });
    let wid_hscroll = widgets.clone();
    scrolled_window.hadjustment().connect_value_changed(move |_| {
        hide_chord_hover(&wid_hscroll);
    });

    // Keyboard shortcuts (Ctrl+N for new file, Ctrl+S for save, Ctrl+Shift+S for save as, Ctrl+O for open, Ctrl+R for reload, Left/Right arrow for rewind/forward)
    let state_key = state.clone();
    let wid_key = widgets.clone();
    let upd_key = is_updating_slider.clone();
    let key_controller = EventControllerKey::new();
    key_controller.connect_key_pressed(move |_ctrl, keyval, _keycode, modifier| {
        if modifier.contains(gdk::ModifierType::CONTROL_MASK) {
            if keyval == gdk::Key::n || keyval == gdk::Key::N {
                new_file_dialog(&state_key, &wid_key, &upd_key);
                return glib::Propagation::Stop;
            } else if keyval == gdk::Key::s || keyval == gdk::Key::S {
                if modifier.contains(gdk::ModifierType::SHIFT_MASK) {
                    save_file_as(&state_key, &wid_key);
                } else {
                    save_file(&state_key, &wid_key);
                }
                return glib::Propagation::Stop;
            } else if keyval == gdk::Key::o || keyval == gdk::Key::O {
                open_file(&state_key, &wid_key, &upd_key);
                return glib::Propagation::Stop;
            } else if keyval == gdk::Key::r || keyval == gdk::Key::R {
                reload(&state_key, &wid_key, &upd_key);
                return glib::Propagation::Stop;
            } else if keyval == gdk::Key::Left {
                let current = state_key.borrow().current_time_seconds;
                seek_to_time((current - 5).max(0), &state_key, &wid_key, &upd_key);
                return glib::Propagation::Stop;
            } else if keyval == gdk::Key::Right {
                let total = state_key.borrow().total_time_seconds;
                let current = state_key.borrow().current_time_seconds;
                seek_to_time((current + 5).min(total), &state_key, &wid_key, &upd_key);
                return glib::Propagation::Stop;
            }
        }
        glib::Propagation::Proceed
    });
    window.add_controller(key_controller);

    // Pause/Resume shortcut (Capture phase so Ctrl+Space works even while editing text)
    let state_pause_key = state.clone();
    let wid_pause_key = widgets.clone();
    let upd_pause_key = is_updating_slider.clone();
    let pause_key_controller = EventControllerKey::new();
    pause_key_controller.set_propagation_phase(PropagationPhase::Capture);
    pause_key_controller.connect_key_pressed(move |_ctrl, keyval, _keycode, modifier| {
        let ctrl_only = modifier.contains(gdk::ModifierType::CONTROL_MASK)
            && !modifier.contains(gdk::ModifierType::SUPER_MASK)
            && !modifier.contains(gdk::ModifierType::ALT_MASK)
            && !modifier.contains(gdk::ModifierType::SHIFT_MASK);
        if ctrl_only && (keyval == gdk::Key::t || keyval == gdk::Key::T) {
            let current = state_pause_key.borrow().audio.mp3_position().as_secs() as i32;
            wid_pause_key.text_buffer.insert_at_cursor(&format!(
                " {}",
                format_seconds_to_time(current)
            ));
            return glib::Propagation::Stop;
        }
        if ctrl_only && keyval == gdk::Key::space {
            pause_resume(&state_pause_key, &wid_pause_key, &upd_pause_key);
            return glib::Propagation::Stop;
        }
        glib::Propagation::Proceed
    });
    window.add_controller(pause_key_controller);

    // Initial startup file: check songs/Play/play.txt in app dir, current directory, or next to binary
    let startup_files = [
        get_app_dir().join("songs").join("Play").join("play.txt"),
        PathBuf::from("songs").join("Play").join("play.txt"),
        std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|p| p.join("songs").join("Play").join("play.txt")))
            .unwrap_or_else(|| PathBuf::from("songs").join("Play").join("play.txt")),
    ];

    for path in &startup_files {
        if path.exists() {
            load_file_content(path, &state, &widgets, &is_updating_slider);
            break;
        }
    }

    if state.borrow().current_file_path.is_none() {
        apply_syntax_highlighting(&widgets);
    }

    window.present();
}

fn metronome_volume_icon(volume: f32) -> &'static str {
    if volume <= 0.0 {
        "audio-volume-muted-symbolic"
    } else if volume < 0.34 {
        "audio-volume-low-symbolic"
    } else if volume < 0.67 {
        "audio-volume-medium-symbolic"
    } else {
        "audio-volume-high-symbolic"
    }
}

fn format_parts(widgets: &Widgets, kind: FormatKind) -> (&TextTag, &ToggleButton, &Rc<Cell<bool>>) {
    match kind {
        FormatKind::Bold => (&widgets.bold_tag, &widgets.bold_button, &widgets.bold_active),
        FormatKind::Italic => (
            &widgets.italic_tag,
            &widgets.italic_button,
            &widgets.italic_active,
        ),
        FormatKind::Underline => (
            &widgets.underline_tag,
            &widgets.underline_button,
            &widgets.underline_active,
        ),
    }
}

fn range_fully_has_tag(start: &TextIter, end: &TextIter, tag: &TextTag) -> bool {
    if !start.has_tag(tag) {
        return false;
    }
    let mut iter = *start;
    if iter.forward_to_tag_toggle(Some(tag)) {
        iter.offset() >= end.offset()
    } else {
        true
    }
}

fn set_format_active(widgets: &Widgets, kind: FormatKind, active: bool) {
    let (_tag, button, cell) = format_parts(widgets, kind);
    cell.set(active);
    if button.is_active() != active {
        widgets.is_syncing_format_ui.set(true);
        button.set_active(active);
        widgets.is_syncing_format_ui.set(false);
    }
}

fn toggle_format(widgets: &Widgets, kind: FormatKind) {
    let buffer = &widgets.text_buffer;
    let (tag, _button, cell) = format_parts(widgets, kind);

    if let Some((start, end)) = buffer.selection_bounds() {
        if start.offset() != end.offset() {
            let currently_on = range_fully_has_tag(&start, &end, tag);
            if currently_on {
                buffer.remove_tag(tag, &start, &end);
                set_format_active(widgets, kind, false);
            } else {
                buffer.apply_tag(tag, &start, &end);
                set_format_active(widgets, kind, true);
            }
            return;
        }
    }

    let next_active = !cell.get();
    set_format_active(widgets, kind, next_active);
}

fn apply_active_format_to_range(widgets: &Widgets, start: &TextIter, end: &TextIter) {
    let buffer = &widgets.text_buffer;
    for kind in [FormatKind::Bold, FormatKind::Italic, FormatKind::Underline] {
        let (tag, _button, cell) = format_parts(widgets, kind);
        if cell.get() {
            buffer.apply_tag(tag, start, end);
        } else {
            buffer.remove_tag(tag, start, end);
        }
    }
}

fn sync_format_state_from_cursor(widgets: &Widgets) {
    if widgets.suppress_cursor_sync.get() || widgets.is_loading_file.get() {
        return;
    }
    let buffer = &widgets.text_buffer;
    let selection = buffer
        .selection_bounds()
        .filter(|(s, e)| s.offset() != e.offset());

    for kind in [FormatKind::Bold, FormatKind::Italic, FormatKind::Underline] {
        let (tag, _button, _cell) = format_parts(widgets, kind);
        let active = match selection {
            Some((ref start, ref end)) => range_fully_has_tag(start, end, tag),
            None => {
                let mut probe = buffer.iter_at_mark(&buffer.get_insert());
                if probe.offset() > 0 {
                    probe.backward_char();
                }
                probe.has_tag(tag)
            }
        };
        set_format_active(widgets, kind, active);
    }
}

fn collect_formatting_ranges(widgets: &Widgets) -> Vec<FormatRange> {
    let buffer = &widgets.text_buffer;
    let end_offset = buffer.end_iter().offset();
    let mut ranges = Vec::new();

    for kind in [FormatKind::Bold, FormatKind::Italic, FormatKind::Underline] {
        let (tag, _button, _cell) = format_parts(widgets, kind);
        let mut iter = buffer.start_iter();
        loop {
            if !iter.has_tag(tag) && !iter.forward_to_tag_toggle(Some(tag)) {
                break;
            }
            let start = iter.offset();
            if iter.forward_to_tag_toggle(Some(tag)) {
                let end = iter.offset();
                if end > start {
                    ranges.push(FormatRange { kind, start, end });
                }
            } else {
                if end_offset > start {
                    ranges.push(FormatRange {
                        kind,
                        start,
                        end: end_offset,
                    });
                }
                break;
            }
            if iter.is_end() {
                break;
            }
        }
    }

    normalize_ranges(ranges)
}

fn apply_formatting_ranges(widgets: &Widgets, ranges: &[FormatRange]) {
    let buffer = &widgets.text_buffer;
    let max_offset = buffer.char_count();
    for r in ranges {
        let start_off = r.start.clamp(0, max_offset);
        let end_off = r.end.clamp(0, max_offset);
        if start_off < end_off {
            let (tag, _button, _cell) = format_parts(widgets, r.kind);
            let start = buffer.iter_at_offset(start_off);
            let end = buffer.iter_at_offset(end_off);
            buffer.apply_tag(tag, &start, &end);
        }
    }
}

fn apply_syntax_highlighting(widgets: &Widgets) {
    let buffer = &widgets.text_buffer;
    let start_iter = buffer.start_iter();
    let end_iter = buffer.end_iter();

    // Only clear syntax tags so user bold/italic/underline formatting is preserved
    buffer.remove_tag(&widgets.font_tag, &start_iter, &end_iter);
    buffer.remove_tag(&widgets.chord_tag, &start_iter, &end_iter);
    buffer.remove_tag(&widgets.bracket_tag, &start_iter, &end_iter);
    buffer.remove_tag(&widgets.brace_tag, &start_iter, &end_iter);

    let text = buffer.text(&start_iter, &end_iter, false);
    if text.is_empty() {
        return;
    }

    buffer.apply_tag(&widgets.font_tag, &start_iter, &end_iter);

    // Build byte-index to char-index map for exact unicode placement
    let mut byte_to_char = Vec::with_capacity(text.len() + 1);
    let mut char_count: usize = 0;
    for (b_idx, _) in text.char_indices() {
        while byte_to_char.len() < b_idx {
            byte_to_char.push(char_count.saturating_sub(1));
        }
        byte_to_char.push(char_count);
        char_count += 1;
    }
    while byte_to_char.len() <= text.len() {
        byte_to_char.push(char_count);
    }

    // Highlight chord-only lines
    for (s_byte, e_byte) in find_chord_line_byte_ranges(&text) {
        let start_char = byte_to_char[s_byte] as i32;
        let end_char = byte_to_char[e_byte] as i32;
        let start = buffer.iter_at_offset(start_char);
        let end = buffer.iter_at_offset(end_char);
        buffer.apply_tag(&widgets.chord_tag, &start, &end);
    }

    static BRACKET_RE: OnceLock<Regex> = OnceLock::new();
    let bracket_re = BRACKET_RE.get_or_init(|| Regex::new(r"\[.*?\]").unwrap());
    for m in bracket_re.find_iter(&text) {
        let start_char = byte_to_char[m.start()] as i32;
        let end_char = byte_to_char[m.end()] as i32;
        let start = buffer.iter_at_offset(start_char);
        let end = buffer.iter_at_offset(end_char);
        buffer.apply_tag(&widgets.bracket_tag, &start, &end);
    }

    static BRACE_RE: OnceLock<Regex> = OnceLock::new();
    let brace_re = BRACE_RE.get_or_init(|| Regex::new(r"\{.*?\}").unwrap());
    for m in brace_re.find_iter(&text) {
        let start_char = byte_to_char[m.start()] as i32;
        let end_char = byte_to_char[m.end()] as i32;
        let start = buffer.iter_at_offset(start_char);
        let end = buffer.iter_at_offset(end_char);
        buffer.apply_tag(&widgets.brace_tag, &start, &end);
    }
}

fn prepare_scroll_data(state: &mut AppState, widgets: &Widgets) {
    let total_time_str = widgets.total_time_entry.text();
    state.total_time_seconds = parse_time_to_seconds(&total_time_str);
    if state.total_time_seconds <= 0 {
        eprintln!("Warning: Total time is zero or invalid. Scroller will not run.");
    } else {
        println!(
            "Total duration set to {} seconds ({}).",
            state.total_time_seconds, total_time_str
        );
        widgets.time_slider.set_range(0.0, state.total_time_seconds as f64);
    }

    let buffer = &widgets.text_buffer;
    let text = buffer.text(&buffer.start_iter(), &buffer.end_iter(), false);
    let parsed = parse_song_content(&text);
    state.scroll_events = parsed.scroll_events;
    state.end_line_index = parsed.end_line_index;
    println!("Found and sorted {} scroll events.", state.scroll_events.len());
}

fn toggle_scrolling_metronome(
    state_rc: &Rc<RefCell<AppState>>,
    widgets: &Widgets,
    is_updating_slider: &Rc<Cell<bool>>,
) {
    if widgets.loop_check.is_active() {
        return;
    }
    let is_running = state_rc.borrow().is_running;
    if is_running {
        stop_all(state_rc, widgets, is_updating_slider);
    } else {
        start_metronome_and_scrolling(state_rc, widgets, is_updating_slider);
    }
}

fn start_metronome_and_scrolling(
    state_rc: &Rc<RefCell<AppState>>,
    widgets: &Widgets,
    is_updating_slider: &Rc<Cell<bool>>,
) {
    stop_all(state_rc, widgets, is_updating_slider);

    {
        let mut state = state_rc.borrow_mut();
        prepare_scroll_data(&mut state, widgets);
        if state.total_time_seconds <= 0 {
            return;
        }
        state.is_running = true;
        state.is_paused = false;
        state.current_time_seconds = -1;
    }

    widgets.start_stop_button.add_css_class("running-btn");
    widgets.time_entry.set_text("0:00");
    is_updating_slider.set(true);
    widgets.time_slider.set_value(0.0);
    is_updating_slider.set(false);

    let bpm = widgets
        .bpm_entry
        .text()
        .parse::<u32>()
        .unwrap_or(120)
        .max(1);
    let warmup_ticks = widgets
        .warmup_entry
        .text()
        .parse::<u32>()
        .unwrap_or(4);

    let beat_interval = Duration::from_millis((60000.0 / bpm as f64).round() as u64);

    if warmup_ticks > 0 {
        state_rc.borrow_mut().warmup_remaining = warmup_ticks;
        if widgets.metronome_check.is_active() {
            state_rc.borrow().audio.play_tick();
        }

        let state_w = state_rc.clone();
        let wid_w = widgets.clone();
        let upd_w = is_updating_slider.clone();
        let warmup_source = glib::timeout_add_local(beat_interval, move || {
            let mut state = state_w.borrow_mut();
            if state.warmup_remaining > 1 {
                state.warmup_remaining -= 1;
                if wid_w.metronome_check.is_active() {
                    state.audio.play_tick();
                }
                glib::ControlFlow::Continue
            } else {
                state.warmup_remaining = 0;
                state.warmup_source = None;
                drop(state);
                start_main_process(&state_w, &wid_w, &upd_w);
                glib::ControlFlow::Break
            }
        });
        state_rc.borrow_mut().warmup_source = Some(warmup_source);
    } else {
        start_main_process(state_rc, widgets, is_updating_slider);
    }
}

fn start_main_process(
    state_rc: &Rc<RefCell<AppState>>,
    widgets: &Widgets,
    is_updating_slider: &Rc<Cell<bool>>,
) {
    {
        let mut state = state_rc.borrow_mut();
        if widgets.metronome_check.is_active() {
            state.audio.play_start_tick();
        }

        if widgets.mp3_check.is_active() && state.audio.current_mp3_path().is_some() {
            state.audio.play_mp3();
        }

    }

    schedule_main_metronome(state_rc, widgets);

    // Run first 1-sec tick
    update_timer(state_rc, widgets, is_updating_slider);

    // Schedule 1-sec recurring timer
    let state_timer = state_rc.clone();
    let wid_timer = widgets.clone();
    let upd_timer = is_updating_slider.clone();
    let timer_source = glib::timeout_add_local(Duration::from_millis(1000), move || {
        update_timer(&state_timer, &wid_timer, &upd_timer)
    });
    state_rc.borrow_mut().timer_source = Some(timer_source);
}

fn current_bpm_interval(widgets: &Widgets) -> Duration {
    let bpm = widgets
        .bpm_entry
        .text()
        .parse::<u32>()
        .unwrap_or(120)
        .max(1);
    Duration::from_millis((60000.0 / bpm as f64).round() as u64)
}

fn first_metronome_interval(widgets: &Widgets, beat_interval: Duration) -> Duration {
    let subdivisions = widgets.metronome_offset_spin.value_as_int() as i64;
    let beat_ms = beat_interval.as_millis() as i64;
    let offset_ms = beat_ms * subdivisions / 10;
    Duration::from_millis((beat_ms + offset_ms).max(1) as u64)
}

fn schedule_main_metronome(state_rc: &Rc<RefCell<AppState>>, widgets: &Widgets) {
    let beat_interval = current_bpm_interval(widgets);
    let first_interval = first_metronome_interval(widgets, beat_interval);
    if let Some(source) = state_rc.borrow_mut().metronome_source.take() {
        source.remove();
    }

    let state_first = state_rc.clone();
    let wid_first = widgets.clone();
    let first_source = glib::timeout_add_local_once(first_interval, move || {
        {
            let state = state_first.borrow();
            if wid_first.metronome_check.is_active() {
                state.audio.play_tick();
            }
        }

        let state_repeat = state_first.clone();
        let wid_repeat = wid_first.clone();
        let repeating_source = glib::timeout_add_local(beat_interval, move || {
            let state = state_repeat.borrow();
            if wid_repeat.metronome_check.is_active() {
                state.audio.play_tick();
            }
            glib::ControlFlow::Continue
        });
        state_first.borrow_mut().metronome_source = Some(repeating_source);
    });
    state_rc.borrow_mut().metronome_source = Some(first_source);
}

fn parse_loop_break_ticks(widgets: &Widgets) -> u32 {
    widgets
        .loop_break_entry
        .text()
        .trim()
        .parse::<u32>()
        .unwrap_or(0)
}

fn sync_loop_break_sensitivity(widgets: &Widgets) {
    let active = widgets.loop_check.is_active() || widgets.loop_section_check.is_active();
    widgets.loop_break_entry.set_sensitive(active);
}

fn previous_section_time(current_time: i32, events: &[ScrollEvent]) -> Option<i32> {
    let active_time = events
        .iter()
        .filter(|e| e.time_seconds <= current_time)
        .map(|e| e.time_seconds)
        .max()?;
    events
        .iter()
        .filter(|e| e.time_seconds < active_time)
        .map(|e| e.time_seconds)
        .max()
        .or(Some(active_time))
}

fn next_section_time(current_time: i32, events: &[ScrollEvent]) -> Option<i32> {
    events
        .iter()
        .filter(|e| e.time_seconds > current_time)
        .map(|e| e.time_seconds)
        .min()
}

fn current_section_bounds(
    time_seconds: i32,
    total_time_seconds: i32,
    events: &[ScrollEvent],
) -> Option<(i32, i32)> {
    let active_idx = events.iter().rposition(|e| e.time_seconds <= time_seconds)?;
    let start = events[active_idx].time_seconds;
    let end = events
        .iter()
        .filter(|e| e.time_seconds > start)
        .map(|e| e.time_seconds)
        .min()
        .unwrap_or(total_time_seconds);
    (end > start).then_some((start, end))
}

fn restart_main_timers(
    state_rc: &Rc<RefCell<AppState>>,
    widgets: &Widgets,
    is_updating_slider: &Rc<Cell<bool>>,
) {
    let mut state = state_rc.borrow_mut();

    if let Some(id) = state.metronome_source.take() {
        id.remove();
    }
    if let Some(id) = state.timer_source.take() {
        id.remove();
    }

    drop(state);
    schedule_main_metronome(state_rc, widgets);

    let state_timer = state_rc.clone();
    let wid_timer = widgets.clone();
    let upd_timer = is_updating_slider.clone();
    let timer_source = glib::timeout_add_local(Duration::from_millis(1000), move || {
        update_timer(&state_timer, &wid_timer, &upd_timer)
    });
    state_rc.borrow_mut().timer_source = Some(timer_source);
}

fn start_metronome_break<F>(
    state_rc: &Rc<RefCell<AppState>>,
    widgets: &Widgets,
    break_ticks: u32,
    on_complete: F,
) where
    F: Fn() + 'static,
{
    let beat_interval = current_bpm_interval(widgets);
    {
        let mut state = state_rc.borrow_mut();
        if let Some(id) = state.loop_break_source.take() {
            id.remove();
        }
        state.loop_break_remaining = break_ticks;
        if widgets.metronome_check.is_active() {
            state.audio.play_tick();
        }
    }

    let state_b = state_rc.clone();
    let wid_b = widgets.clone();
    let break_source = glib::timeout_add_local(beat_interval, move || {
        let mut state = state_b.borrow_mut();
        if state.loop_break_remaining > 1 {
            state.loop_break_remaining -= 1;
            if wid_b.metronome_check.is_active() {
                state.audio.play_tick();
            }
            glib::ControlFlow::Continue
        } else {
            state.loop_break_remaining = 0;
            state.loop_break_source = None;
            drop(state);
            on_complete();
            glib::ControlFlow::Break
        }
    });
    state_rc.borrow_mut().loop_break_source = Some(break_source);
}

fn update_timer(
    state_rc: &Rc<RefCell<AppState>>,
    widgets: &Widgets,
    is_updating_slider: &Rc<Cell<bool>>,
) -> glib::ControlFlow {
    let mut state = state_rc.borrow_mut();
    let prev_time = state.current_time_seconds;
    let next_time = prev_time + 1;
    let total = state.total_time_seconds;

    if widgets.loop_section_check.is_active() {
        if let Some((section_start, section_end)) =
            current_section_bounds(prev_time, total, &state.scroll_events)
        {
            if next_time >= section_end {
                state.current_time_seconds = section_start;
                widgets
                    .time_entry
                    .set_text(&format_seconds_to_time(section_start));
                is_updating_slider.set(true);
                widgets.time_slider.set_value(section_start as f64);
                is_updating_slider.set(false);
                scroll_to_time(section_start, &state, widgets);
                update_active_section(
                    section_start,
                    &state.scroll_events,
                    state.end_line_index,
                    widgets,
                );
                state.audio.seek_mp3(Duration::from_secs(section_start as u64));

                let break_ticks = parse_loop_break_ticks(widgets);
                if break_ticks > 0 {
                    state.audio.pause_mp3();
                    if let Some(id) = state.metronome_source.take() {
                        id.remove();
                    }
                    state.timer_source = None;
                    drop(state);

                    let state_done = state_rc.clone();
                    let wid_done = widgets.clone();
                    let upd_done = is_updating_slider.clone();
                    start_metronome_break(state_rc, widgets, break_ticks, move || {
                        {
                            let state = state_done.borrow();
                            if !state.is_running || state.is_paused {
                                return;
                            }
                            if wid_done.metronome_check.is_active() {
                                state.audio.play_start_tick();
                            }
                            if wid_done.mp3_check.is_active() {
                                state.audio.resume_mp3();
                            }
                        }
                        restart_main_timers(&state_done, &wid_done, &upd_done);
                    });
                    return glib::ControlFlow::Break;
                }

                if widgets.mp3_check.is_active() {
                    state.audio.resume_mp3();
                }
                return glib::ControlFlow::Continue;
            }
        }
    }

    state.current_time_seconds = next_time;
    let curr = next_time;

    widgets.time_entry.set_text(&format_seconds_to_time(curr));

    is_updating_slider.set(true);
    widgets.time_slider.set_value(curr as f64);
    is_updating_slider.set(false);

    for event in &state.scroll_events {
        if event.time_seconds == curr {
            let line_number = event.line_index;
            println!(
                "Time {}: Scrolling to line {}.",
                format_seconds_to_time(curr),
                line_number + 1
            );
            let target_line = (line_number as i32).saturating_sub(6);
            let buffer = &widgets.text_buffer;
            let mut iter = buffer
                .iter_at_line(target_line)
                .unwrap_or_else(|| buffer.start_iter());
            widgets.text_view.scroll_to_iter(&mut iter, 0.0, true, 0.0, 0.0);
        }
    }
    update_active_section(curr, &state.scroll_events, state.end_line_index, widgets);

    if curr >= total {
        println!("Total time reached. Stopping all.");
        drop(state);
        stop_all(state_rc, widgets, is_updating_slider);
        return glib::ControlFlow::Break;
    }

    glib::ControlFlow::Continue
}

fn seek_to_time(
    new_time: i32,
    state_rc: &Rc<RefCell<AppState>>,
    widgets: &Widgets,
    is_updating_slider: &Rc<Cell<bool>>,
) {
    let (should_restart_timers, should_restart_loop_timer) = {
        let mut state = state_rc.borrow_mut();
        if let Some(id) = state.loop_break_source.take() {
            id.remove();
            state.loop_break_remaining = 0;
        }
        let total = state.total_time_seconds;
        let clamped_time = new_time.clamp(0, total.max(0));
        state.current_time_seconds = clamped_time;

        widgets.time_entry.set_text(&format_seconds_to_time(clamped_time));

        is_updating_slider.set(true);
        widgets.time_slider.set_value(clamped_time as f64);
        is_updating_slider.set(false);

        scroll_to_time(clamped_time, &state, widgets);
        update_active_section(
            clamped_time,
            &state.scroll_events,
            state.end_line_index,
            widgets,
        );

        state.audio.seek_mp3(Duration::from_secs(clamped_time as u64));

        if ((state.is_running && !state.is_paused)
            || (state.is_loop_playing && !state.is_loop_paused))
            && widgets.mp3_check.is_active()
        {
            state.audio.resume_mp3();
        }
        (
            state.is_running && !state.is_paused && state.timer_source.is_none(),
            state.is_loop_playing && !state.is_loop_paused && state.loop_timer_source.is_none(),
        )
    };

    if should_restart_timers {
        restart_main_timers(state_rc, widgets, is_updating_slider);
    }
    if should_restart_loop_timer {
        start_loop_timer(state_rc, widgets, is_updating_slider);
    }
}

fn scroll_to_time(time_seconds: i32, state: &AppState, widgets: &Widgets) {
    let buffer = &widgets.text_buffer;
    let target_event = state
        .scroll_events
        .iter()
        .filter(|e| e.time_seconds <= time_seconds)
        .last();

    if let Some(event) = target_event {
        let line_number = event.line_index;
        let target_line = (line_number as i32).saturating_sub(6);
        let mut iter = buffer
            .iter_at_line(target_line)
            .unwrap_or_else(|| buffer.start_iter());
        widgets.text_view.scroll_to_iter(&mut iter, 0.0, true, 0.0, 0.0);
    } else {
        let mut iter = buffer.start_iter();
        widgets.text_view.scroll_to_iter(&mut iter, 0.0, true, 0.0, 0.0);
    }
}

fn compute_active_section_range(
    time_seconds: i32,
    events: &[ScrollEvent],
    end_line_index: Option<usize>,
    line_count: i32,
) -> Option<(i32, i32)> {
    let active_index = events.iter().rposition(|event| event.time_seconds <= time_seconds)?;
    let event = &events[active_index];
    if end_line_index.is_some_and(|end_idx| event.line_index >= end_idx) {
        return None;
    }
    let next_line = events
        .iter()
        .filter(|next| next.line_index > event.line_index)
        .map(|next| next.line_index)
        .chain(end_line_index.filter(|&line| line > event.line_index))
        .min();
    let start_line = event.line_index as i32;
    let end_line = next_line.map(|line| line as i32).unwrap_or(line_count);
    (start_line < end_line).then_some((start_line, end_line))
}

/// Highlights the text from the current timestamp marker up to the next marker or `[end]`.
fn update_active_section(
    time_seconds: i32,
    events: &[ScrollEvent],
    end_line_index: Option<usize>,
    widgets: &Widgets,
) {
    let buffer = &widgets.text_buffer;
    let next_range =
        compute_active_section_range(time_seconds, events, end_line_index, buffer.line_count());

    let previous_range = widgets.active_section_range.get();
    if previous_range == next_range {
        return;
    }
    if let Some((start_line, end_line)) = previous_range {
        apply_section_tag_to_lines(
            buffer,
            &widgets.active_section_tag,
            start_line,
            end_line,
            false,
        );
    }
    if let Some((start_line, end_line)) = next_range {
        apply_section_tag_to_lines(
            buffer,
            &widgets.active_section_tag,
            start_line,
            end_line,
            true,
        );
    }
    widgets.active_section_range.set(next_range);
    widgets.text_view.queue_draw();
}

fn apply_section_tag_to_lines(
    buffer: &TextBuffer,
    tag: &TextTag,
    start_line: i32,
    end_line: i32,
    apply: bool,
) {
    for line in start_line..end_line {
        let Some(start) = buffer.iter_at_line(line) else {
            break;
        };
        let end = buffer
            .iter_at_line(line + 1)
            .unwrap_or_else(|| buffer.end_iter());
        if start.offset() >= end.offset() {
            continue;
        }
        if apply {
            buffer.apply_tag(tag, &start, &end);
        } else {
            buffer.remove_tag(tag, &start, &end);
        }
    }
}

fn refresh_active_section(
    time_seconds: i32,
    events: &[ScrollEvent],
    end_line_index: Option<usize>,
    widgets: &Widgets,
) {
    let buffer = &widgets.text_buffer;
    let start = buffer.start_iter();
    let end = buffer.end_iter();
    buffer.remove_tag(&widgets.active_section_tag, &start, &end);
    widgets.active_section_range.set(None);
    update_active_section(time_seconds, events, end_line_index, widgets);
}

fn pause_resume(
    state_rc: &Rc<RefCell<AppState>>,
    widgets: &Widgets,
    is_updating_slider: &Rc<Cell<bool>>,
) {
    let mut state = state_rc.borrow_mut();
    if !state.is_running {
        return;
    }

    state.is_paused = !state.is_paused;
    if state.is_paused {
        state.audio.pause_mp3();

        if let Some(id) = state.timer_source.take() {
            id.remove();
        }
        if let Some(id) = state.metronome_source.take() {
            id.remove();
        }
        if let Some(id) = state.warmup_source.take() {
            id.remove();
        }
        if let Some(id) = state.loop_break_source.take() {
            id.remove();
        }
        state.loop_break_remaining = 0;

        widgets
            .pause_button
            .set_icon_name("media-playback-start-symbolic");
        widgets
            .pause_button
            .set_tooltip_text(Some("Resume (Ctrl+Space)"));
        println!("Paused.");
    } else {
        if widgets.mp3_check.is_active() {
            state.audio.resume_mp3();
        }
        drop(state);

        restart_main_timers(state_rc, widgets, is_updating_slider);

        widgets
            .pause_button
            .set_icon_name("media-playback-pause-symbolic");
        widgets
            .pause_button
            .set_tooltip_text(Some("Pause / Resume (Ctrl+Space)"));
        println!("Resumed.");
    }
}

fn stop_all(
    state_rc: &Rc<RefCell<AppState>>,
    widgets: &Widgets,
    is_updating_slider: &Rc<Cell<bool>>,
) {
    let mut state = state_rc.borrow_mut();
    state.is_running = false;
    state.is_paused = false;
    state.current_time_seconds = 0;
    update_active_section(0, &state.scroll_events, state.end_line_index, widgets);

    state.audio.stop_mp3();

    if let Some(id) = state.warmup_source.take() {
        id.remove();
        println!("Warmup stopped.");
    }

    if let Some(id) = state.timer_source.take() {
        id.remove();
        println!("Main timer stopped.");
    }

    if let Some(id) = state.metronome_source.take() {
        id.remove();
        println!("Metronome stopped.");
    }

    if let Some(id) = state.loop_break_source.take() {
        id.remove();
        println!("Loop break stopped.");
    }
    state.loop_break_remaining = 0;

    widgets.start_stop_button.remove_css_class("running-btn");
    widgets
        .pause_button
        .set_icon_name("media-playback-pause-symbolic");
    widgets
        .pause_button
        .set_tooltip_text(Some("Pause / Resume (Ctrl+Space)"));
    widgets.time_entry.set_text("0:00");

    is_updating_slider.set(true);
    widgets.time_slider.set_value(0.0);
    is_updating_slider.set(false);

    let mut iter = widgets.text_buffer.start_iter();
    widgets.text_view.scroll_to_iter(&mut iter, 0.0, true, 0.0, 0.0);
}

fn current_loop_bounds(state: &AppState, widgets: &Widgets) -> Result<(i32, i32), &'static str> {
    let max_seconds = (state.total_time_seconds > 0).then_some(state.total_time_seconds);
    parse_loop_bounds(
        &widgets.loop_start_entry.text(),
        &widgets.loop_end_entry.text(),
        max_seconds,
    )
}

fn start_loop_timer(
    state_rc: &Rc<RefCell<AppState>>,
    widgets: &Widgets,
    is_updating_slider: &Rc<Cell<bool>>,
) {
    let state_t = state_rc.clone();
    let wid_t = widgets.clone();
    let upd_t = is_updating_slider.clone();
    let source = glib::timeout_add_local(Duration::from_millis(50), move || {
        let mut state = state_t.borrow_mut();
        if !state.is_loop_playing || state.is_loop_paused {
            state.loop_timer_source = None;
            return glib::ControlFlow::Break;
        }

        // Keep using the last valid bounds if the user is mid-edit.
        if let Ok(bounds) = current_loop_bounds(&state, &wid_t) {
            state.loop_bounds = bounds;
        }
        let (loop_start, loop_end) = state.loop_bounds;
        if loop_end <= loop_start {
            state.loop_timer_source = None;
            return glib::ControlFlow::Break;
        }

        let pos = state.audio.mp3_position();
        let is_empty = state.audio.is_mp3_empty();
        if is_empty || pos >= Duration::from_secs(loop_end as u64) {
            state.audio.seek_mp3(Duration::from_secs(loop_start as u64));
            state.current_time_seconds = loop_start;
            wid_t
                .time_entry
                .set_text(&format_seconds_to_time(loop_start));
            upd_t.set(true);
            wid_t.time_slider.set_value(loop_start as f64);
            upd_t.set(false);
            scroll_to_time(loop_start, &state, &wid_t);
            update_active_section(
                loop_start,
                &state.scroll_events,
                state.end_line_index,
                &wid_t,
            );

            let break_ticks = parse_loop_break_ticks(&wid_t);
            if break_ticks > 0 {
                state.audio.pause_mp3();
                state.loop_timer_source = None;
                drop(state);

                let state_done = state_t.clone();
                let wid_done = wid_t.clone();
                let upd_done = upd_t.clone();
                start_metronome_break(&state_t, &wid_t, break_ticks, move || {
                    {
                        let state = state_done.borrow();
                        if !state.is_loop_playing || state.is_loop_paused {
                            return;
                        }
                        if wid_done.metronome_check.is_active() {
                            state.audio.play_start_tick();
                        }
                        state.audio.resume_mp3();
                    }
                    start_loop_timer(&state_done, &wid_done, &upd_done);
                });
                return glib::ControlFlow::Break;
            }

            state.audio.resume_mp3();
            return glib::ControlFlow::Continue;
        }

        let curr_sec = pos.as_secs() as i32;
        if curr_sec != state.current_time_seconds {
            state.current_time_seconds = curr_sec;
            wid_t
                .time_entry
                .set_text(&format_seconds_to_time(curr_sec));
            upd_t.set(true);
            wid_t.time_slider.set_value(curr_sec as f64);
            upd_t.set(false);
            update_active_section(curr_sec, &state.scroll_events, state.end_line_index, &wid_t);
            for event in &state.scroll_events {
                if event.time_seconds == curr_sec {
                    let target_line = (event.line_index as i32).saturating_sub(6);
                    let buffer = &wid_t.text_buffer;
                    let mut iter = buffer
                        .iter_at_line(target_line)
                        .unwrap_or_else(|| buffer.start_iter());
                    wid_t.text_view.scroll_to_iter(&mut iter, 0.0, true, 0.0, 0.0);
                }
            }
        }

        glib::ControlFlow::Continue
    });
    state_rc.borrow_mut().loop_timer_source = Some(source);
}

fn toggle_loop_play_pause(
    state_rc: &Rc<RefCell<AppState>>,
    widgets: &Widgets,
    is_updating_slider: &Rc<Cell<bool>>,
) {
    if !widgets.loop_check.is_active() {
        return;
    }

    let (is_playing, is_paused) = {
        let s = state_rc.borrow();
        (s.is_loop_playing, s.is_loop_paused)
    };

    if is_playing && !is_paused {
        let mut state = state_rc.borrow_mut();
        state.is_loop_paused = true;
        state.audio.pause_mp3();
        if let Some(id) = state.loop_timer_source.take() {
            id.remove();
        }
        if let Some(id) = state.loop_break_source.take() {
            id.remove();
        }
        state.loop_break_remaining = 0;
        widgets.loop_play_button.set_label("Play");
        widgets.loop_play_button.remove_css_class("running-btn");
        println!("Loop paused.");
        return;
    }

    if is_playing && is_paused {
        let bounds = {
            let state = state_rc.borrow();
            current_loop_bounds(&state, widgets)
        };
        let (loop_start, loop_end) = match bounds {
            Ok(b) => b,
            Err(msg) => {
                eprintln!("{}", msg);
                widgets.loop_play_button.set_tooltip_text(Some(msg));
                return;
            }
        };
        {
            let mut state = state_rc.borrow_mut();
            state.loop_bounds = (loop_start, loop_end);
            state.is_loop_paused = false;
            state.audio.resume_mp3();
        }
        widgets.loop_play_button.set_label("Pause");
        widgets.loop_play_button.add_css_class("running-btn");
        widgets
            .loop_play_button
            .set_tooltip_text(Some("Play / Pause loop"));
        start_loop_timer(state_rc, widgets, is_updating_slider);
        println!("Loop resumed.");
        return;
    }

    let (bounds, has_mp3) = {
        let state = state_rc.borrow();
        (
            current_loop_bounds(&state, widgets),
            state.audio.current_mp3_path().is_some(),
        )
    };
    if !has_mp3 {
        let msg = "No MP3 loaded to loop";
        eprintln!("{}", msg);
        widgets.loop_play_button.set_tooltip_text(Some(msg));
        return;
    }
    let (loop_start, loop_end) = match bounds {
        Ok(b) => b,
        Err(msg) => {
            eprintln!("{}", msg);
            widgets.loop_play_button.set_tooltip_text(Some(msg));
            return;
        }
    };

    {
        let mut state = state_rc.borrow_mut();
        state.loop_bounds = (loop_start, loop_end);
        state.is_loop_playing = true;
        state.is_loop_paused = false;
        state.current_time_seconds = loop_start;
        state.audio.seek_mp3(Duration::from_secs(loop_start as u64));
        state.audio.resume_mp3();
        scroll_to_time(loop_start, &state, widgets);
        update_active_section(
            loop_start,
            &state.scroll_events,
            state.end_line_index,
            widgets,
        );
    }

    widgets
        .time_entry
        .set_text(&format_seconds_to_time(loop_start));
    is_updating_slider.set(true);
    widgets.time_slider.set_value(loop_start as f64);
    is_updating_slider.set(false);
    widgets.loop_play_button.set_label("Pause");
    widgets.loop_play_button.add_css_class("running-btn");
    widgets
        .loop_play_button
        .set_tooltip_text(Some("Play / Pause loop"));

    start_loop_timer(state_rc, widgets, is_updating_slider);
    println!(
        "Loop started: {} -> {}.",
        format_seconds_to_time(loop_start),
        format_seconds_to_time(loop_end)
    );
}

fn stop_loop(state_rc: &Rc<RefCell<AppState>>, widgets: &Widgets) {
    let mut state = state_rc.borrow_mut();
    let was_active = state.is_loop_playing
        || state.loop_timer_source.is_some()
        || state.loop_break_source.is_some();
    state.is_loop_playing = false;
    state.is_loop_paused = false;
    if let Some(id) = state.loop_timer_source.take() {
        id.remove();
    }
    if let Some(id) = state.loop_break_source.take() {
        id.remove();
    }
    state.loop_break_remaining = 0;
    if was_active {
        state.audio.stop_mp3();
        println!("Loop stopped.");
    }
    widgets.loop_play_button.set_label("Play");
    widgets.loop_play_button.remove_css_class("running-btn");
    widgets
        .loop_play_button
        .set_tooltip_text(Some("Play / Pause loop"));
}

/// Updates the total song time in state, text entry, and scrubber slider without marking it as manually edited.
fn set_total_time(total_seconds: i32, state_rc: &Rc<RefCell<AppState>>, widgets: &Widgets) {
    let clamped = total_seconds.max(1);
    state_rc.borrow_mut().total_time_seconds = clamped;
    widgets.is_updating_total_time.set(true);
    widgets
        .total_time_entry
        .set_text(&format_seconds_to_time(clamped));
    widgets.is_updating_total_time.set(false);
    widgets.time_slider.set_range(0.0, clamped as f64);
}

/// Resolves the total song time in seconds and whether it was explicitly specified by `TIME:`.
/// Falls back to the audio file's duration when `TIME:` is absent, or 3 minutes otherwise.
fn resolve_song_total_time(
    parsed_total_time: Option<i32>,
    track_path: Option<&Path>,
) -> (i32, bool) {
    if let Some(total_time) = parsed_total_time.filter(|&t| t > 0) {
        return (total_time, true);
    }
    if let Some(mp3_path) = track_path {
        if let Some(duration_secs) = get_audio_duration_seconds(mp3_path) {
            return (duration_secs, false);
        }
    }
    (DEFAULT_TOTAL_TIME_SECONDS, false)
}

/// Updates the active audio path and defaults total time to its duration when no explicit time is set.
fn apply_mp3_path_change(
    mp3_path: Option<PathBuf>,
    state_rc: &Rc<RefCell<AppState>>,
    widgets: &Widgets,
) {
    let has_explicit_time = {
        let mut state = state_rc.borrow_mut();
        state.audio.set_mp3_path(mp3_path.clone());
        state.has_explicit_time
    };
    if has_explicit_time {
        return;
    }
    match mp3_path.as_deref() {
        Some(path) => {
            if let Some(duration_secs) = get_audio_duration_seconds(path) {
                set_total_time(duration_secs, state_rc, widgets);
            }
        }
        None => {
            set_total_time(DEFAULT_TOTAL_TIME_SECONDS, state_rc, widgets);
        }
    }
}

fn hide_chord_hover(widgets: &Widgets) {
    if let Some(id) = widgets.hover_timer.borrow_mut().take() {
        id.remove();
    }
    widgets.hover_anchor.set(None);
    if widgets.hover_popup.is_visible() {
        widgets.hover_popup.set_visible(false);
    }
}

fn load_file_content(
    path: &Path,
    state_rc: &Rc<RefCell<AppState>>,
    widgets: &Widgets,
    is_updating_slider: &Rc<Cell<bool>>,
) {
    hide_chord_hover(widgets);
    match std::fs::read_to_string(path) {
        Ok(content) => {
            stop_loop(state_rc, widgets);
            stop_all(state_rc, widgets, is_updating_slider);

            widgets.is_loading_file.set(true);
            set_format_active(widgets, FormatKind::Bold, false);
            set_format_active(widgets, FormatKind::Italic, false);
            set_format_active(widgets, FormatKind::Underline, false);
            let buf_start = widgets.text_buffer.start_iter();
            let buf_end = widgets.text_buffer.end_iter();
            widgets
                .text_buffer
                .remove_tag(&widgets.bold_tag, &buf_start, &buf_end);
            widgets
                .text_buffer
                .remove_tag(&widgets.italic_tag, &buf_start, &buf_end);
            widgets
                .text_buffer
                .remove_tag(&widgets.underline_tag, &buf_start, &buf_end);
            widgets.text_buffer.set_text(&content);
            widgets.active_section_range.set(None);
            widgets.is_loading_file.set(false);
            state_rc.borrow_mut().current_file_path = Some(path.to_path_buf());
            let file_name = path
                .file_name()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| "Untitled".to_string());
            widgets
                .window
                .set_title(Some(&format!("Mikes Music Scroller - {}", file_name)));

            println!("Loaded file: {:?}", path);

            let parsed = parse_song_content(&content);

            if let Some(bpm) = parsed.bpm {
                widgets.bpm_entry.set_text(&bpm.to_string());
                println!("BPM found in file and updated to: {}", bpm);
            }

            let track_path = match parsed.track {
                Some(ref track) if track.eq_ignore_ascii_case("none") => {
                    println!("Track set to NONE. No MP3 will be loaded.");
                    None
                }
                Some(ref track) => {
                    let resolved = resolve_mp3_path(track, path.parent());
                    println!("Loaded MP3 from track: {:?}", resolved);
                    Some(resolved)
                }
                None => {
                    println!("No TRACK specified in the file.");
                    None
                }
            };

            let (total_time, explicit_time) =
                resolve_song_total_time(parsed.total_time_seconds, track_path.as_deref());
            state_rc.borrow_mut().has_explicit_time = explicit_time;
            set_total_time(total_time, state_rc, widgets);
            if explicit_time {
                println!("Total Time found in file and updated to: {}", total_time);
            } else if track_path.is_some() && total_time != DEFAULT_TOTAL_TIME_SECONDS {
                println!(
                    "Total Time defaulted to audio file duration: {} ({})",
                    total_time,
                    format_seconds_to_time(total_time)
                );
            }

            widgets.is_updating_mp3.set(true);
            match track_path {
                Some(ref mp3_path) => {
                    widgets
                        .mp3_path_entry
                        .set_text(&mp3_path.to_string_lossy());
                    state_rc
                        .borrow_mut()
                        .audio
                        .set_mp3_path(Some(mp3_path.clone()));
                }
                None => {
                    widgets.mp3_path_entry.set_text("");
                    state_rc.borrow_mut().audio.set_mp3_path(None);
                }
            }
            widgets.is_updating_mp3.set(false);

            let image_path = match parsed.cc {
                Some(ref cc) if cc.eq_ignore_ascii_case("none") => {
                    println!("CC set to NONE. No image will be loaded.");
                    None
                }
                Some(ref cc) => {
                    let resolved = resolve_image_path(cc, path.parent());
                    println!("Loaded image from CC: {:?}", resolved);
                    Some(resolved)
                }
                None => None,
            };

            match image_path {
                Some(ref img_path) => {
                    widgets
                        .image_path_entry
                        .set_text(&img_path.to_string_lossy());
                }
                None => {
                    widgets.image_path_entry.set_text("");
                }
            }

            apply_syntax_highlighting(widgets);

            let fmt_ranges = load_formatting_sidecar(path);
            if !fmt_ranges.is_empty() {
                apply_formatting_ranges(widgets, &fmt_ranges);
                println!("Applied {} formatting ranges from sidecar.", fmt_ranges.len());
            }
            sync_format_state_from_cursor(widgets);

            // Re-parse scroll events for seeking
            {
                let mut state = state_rc.borrow_mut();
                state.scroll_events = parsed.scroll_events;
                state.end_line_index = parsed.end_line_index;
            }
            {
                let state = state_rc.borrow();
                update_active_section(
                    state.current_time_seconds,
                    &state.scroll_events,
                    state.end_line_index,
                    widgets,
                );
            }

            // Load remembered chord variants for hover previews
            *widgets.selected_chord_variants.borrow_mut() = load_chord_variants(path);

            // Keep an open Chords window synchronized with the newly loaded song
            if let Some(cw) = widgets.chords_window.borrow().as_ref() {
                if cw.is_visible() {
                    cw.refresh(&content, Some(path.to_path_buf()));
                }
            }
        }
        Err(e) => eprintln!("Error loading file {:?}: {}", path, e),
    }
}

fn get_app_dir() -> PathBuf {
    // 1. Walk up from current executable to find the directory named "music_scroller" or containing songs/Cargo.toml
    if let Ok(exe_path) = std::env::current_exe() {
        let mut curr = exe_path.parent();
        while let Some(dir) = curr {
            if dir.file_name().map_or(false, |n| n == "music_scroller")
                || dir.join("Cargo.toml").exists()
                || dir.join("songs").exists()
            {
                return dir.to_path_buf();
            }
            curr = dir.parent();
        }
    }

    // 2. Check current working directory
    if let Ok(cwd) = std::env::current_dir() {
        if cwd.file_name().map_or(false, |n| n == "music_scroller")
            || cwd.join("Cargo.toml").exists()
            || cwd.join("songs").exists()
        {
            return cwd;
        }
    }

    // 3. Check ~/music_scroller
    if let Some(home) = std::env::var_os("HOME") {
        let candidate = Path::new(&home).join("music_scroller");
        if candidate.exists() {
            return candidate;
        }
    }

    // Fallback to current working directory or "."
    std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
}

/// Resolves a relative or absolute asset filename against the song directory, app directory,
/// `songs` subdirectory, current working directory, and a user home subdirectory.
fn resolve_asset_path(file_name: &str, song_dir: Option<&Path>, home_subdir: &str) -> PathBuf {
    let p = Path::new(file_name);
    if p.is_absolute() && p.exists() {
        return p.to_path_buf();
    }
    if let Some(dir) = song_dir {
        let in_song_dir = dir.join(p);
        if in_song_dir.exists() {
            return in_song_dir;
        }
    }
    let app_dir = get_app_dir();
    let in_app_dir = app_dir.join(p);
    if in_app_dir.exists() {
        return in_app_dir;
    }
    let in_app_songs = app_dir.join("songs").join(p);
    if in_app_songs.exists() {
        return in_app_songs;
    }
    if let Ok(cwd) = std::env::current_dir() {
        let in_cwd = cwd.join(p);
        if in_cwd.exists() {
            return in_cwd;
        }
    }
    if let Some(home) = std::env::var_os("HOME") {
        let in_home_sub = Path::new(&home).join(home_subdir).join(p);
        if in_home_sub.exists() {
            return in_home_sub;
        }
    }
    if let Some(dir) = song_dir {
        dir.join(p)
    } else {
        p.to_path_buf()
    }
}

fn resolve_mp3_path(track: &str, song_dir: Option<&Path>) -> PathBuf {
    resolve_asset_path(track, song_dir, "Music")
}

/// Resolves an image filename from a `CC:` line or entry box using the same default search locations.
fn resolve_image_path(image: &str, song_dir: Option<&Path>) -> PathBuf {
    resolve_asset_path(image, song_dir, "Pictures")
}

/// Validates a new song name and returns `(song_dir, song_txt_path)` inside `<app_dir>/songs/`.
fn resolve_new_song_paths(app_dir: &Path, raw_name: &str) -> Result<(PathBuf, PathBuf), &'static str> {
    let trimmed = raw_name.trim();
    let name = if trimmed.len() >= 4 && trimmed[trimmed.len() - 4..].eq_ignore_ascii_case(".txt") {
        trimmed[..trimmed.len() - 4].trim()
    } else {
        trimmed
    };

    if name.is_empty() {
        return Err("Please enter a song name.");
    }
    if name == "." || name == ".." || name.contains('/') || name.contains('\\') || name.contains('\0') {
        return Err("Song name cannot contain path separators or be '.' / '..'.");
    }

    let song_dir = app_dir.join("songs").join(name);
    let song_file = song_dir.join(format!("{}.txt", name));
    Ok((song_dir, song_file))
}

fn new_song_template(song_name: &str) -> String {
    format!("CC: {}.jpg\nTIME:\nBPM:\nTRACK:\nTUNING:\nCAPO:\n", song_name)
}

fn new_file_dialog(
    state_rc: &Rc<RefCell<AppState>>,
    widgets: &Widgets,
    is_updating_slider: &Rc<Cell<bool>>,
) {
    let dialog = gtk4::Window::builder()
        .title("New Song File")
        .transient_for(&widgets.window)
        .modal(true)
        .resizable(false)
        .default_width(380)
        .build();

    let content = GtkBox::new(Orientation::Vertical, 10);
    content.set_margin_start(16);
    content.set_margin_end(16);
    content.set_margin_top(16);
    content.set_margin_bottom(16);

    let prompt_label = Label::new(Some("Song name:"));
    prompt_label.set_halign(gtk4::Align::Start);
    content.append(&prompt_label);

    let name_entry = Entry::builder()
        .placeholder_text("e.g. Drive")
        .activates_default(true)
        .hexpand(true)
        .build();
    content.append(&name_entry);

    let error_label = Label::new(None);
    error_label.set_halign(gtk4::Align::Start);
    error_label.set_wrap(true);
    error_label.set_visible(false);
    content.append(&error_label);

    let button_row = GtkBox::new(Orientation::Horizontal, 8);
    button_row.set_halign(gtk4::Align::End);
    button_row.set_margin_top(6);

    let cancel_btn = Button::builder().label("Cancel").build();
    let create_btn = Button::builder().label("Create").build();
    create_btn.add_css_class("suggested-action");
    button_row.append(&cancel_btn);
    button_row.append(&create_btn);
    content.append(&button_row);

    dialog.set_child(Some(&content));
    dialog.set_default_widget(Some(&create_btn));

    let dlg_cancel = dialog.clone();
    cancel_btn.connect_clicked(move |_| {
        dlg_cancel.close();
    });

    let dlg_key = dialog.clone();
    let key_ctrl = EventControllerKey::new();
    key_ctrl.connect_key_pressed(move |_ctrl, keyval, _keycode, _modifier| {
        if keyval == gdk::Key::Escape {
            dlg_key.close();
            return glib::Propagation::Stop;
        }
        glib::Propagation::Proceed
    });
    dialog.add_controller(key_ctrl);

    let state_c = state_rc.clone();
    let wid_c = widgets.clone();
    let upd_c = is_updating_slider.clone();
    let entry_c = name_entry.clone();
    let err_c = error_label.clone();
    let dlg_c = dialog.clone();
    create_btn.connect_clicked(move |_| {
        let raw_name = entry_c.text();
        let (song_dir, song_file) = match resolve_new_song_paths(&get_app_dir(), &raw_name) {
            Ok(paths) => paths,
            Err(msg) => {
                err_c.set_text(msg);
                err_c.set_visible(true);
                return;
            }
        };

        if song_file.exists() {
            err_c.set_text(&format!(
                "A song file already exists at:\n{}",
                song_file.display()
            ));
            err_c.set_visible(true);
            return;
        }

        if let Err(e) = std::fs::create_dir_all(&song_dir) {
            err_c.set_text(&format!("Failed to create folder: {}", e));
            err_c.set_visible(true);
            return;
        }

        let song_name = song_file
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| raw_name.trim().to_string());
        let template = new_song_template(&song_name);
        if let Err(e) = std::fs::write(&song_file, template) {
            err_c.set_text(&format!("Failed to create file: {}", e));
            err_c.set_visible(true);
            return;
        }

        println!("Created new song file: {:?}", song_file);
        load_file_content(&song_file, &state_c, &wid_c, &upd_c);
        wid_c.text_view.grab_focus();
        dlg_c.close();
    });

    name_entry.grab_focus();
    dialog.present();
}

fn open_file(
    state_rc: &Rc<RefCell<AppState>>,
    widgets: &Widgets,
    is_updating_slider: &Rc<Cell<bool>>,
) {
    let dialog = FileDialog::builder().title("Open Song File").build();
    let filter = FileFilter::new();
    filter.add_pattern("*.txt");
    filter.set_name(Some("Text Files (*.txt)"));
    let filters = gio::ListStore::new::<FileFilter>();
    filters.append(&filter);
    dialog.set_filters(Some(&filters));

    let songs_dir = get_app_dir().join("songs");
    let initial_dir = if songs_dir.exists() {
        songs_dir
    } else {
        get_app_dir()
    };
    dialog.set_initial_folder(Some(&gio::File::for_path(&initial_dir)));

    let state_c = state_rc.clone();
    let wid_c = widgets.clone();
    let upd_c = is_updating_slider.clone();
    dialog.open(Some(&widgets.window), gio::Cancellable::NONE, move |result| {
        if let Ok(file) = result {
            if let Some(path) = file.path() {
                load_file_content(&path, &state_c, &wid_c, &upd_c);
            }
        }
    });
}

fn write_buffer_to_file(widgets: &Widgets, path: &Path) -> bool {
    let buffer = &widgets.text_buffer;
    let content = buffer.text(&buffer.start_iter(), &buffer.end_iter(), false);
    if let Err(e) = std::fs::write(path, content) {
        eprintln!("Error saving file {:?}: {}", path, e);
        false
    } else {
        let ranges = collect_formatting_ranges(widgets);
        if let Err(e) = save_formatting_sidecar(path, &ranges) {
            eprintln!("Error saving formatting sidecar for {:?}: {}", path, e);
        }
        println!("File saved: {:?}", path);
        true
    }
}

fn save_file(state_rc: &Rc<RefCell<AppState>>, widgets: &Widgets) {
    let current_path = state_rc.borrow().current_file_path.clone();
    if let Some(path) = current_path {
        write_buffer_to_file(widgets, &path);
    } else {
        save_file_as(state_rc, widgets);
    }
}

fn save_file_as(state_rc: &Rc<RefCell<AppState>>, widgets: &Widgets) {
    let dialog = FileDialog::builder().title("Save Song As").build();
    let filter = FileFilter::new();
    filter.add_pattern("*.txt");
    filter.set_name(Some("Text Files (*.txt)"));
    let filters = gio::ListStore::new::<FileFilter>();
    filters.append(&filter);
    dialog.set_filters(Some(&filters));

    let current_path = state_rc.borrow().current_file_path.clone();
    let songs_dir = get_app_dir().join("songs");
    let default_dir = if songs_dir.exists() {
        songs_dir
    } else {
        get_app_dir()
    };
    let initial_dir = current_path
        .as_deref()
        .and_then(|p| p.parent())
        .filter(|p| p.exists())
        .map(Path::to_path_buf)
        .unwrap_or(default_dir);
    let initial_name = current_path
        .as_deref()
        .and_then(|p| p.file_name())
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "untitled.txt".to_string());
    dialog.set_initial_folder(Some(&gio::File::for_path(&initial_dir)));
    dialog.set_initial_name(Some(&initial_name));

    let state_c = state_rc.clone();
    let wid_c = widgets.clone();
    dialog.save(Some(&widgets.window), gio::Cancellable::NONE, move |result| {
        if let Ok(file) = result {
            if let Some(path) = file.path() {
                if write_buffer_to_file(&wid_c, &path) {
                    state_c.borrow_mut().current_file_path = Some(path.clone());
                    let file_name = path
                        .file_name()
                        .map(|s| s.to_string_lossy().to_string())
                        .unwrap_or_else(|| "Untitled".to_string());
                    wid_c
                        .window
                        .set_title(Some(&format!("Mikes Music Scroller - {}", file_name)));
                }
            }
        }
    });
}

fn reload(
    state_rc: &Rc<RefCell<AppState>>,
    widgets: &Widgets,
    is_updating_slider: &Rc<Cell<bool>>,
) {
    let current_path = state_rc.borrow().current_file_path.clone();
    if let Some(path) = current_path {
        println!("Reloading file: {:?}", path);
        load_file_content(&path, state_rc, widgets, is_updating_slider);
    } else {
        println!("No file is currently open to reload.");
    }
}

/// Returns the initial folder for media file dialogs, defaulting to the application directory.
fn resolve_dialog_initial_folder(current_entry: &str) -> PathBuf {
    let app_dir = get_app_dir();
    let trimmed = current_entry.trim();
    if !trimmed.is_empty() {
        let p = Path::new(trimmed);
        if p.exists() {
            if p.is_dir() {
                return p.to_path_buf();
            }
            if let Some(parent) = p.parent() {
                return parent.to_path_buf();
            }
        }
    }
    app_dir
}

fn load_mp3_dialog(state_rc: &Rc<RefCell<AppState>>, widgets: &Widgets) {
    let dialog = FileDialog::builder().title("Import MP3 File").build();
    let filter = FileFilter::new();
    filter.add_pattern("*.mp3");
    filter.set_name(Some("MP3 Files (*.mp3)"));
    let filters = gio::ListStore::new::<FileFilter>();
    filters.append(&filter);
    dialog.set_filters(Some(&filters));

    let initial_folder = resolve_dialog_initial_folder(&widgets.mp3_path_entry.text());
    dialog.set_initial_folder(Some(&gio::File::for_path(&initial_folder)));

    let state_c = state_rc.clone();
    let wid_c = widgets.clone();
    dialog.open(Some(&widgets.window), gio::Cancellable::NONE, move |result| {
        if let Ok(file) = result {
            if let Some(source_path) = file.path() {
                let app_dir = get_app_dir();
                let destination_dir = state_c
                    .borrow()
                    .current_file_path
                    .as_deref()
                    .and_then(Path::parent)
                    .map(Path::to_path_buf)
                    .unwrap_or_else(|| app_dir.join("songs"));
                let Some(file_name) = source_path.file_name() else {
                    eprintln!("Cannot import MP3 without a filename: {:?}", source_path);
                    return;
                };
                let destination_path = destination_dir.join(file_name);
                let result = std::fs::create_dir_all(&destination_dir)
                    .and_then(|_| std::fs::copy(&source_path, &destination_path));
                match result {
                    Ok(_) => {
                        set_track_in_editor(&wid_c.text_buffer, &file_name.to_string_lossy());
                        wid_c.is_updating_mp3.set(true);
                        wid_c.mp3_path_entry.set_text(&destination_path.to_string_lossy());
                        wid_c.is_updating_mp3.set(false);
                        apply_mp3_path_change(Some(destination_path.clone()), &state_c, &wid_c);
                        println!("Imported MP3 to: {:?}", destination_path);
                    }
                    Err(error) => eprintln!("Failed to import MP3 {:?}: {}", source_path, error),
                }
            }
        }
    });
}

fn set_track_in_editor(buffer: &TextBuffer, file_name: &str) {
    let content = buffer.text(&buffer.start_iter(), &buffer.end_iter(), false).to_string();
    let mut lines: Vec<String> = content.lines().map(str::to_owned).collect();
    if let Some(track_line) = lines.iter_mut().find(|line| {
        line.get(..6).map_or(false, |prefix| prefix.eq_ignore_ascii_case("TRACK:"))
    }) {
        *track_line = format!("TRACK: {}", file_name);
    } else {
        lines.push(format!("TRACK: {}", file_name));
    }
    buffer.set_text(&lines.join("\n"));
}

/// Opens a file chooser dialog for selecting an image file, defaulting to the same location as MP3s.
fn load_image_dialog(widgets: &Widgets) {
    let dialog = FileDialog::builder().title("Select Image File").build();
    let image_filter = FileFilter::new();
    for pattern in [
        "*.png", "*.PNG", "*.jpg", "*.JPG", "*.jpeg", "*.JPEG", "*.gif", "*.GIF", "*.bmp",
        "*.BMP", "*.webp", "*.WEBP", "*.svg", "*.SVG",
    ] {
        image_filter.add_pattern(pattern);
    }
    image_filter.set_name(Some("Image Files"));

    let all_filter = FileFilter::new();
    all_filter.add_pattern("*");
    all_filter.set_name(Some("All Files"));

    let filters = gio::ListStore::new::<FileFilter>();
    filters.append(&image_filter);
    filters.append(&all_filter);
    dialog.set_filters(Some(&filters));

    let initial_folder = resolve_dialog_initial_folder(&widgets.image_path_entry.text());
    dialog.set_initial_folder(Some(&gio::File::for_path(&initial_folder)));

    let wid_c = widgets.clone();
    dialog.open(Some(&widgets.window), gio::Cancellable::NONE, move |result| {
        if let Ok(file) = result {
            if let Some(path) = file.path() {
                wid_c.image_path_entry.set_text(&path.to_string_lossy());
                println!("Selected image: {:?}", path);
            }
        }
    });
}

/// Launches the image specified in the image path entry with `xdg-open`.
fn open_image_with_xdg(state_rc: &Rc<RefCell<AppState>>, widgets: &Widgets) {
    let text = widgets.image_path_entry.text().trim().to_string();
    if text.is_empty() {
        println!("No image path specified.");
        return;
    }

    let song_dir = state_rc
        .borrow()
        .current_file_path
        .as_deref()
        .and_then(|p| p.parent())
        .map(Path::to_path_buf);
    let resolved = resolve_image_path(&text, song_dir.as_deref());
    if !resolved.exists() {
        eprintln!("Image file not found: {:?}", resolved);
        return;
    }

    match std::process::Command::new("xdg-open").arg(&resolved).spawn() {
        Ok(mut child) => {
            println!("Opening image with xdg-open: {:?}", resolved);
            std::thread::spawn(move || {
                let _ = child.wait();
            });
        }
        Err(e) => {
            eprintln!("Failed to launch xdg-open for {:?}: {}", resolved, e);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_compute_active_section_range_respects_end_marker() {
        let events = vec![
            ScrollEvent { time_seconds: 0, line_index: 2 },
            ScrollEvent { time_seconds: 30, line_index: 8 },
            ScrollEvent { time_seconds: 90, line_index: 16 },
        ];
        // Without [end], section stops at next marker (line 16), and last section runs to end (line 20)
        assert_eq!(compute_active_section_range(35, &events, None, 20), Some((8, 16)));
        assert_eq!(compute_active_section_range(95, &events, None, 20), Some((16, 20)));
        // With [end] on line 12, highlight stops before line 12
        assert_eq!(compute_active_section_range(35, &events, Some(12), 20), Some((8, 12)));
        // Earlier section still stops at next section marker before [end]
        assert_eq!(compute_active_section_range(10, &events, Some(12), 20), Some((2, 8)));
        // Section starting at/after [end] does not highlight
        assert_eq!(compute_active_section_range(95, &events, Some(12), 20), None);
        assert_eq!(compute_active_section_range(95, &events, Some(16), 20), None);
    }

    #[test]
    fn test_section_navigation_and_bounds() {
        let events = vec![
            ScrollEvent { time_seconds: 0, line_index: 5 },
            ScrollEvent { time_seconds: 20, line_index: 15 },
            ScrollEvent { time_seconds: 49, line_index: 30 },
            ScrollEvent { time_seconds: 49, line_index: 31 },
            ScrollEvent { time_seconds: 78, line_index: 45 },
        ];

        assert_eq!(previous_section_time(55, &events), Some(20));
        assert_eq!(previous_section_time(49, &events), Some(20));
        assert_eq!(previous_section_time(20, &events), Some(0));
        assert_eq!(previous_section_time(5, &events), Some(0));
        assert_eq!(previous_section_time(0, &events), Some(0));

        assert_eq!(next_section_time(0, &events), Some(20));
        assert_eq!(next_section_time(20, &events), Some(49));
        assert_eq!(next_section_time(49, &events), Some(78));
        assert_eq!(next_section_time(78, &events), None);

        assert_eq!(current_section_bounds(0, 180, &events), Some((0, 20)));
        assert_eq!(current_section_bounds(35, 180, &events), Some((20, 49)));
        assert_eq!(current_section_bounds(49, 180, &events), Some((49, 78)));
        assert_eq!(current_section_bounds(78, 180, &events), Some((78, 180)));
        assert_eq!(current_section_bounds(180, 180, &events), Some((78, 180)));

        let later_start = vec![ScrollEvent { time_seconds: 10, line_index: 5 }];
        assert_eq!(previous_section_time(5, &later_start), None);
        assert_eq!(next_section_time(5, &later_start), Some(10));
        assert_eq!(current_section_bounds(5, 180, &later_start), None);
        assert_eq!(current_section_bounds(10, 180, &later_start), Some((10, 180)));
    }

    #[test]
    fn test_resolve_new_song_paths() {
        let app_dir = Path::new("/home/mike/music_scroller");
        assert_eq!(
            resolve_new_song_paths(app_dir, "Drive"),
            Ok((
                PathBuf::from("/home/mike/music_scroller/songs/Drive"),
                PathBuf::from("/home/mike/music_scroller/songs/Drive/Drive.txt"),
            ))
        );
        assert_eq!(
            resolve_new_song_paths(app_dir, "  My Song  "),
            Ok((
                PathBuf::from("/home/mike/music_scroller/songs/My Song"),
                PathBuf::from("/home/mike/music_scroller/songs/My Song/My Song.txt"),
            ))
        );
        assert_eq!(
            resolve_new_song_paths(app_dir, "Drive.txt"),
            Ok((
                PathBuf::from("/home/mike/music_scroller/songs/Drive"),
                PathBuf::from("/home/mike/music_scroller/songs/Drive/Drive.txt"),
            ))
        );
        assert!(resolve_new_song_paths(app_dir, "").is_err());
        assert!(resolve_new_song_paths(app_dir, "   ").is_err());
        assert!(resolve_new_song_paths(app_dir, ".txt").is_err());
        assert!(resolve_new_song_paths(app_dir, ".").is_err());
        assert!(resolve_new_song_paths(app_dir, "..").is_err());
        assert!(resolve_new_song_paths(app_dir, "a/b").is_err());
        assert!(resolve_new_song_paths(app_dir, "a\\b").is_err());
    }

    #[test]
    fn test_new_song_template() {
        assert_eq!(
            new_song_template("Drive"),
            "CC: Drive.jpg\nTIME:\nBPM:\nTRACK:\nTUNING:\nCAPO:\n"
        );
    }

    #[test]
    fn test_get_app_dir() {
        let app_dir = get_app_dir();
        assert!(app_dir.exists());
        assert!(app_dir.join("Cargo.toml").exists() || app_dir.join("songs").exists());
    }

    #[test]
    fn test_resolve_mp3_path_in_app_dir() {
        let path = resolve_mp3_path("Free.mp3", None);
        assert!(path.exists());
        assert!(path.is_file());
    }

    #[test]
    fn test_resolve_image_path_in_song_and_app_dir() {
        let song_img = resolve_image_path("christmasisland.jpg", Some(Path::new("songs")));
        assert!(song_img.exists());
        assert!(song_img.is_file());

        let root_img = resolve_image_path("Believe_b&d.png", Some(Path::new("songs")));
        assert!(root_img.exists());
        assert!(root_img.is_file());
    }

    #[test]
    fn test_resolve_song_total_time_explicit_overrides_track() {
        let track = Path::new("Free.mp3");
        assert_eq!(resolve_song_total_time(Some(240), Some(track)), (240, true));
    }

    #[test]
    fn test_resolve_song_total_time_defaults_to_track_duration() {
        let track = Path::new("Christmas_Island.mp3");
        assert_eq!(resolve_song_total_time(None, Some(track)), (219, false));
    }

    #[test]
    fn test_resolve_song_total_time_falls_back_to_three_minutes() {
        assert_eq!(resolve_song_total_time(None, None), (180, false));
        assert_eq!(
            resolve_song_total_time(None, Some(Path::new("nonexistent.mp3"))),
            (180, false)
        );
        assert_eq!(
            resolve_song_total_time(Some(0), Some(Path::new("Christmas_Island.mp3"))),
            (219, false)
        );
    }
}

