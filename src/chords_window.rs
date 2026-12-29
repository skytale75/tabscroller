use crate::chords::{
    chord_export_path, draw_chord_card, ensure_chord_variant_jpeg, export_chords_jpeg,
    format_voicing_inputs, get_chord_voicings, is_user_chord, load_chord_variants,
    parse_chord_voicing, save_chord_variants, save_user_chord, update_user_chord_voicing,
    user_chord_names, ChordVoicing, GRID_COLUMNS, PREVIEW_CARD_HEIGHT, PREVIEW_CARD_WIDTH,
};
use crate::parser::extract_unique_chords;

use gtk4::gdk;
use gtk4::gio;
use gtk4::pango::EllipsizeMode;
use gtk4::prelude::*;
use gtk4::{
    AlertDialog, Align, ApplicationWindow, Box as GtkBox, Button, DrawingArea, Entry,
    GestureClick, Grid, Label, Orientation, Popover, PositionType, ScrolledWindow, Separator,
    Window,
};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;

struct ChordEntry {
    name: String,
    voicings: Vec<ChordVoicing>,
    selected_index: Rc<Cell<usize>>,
}

struct ChordsState {
    app_dir: PathBuf,
    song_path: Option<PathBuf>,
    entries: Vec<ChordEntry>,
    saved_selections: Rc<RefCell<HashMap<String, String>>>,
}

impl ChordsState {
    fn current_export_items(&self) -> Vec<(String, Option<ChordVoicing>)> {
        self.entries
            .iter()
            .map(|entry| {
                let idx = entry.selected_index.get();
                let voicing = entry.voicings.get(idx).cloned();
                (entry.name.clone(), voicing)
            })
            .collect()
    }

    fn cache_selected_chords(&self) {
        for entry in &self.entries {
            let idx = entry.selected_index.get();
            let voicing = entry.voicings.get(idx);
            if let Err(e) =
                ensure_chord_variant_jpeg(&self.app_dir, &entry.name, idx, voicing)
            {
                eprintln!("Error caching chord image for {}: {}", entry.name, e);
            }
        }
    }

    fn export_path(&self) -> PathBuf {
        chord_export_path(&self.app_dir, self.song_path.as_deref())
    }

    fn persist_selection(&mut self, chord_name: &str, voicing: &ChordVoicing) {
        self.saved_selections
            .borrow_mut()
            .insert(chord_name.to_string(), voicing.signature());
        if let Some(ref song_path) = self.song_path {
            let snapshot = self.saved_selections.borrow().clone();
            if let Err(e) = save_chord_variants(song_path, &snapshot) {
                eprintln!("Error saving chord variants for {:?}: {}", song_path, e);
            }
        }
    }

    fn remove_selection(&mut self, chord_name: &str) {
        if self.saved_selections.borrow_mut().remove(chord_name).is_some() {
            if let Some(ref song_path) = self.song_path {
                let snapshot = self.saved_selections.borrow().clone();
                if let Err(e) = save_chord_variants(song_path, &snapshot) {
                    eprintln!("Error saving chord variants for {:?}: {}", song_path, e);
                }
            }
        }
    }
}

struct EditingChord {
    original_name: String,
    variant_index: usize,
    voicing: ChordVoicing,
}

/// Manages the dedicated Chord Diagrams window and keeps it synced with the active song.
pub struct ChordsWindow {
    window: Window,
    grid: Grid,
    empty_label: Label,
    status_label: Label,
    export_button: Button,
    state: Rc<RefCell<ChordsState>>,
    get_song_snapshot: Rc<dyn Fn() -> (String, Option<PathBuf>)>,
}

impl ChordsWindow {
    pub fn new(
        parent: &ApplicationWindow,
        app_dir: PathBuf,
        shared_selections: Rc<RefCell<HashMap<String, String>>>,
        get_song_snapshot: Rc<dyn Fn() -> (String, Option<PathBuf>)>,
    ) -> Rc<Self> {
        let window = Window::builder()
            .title("Chord Diagrams")
            .transient_for(parent)
            .default_width(1430)
            .default_height(740)
            .destroy_with_parent(false)
            .hide_on_close(true)
            .build();

        let root_box = GtkBox::new(Orientation::Vertical, 0);
        window.set_child(Some(&root_box));

        let content_box = GtkBox::new(Orientation::Vertical, 12);
        content_box.set_margin_start(20);
        content_box.set_margin_end(20);
        content_box.set_margin_top(20);
        content_box.set_margin_bottom(20);
        content_box.set_halign(Align::Center);
        content_box.set_valign(Align::Start);

        let empty_label = Label::new(Some("No chords found in the current song."));
        empty_label.set_margin_top(48);
        empty_label.set_visible(false);
        content_box.append(&empty_label);

        let grid = Grid::new();
        grid.set_column_spacing(18);
        grid.set_row_spacing(22);
        grid.set_column_homogeneous(true);
        grid.set_halign(Align::Center);
        content_box.append(&grid);

        let scrolled = ScrolledWindow::builder()
            .child(&content_box)
            .vexpand(true)
            .hexpand(true)
            .build();
        root_box.append(&scrolled);

        let sep = Separator::new(Orientation::Horizontal);
        root_box.append(&sep);

        let bottom_bar = GtkBox::new(Orientation::Horizontal, 10);
        bottom_bar.set_margin_start(14);
        bottom_bar.set_margin_end(14);
        bottom_bar.set_margin_top(10);
        bottom_bar.set_margin_bottom(10);

        let status_label = Label::new(Some(""));
        status_label.set_halign(Align::Start);
        status_label.set_hexpand(true);
        status_label.set_ellipsize(EllipsizeMode::Middle);
        bottom_bar.append(&status_label);

        let refresh_button = Button::builder()
            .label("Refresh")
            .tooltip_text("Re-scan chords from the current song")
            .build();
        bottom_bar.append(&refresh_button);

        let add_chord_button = Button::builder()
            .label("Add Chord")
            .tooltip_text("Add a user chord and fingering")
            .build();
        bottom_bar.append(&add_chord_button);

        let export_button = Button::builder()
            .label("Export")
            .tooltip_text("Export chord diagrams as JPEG next to the song file")
            .build();
        export_button.add_css_class("suggested-action");
        bottom_bar.append(&export_button);

        let close_button = Button::builder()
            .label("Close")
            .tooltip_text("Close chord diagrams window")
            .build();
        bottom_bar.append(&close_button);

        root_box.append(&bottom_bar);

        let state = Rc::new(RefCell::new(ChordsState {
            app_dir,
            song_path: None,
            entries: Vec::new(),
            saved_selections: shared_selections,
        }));

        let cw = Rc::new(Self {
            window,
            grid,
            empty_label,
            status_label,
            export_button,
            state,
            get_song_snapshot: Rc::clone(&get_song_snapshot),
        });

        // Refresh button
        let cw_ref = Rc::clone(&cw);
        refresh_button.connect_clicked(move |_| {
            let (text, path) = (cw_ref.get_song_snapshot)();
            cw_ref.refresh(&text, path);
        });

        let cw_add = Rc::clone(&cw);
        add_chord_button.connect_clicked(move |_| {
            cw_add.show_chord_dialog(None);
        });

        // Export button
        let cw_exp = Rc::clone(&cw);
        cw.export_button.connect_clicked(move |_| {
            cw_exp.on_export_clicked();
        });

        // Close button
        let win_close = cw.window.clone();
        close_button.connect_clicked(move |_| {
            win_close.close();
        });

        cw
    }

    pub fn is_visible(&self) -> bool {
        self.window.is_visible()
    }

    pub fn present(&self) {
        self.window.present();
    }

    /// Rebuilds the chord diagram grid from the supplied song text and file path.
    pub fn refresh(self: &Rc<Self>, song_text: &str, song_path: Option<PathBuf>) {
        // Clear existing children in the grid
        while let Some(child) = self.grid.first_child() {
            self.grid.remove(&child);
        }

        let title = match song_path.as_deref().and_then(|p| p.file_name()) {
            Some(name) => format!("Chord Diagrams - {}", name.to_string_lossy()),
            None => "Chord Diagrams".to_string(),
        };
        self.window.set_title(Some(&title));

        let saved_selections = match song_path.as_deref() {
            Some(path) => load_chord_variants(path),
            None => HashMap::new(),
        };

        let mut chord_names = extract_unique_chords(song_text);
        for name in user_chord_names() {
            if !chord_names.iter().any(|existing| existing == &name) {
                chord_names.push(name);
            }
        }
        let mut entries = Vec::with_capacity(chord_names.len());
        for name in chord_names {
            let voicings = get_chord_voicings(&name);
            let initial_idx = saved_selections
                .get(&name)
                .and_then(|sig| voicings.iter().position(|v| v.signature() == *sig))
                .unwrap_or(0);
            entries.push(ChordEntry {
                name,
                voicings,
                selected_index: Rc::new(Cell::new(initial_idx)),
            });
        }

        let has_chords = !entries.is_empty();
        self.empty_label.set_visible(!has_chords);
        self.grid.set_visible(has_chords);
        self.export_button.set_sensitive(has_chords);

        // Populate grid (maximum 6 diagrams per row)
        for (idx, entry) in entries.iter().enumerate() {
            let col = (idx % GRID_COLUMNS) as i32;
            let row = (idx / GRID_COLUMNS) as i32;

            let card_box = GtkBox::new(Orientation::Vertical, 6);
            card_box.set_halign(Align::Center);

            let chord_name = entry.name.clone();
            let voicings_rc = Rc::new(entry.voicings.clone());
            let selected_idx = Rc::clone(&entry.selected_index);

            let drawing_area = DrawingArea::builder()
                .content_width(PREVIEW_CARD_WIDTH as i32)
                .content_height(PREVIEW_CARD_HEIGHT as i32)
                .build();

            let draw_name = chord_name.clone();
            let draw_voicings = Rc::clone(&voicings_rc);
            let draw_idx = Rc::clone(&selected_idx);
            drawing_area.set_draw_func(move |_area, cr, width, height| {
                let current = draw_voicings.get(draw_idx.get());
                draw_chord_card(cr, &draw_name, current, width as f64, height as f64);
            });

            if is_user_chord(&chord_name) {
                let menu_box = GtkBox::new(Orientation::Vertical, 0);
                let edit_item = Button::builder()
                    .label("Edit Chord")
                    .has_frame(false)
                    .halign(Align::Fill)
                    .build();
                menu_box.append(&edit_item);

                let menu_popover = Popover::builder()
                    .child(&menu_box)
                    .has_arrow(false)
                    .position(PositionType::Bottom)
                    .build();
                menu_popover.set_parent(&drawing_area);

                let popover_for_click = menu_popover.clone();
                let right_click = GestureClick::builder().button(3).build();
                right_click.connect_pressed(move |_gesture, _n_press, x, y| {
                    popover_for_click.set_pointing_to(Some(&gdk::Rectangle::new(
                        x as i32,
                        y as i32,
                        1,
                        1,
                    )));
                    popover_for_click.popup();
                });
                drawing_area.add_controller(right_click);

                let popover_for_destroy = menu_popover.clone();
                drawing_area.connect_destroy(move |_| {
                    popover_for_destroy.unparent();
                });

                let cw_edit = Rc::clone(self);
                let edit_name = chord_name.clone();
                let edit_voicings = Rc::clone(&voicings_rc);
                let edit_idx = Rc::clone(&selected_idx);
                let popover_for_edit = menu_popover.clone();
                edit_item.connect_clicked(move |_| {
                    popover_for_edit.popdown();
                    let variant_index = edit_idx.get();
                    if let Some(voicing) = edit_voicings.get(variant_index).cloned() {
                        cw_edit.show_chord_dialog(Some(EditingChord {
                            original_name: edit_name.clone(),
                            variant_index,
                            voicing,
                        }));
                    }
                });
            }
            card_box.append(&drawing_area);

            // Variant selector bar beneath each chord frame: [ < ] [ Variant 1/N ] [ > ]
            let variant_box = GtkBox::new(Orientation::Horizontal, 4);
            variant_box.set_halign(Align::Fill);
            variant_box.set_width_request(PREVIEW_CARD_WIDTH as i32);

            let total = voicings_rc.len();
            let can_cycle = total > 1;

            let prev_btn = Button::builder()
                .label("<")
                .sensitive(can_cycle)
                .tooltip_text("Previous chord variant")
                .build();

            let variant_label = if total == 0 {
                "No variants".to_string()
            } else {
                format!("Variant {}/{}", selected_idx.get() + 1, total)
            };
            let variant_btn = Button::builder()
                .label(&variant_label)
                .hexpand(true)
                .sensitive(can_cycle)
                .tooltip_text("Click to cycle to next variant")
                .build();

            let next_btn = Button::builder()
                .label(">")
                .sensitive(can_cycle)
                .tooltip_text("Next chord variant")
                .build();

            let make_step_handler = |delta: isize| {
                let state_c = Rc::clone(&self.state);
                let name_c = chord_name.clone();
                let voicings_c = Rc::clone(&voicings_rc);
                let idx_c = Rc::clone(&selected_idx);
                let area_c = drawing_area.clone();
                let vbtn_c = variant_btn.clone();
                move |_: &Button| {
                    let count = voicings_c.len();
                    if count <= 1 {
                        return;
                    }
                    let curr = idx_c.get() as isize;
                    let next = (curr + delta).rem_euclid(count as isize) as usize;
                    idx_c.set(next);
                    vbtn_c.set_label(&format!("Variant {}/{}", next + 1, count));
                    area_c.queue_draw();
                    if let Some(voicing) = voicings_c.get(next) {
                        state_c.borrow_mut().persist_selection(&name_c, voicing);
                    }
                }
            };

            prev_btn.connect_clicked(make_step_handler(-1));
            variant_btn.connect_clicked(make_step_handler(1));
            next_btn.connect_clicked(make_step_handler(1));

            variant_box.append(&prev_btn);
            variant_box.append(&variant_btn);
            variant_box.append(&next_btn);
            card_box.append(&variant_box);

            self.grid.attach(&card_box, col, row, 1, 1);
        }

        let export_path = chord_export_path(&self.state.borrow().app_dir, song_path.as_deref());
        let chord_count = entries.len();
        {
            let mut state = self.state.borrow_mut();
            state.song_path = song_path;
            state.entries = entries;
            *state.saved_selections.borrow_mut() = saved_selections;
        }

        let status = if has_chords {
            let word = if chord_count == 1 { "chord" } else { "chords" };
            format!("{} {}  •  Export: {}", chord_count, word, export_path.display())
        } else {
            "No chords detected in this song.".to_string()
        };
        self.status_label.set_text(&status);
        self.status_label
            .set_tooltip_text(Some(&export_path.display().to_string()));
    }

    fn perform_export(&self, output_path: &PathBuf) {
        let items = {
            let state = self.state.borrow();
            state.cache_selected_chords();
            state.current_export_items()
        };
        match export_chords_jpeg(&items, output_path) {
            Ok(()) => {
                let msg = format!("Saved: {}", output_path.display());
                println!("Exported chord diagram image: {:?}", output_path);
                self.status_label.set_text(&msg);
                self.status_label
                    .set_tooltip_text(Some(&output_path.display().to_string()));
            }
            Err(err) => {
                eprintln!("Chord export error: {}", err);
                self.status_label.set_text(&format!("Export failed: {}", err));
            }
        }
    }

    fn show_chord_dialog(self: &Rc<Self>, editing: Option<EditingChord>) {
        let is_editing = editing.is_some();
        let dialog = Window::builder()
            .title(if is_editing { "Edit Chord" } else { "Add Chord" })
            .transient_for(&self.window)
            .modal(true)
            .default_width(420)
            .resizable(false)
            .build();
        let form = GtkBox::new(Orientation::Vertical, 8);
        form.set_margin_start(18);
        form.set_margin_end(18);
        form.set_margin_top(16);
        form.set_margin_bottom(16);

        let name_label = Label::new(Some("Chord Name"));
        name_label.set_halign(Align::Start);
        let name_entry = Entry::builder()
            .placeholder_text("D Major or C3/E")
            .hexpand(true)
            .build();
        form.append(&name_label);
        form.append(&name_entry);

        let frets_label = Label::new(Some("Frets (low E to high E)"));
        frets_label.set_halign(Align::Start);
        let frets_entry = Entry::builder()
            .placeholder_text("xx0232")
            .hexpand(true)
            .build();
        form.append(&frets_label);
        form.append(&frets_entry);

        let fingers_label = Label::new(Some("Fingers (low E to high E)"));
        fingers_label.set_halign(Align::Start);
        let fingers_entry = Entry::builder()
            .placeholder_text("xx0132")
            .hexpand(true)
            .build();
        form.append(&fingers_label);
        form.append(&fingers_entry);

        if let Some(ref edit) = editing {
            let (frets_text, fingers_text) = format_voicing_inputs(&edit.voicing);
            name_entry.set_text(&edit.original_name);
            frets_entry.set_text(&frets_text);
            fingers_entry.set_text(&fingers_text);
        }

        let help = Label::new(Some("Use x for muted strings and 0 for open strings. Separate values with spaces for frets above 9."));
        help.set_wrap(true);
        help.set_halign(Align::Start);
        form.append(&help);

        let error_label = Label::new(Some(""));
        error_label.set_halign(Align::Start);
        error_label.add_css_class("error");
        error_label.set_visible(false);
        form.append(&error_label);

        let buttons = GtkBox::new(Orientation::Horizontal, 8);
        buttons.set_halign(Align::End);
        let cancel_button = Button::with_label("Cancel");
        let submit_button = Button::with_label(if is_editing { "Save" } else { "Enter" });
        submit_button.add_css_class("suggested-action");
        buttons.append(&cancel_button);
        buttons.append(&submit_button);
        form.append(&buttons);
        dialog.set_child(Some(&form));

        let dialog_close = dialog.clone();
        cancel_button.connect_clicked(move |_| dialog_close.close());

        let name_for_submit = name_entry.clone();
        let frets_for_submit = frets_entry.clone();
        let fingers_for_submit = fingers_entry.clone();
        let error_for_submit = error_label.clone();
        let dialog_for_submit = dialog.clone();
        let window_for_submit = Rc::clone(self);
        let edit_target = editing.map(|e| (e.original_name, e.variant_index));
        submit_button.connect_clicked(move |_| {
            let name = name_for_submit.text().to_string();
            let voicing = match parse_chord_voicing(
                &frets_for_submit.text(),
                &fingers_for_submit.text(),
            ) {
                Ok(voicing) => voicing,
                Err(error) => {
                    error_for_submit.set_text(&error);
                    error_for_submit.set_visible(true);
                    return;
                }
            };
            let name = crate::chords::normalize_chord_name(&name);
            if name.is_empty() {
                error_for_submit.set_text("Enter a chord name.");
                error_for_submit.set_visible(true);
                return;
            }
            error_for_submit.set_visible(false);

            if let Some((ref orig_name, variant_idx)) = edit_target {
                match update_user_chord_voicing(orig_name, &name, variant_idx, voicing.clone()) {
                    Ok((saved_name, removed_original)) => {
                        {
                            let mut state = window_for_submit.state.borrow_mut();
                            if removed_original {
                                state.remove_selection(orig_name);
                            }
                            state.persist_selection(&saved_name, &voicing);
                        }
                        dialog_for_submit.close();
                        let (text, path) = (window_for_submit.get_song_snapshot)();
                        window_for_submit.refresh(&text, path);
                    }
                    Err(error) => {
                        error_for_submit.set_text(&error);
                        error_for_submit.set_visible(true);
                    }
                }
                return;
            }

            if !get_chord_voicings(&name).is_empty() {
                let confirm = AlertDialog::builder()
                    .modal(true)
                    .message(format!("{} already exists", name))
                    .detail("Add this as another voicing, replace the saved voicings, or cancel?")
                    .buttons(["Cancel", "Add Variant", "Replace"])
                    .cancel_button(0)
                    .default_button(1)
                    .build();
                let window_after_confirm = Rc::clone(&window_for_submit);
                let dialog_after_confirm = dialog_for_submit.clone();
                let error_after_confirm = error_for_submit.clone();
                let name_after_confirm = name.clone();
                let voicing_after_confirm = voicing.clone();
                confirm.choose(
                    Some(&dialog_for_submit),
                    gio::Cancellable::NONE,
                    move |result| {
                        let replace_all = match result {
                            Ok(1) => false,
                            Ok(2) => true,
                            _ => return,
                        };
                        match save_user_chord(
                            &name_after_confirm,
                            voicing_after_confirm.clone(),
                            replace_all,
                        ) {
                            Ok(_) => {
                                dialog_after_confirm.close();
                                let (text, path) = (window_after_confirm.get_song_snapshot)();
                                window_after_confirm.refresh(&text, path);
                            }
                            Err(error) => {
                                error_after_confirm.set_text(&error);
                                error_after_confirm.set_visible(true);
                            }
                        }
                    },
                );
            } else {
                match save_user_chord(&name, voicing, false) {
                    Ok(_) => {
                        dialog_for_submit.close();
                        let (text, path) = (window_for_submit.get_song_snapshot)();
                        window_for_submit.refresh(&text, path);
                    }
                    Err(error) => {
                        error_for_submit.set_text(&error);
                        error_for_submit.set_visible(true);
                    }
                }
            }
        });

        dialog.present();
    }

    fn on_export_clicked(&self) {
        let output_path = self.state.borrow().export_path();
        if !output_path.exists() {
            self.perform_export(&output_path);
            return;
        }

        // Confirm overwriting an existing image file
        let dialog = AlertDialog::builder()
            .modal(true)
            .message("Overwrite Existing Image?")
            .detail(format!(
                "A file already exists at:\n{}\n\nDo you want to overwrite it?",
                output_path.display()
            ))
            .buttons(["Cancel", "Overwrite"])
            .cancel_button(0)
            .default_button(1)
            .build();

        let state_c = Rc::clone(&self.state);
        let status_c = self.status_label.clone();
        let path_c = output_path.clone();
        dialog.choose(Some(&self.window), gio::Cancellable::NONE, move |result| {
            if matches!(result, Ok(1)) {
                let items = {
                    let state = state_c.borrow();
                    state.cache_selected_chords();
                    state.current_export_items()
                };
                match export_chords_jpeg(&items, &path_c) {
                    Ok(()) => {
                        let msg = format!("Overwrote: {}", path_c.display());
                        println!("Overwrote chord diagram image: {:?}", path_c);
                        status_c.set_text(&msg);
                        status_c.set_tooltip_text(Some(&path_c.display().to_string()));
                    }
                    Err(err) => {
                        eprintln!("Chord export error: {}", err);
                        status_c.set_text(&format!("Export failed: {}", err));
                    }
                }
            }
        });
    }
}
