//! Клип, вырезанный другим клипом: кем вырезан этот и кого вырезает он сам.
use super::{
    creative::small_button,
    masks::switch_row,
    rows::{Edits, TALL_ROW_HEIGHT, combo_row, label_column},
    selection_view::InspectorSelection,
};
use crate::widgets::deed::{self, LeadsTo as _};
use crate::{
    config::AppConfig,
    editor::{EditorCommand, FamilyEdit},
    model::{
        matte::{Matte, MatteReading},
        project::{Clip, Project},
        time::Time,
    },
    widgets::{
        control::Availability,
        icons::IconKind,
        menu::{menu_marked_row, menu_row, menu_separator},
        segmented::segmented,
    },
};
use egui::{Align, Label, Layout, RichText, Ui, Vec2};

const NOT_ON_SCREEN: &str = "That clip is not on screen at this moment, so this one is hidden. Make it longer or split this clip.";
const NOTE_SIZE: f32 = 11.0;
const NO_CLIP: &str = "Put a clip above this one: a title, a shape, a graphic or a video";

/// Пункт меню масок: вырезать клип ближайшей картинкой над ним.
pub(super) fn menu_item(
    menu: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    clip: &Clip,
    edits: &mut Edits,
) {
    if clip.matte().is_some() {
        return;
    }
    menu_separator(menu, config);
    let offered = selection.document().mattes_for(clip.id());
    let source = offered.first();
    let row = menu.add_enabled_ui(source.is_some(), |menu| {
        menu_row(menu, "Another clip", config).leads_to(&["clip.set_matte"])
    });
    let row = row.inner.on_disabled_hover_text(NO_CLIP);
    if let Some(source) = source
        && row.clicked()
    {
        let matte = Matte::new(source.id(), source.usual_reading());
        push(edits, clip, Some(matte));
    }
}

/// Строки раздела «Masks» о других клипах.
pub(super) fn show(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    clip: &Clip,
    availability: Availability,
    edits: &mut Edits,
) {
    if let Some(matte) = clip.matte() {
        deed::leading(ui, &["clip.set_matte"], |ui| {
            source_rows(ui, config, selection, (clip, matte), availability, edits)
        });
    }
    let cut = selection.document().cut_by(clip.id());
    if !cut.is_empty() {
        deed::leading(ui, &["clip.set_enabled"], |ui| {
            own_role(ui, config, &cut, availability, edits)
        });
    }
}

/// Чем клип вырезан и как эту картинку читать.
fn source_rows(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    (clip, matte): (&Clip, &Matte),
    availability: Availability,
    edits: &mut Edits,
) {
    if title_with_trash(ui, config, "Another clip", "Remove mask", availability) {
        return push(edits, clip, None);
    }
    let mut wanted = matte.clone();
    let document = selection.document();
    let is_own = |source: &Clip| matte.pieces.contains(&source.id());
    let current = matte.pieces.iter().find_map(|piece| document.clip(*piece));
    let shown = current.map_or("", Clip::title);
    combo_row(ui, config, "Clip", shown, availability, |menu| {
        for source in document.mattes_for(clip.id()) {
            // Клипы с одинаковыми именами не должны нажиматься вместе.
            menu.push_id(source.id(), |menu| {
                let row = menu_marked_row(menu, source.title(), is_own(source), config);
                if row.clicked() && !is_own(source) {
                    wanted.pieces = vec![source.id()];
                    wanted.reading = source.usual_reading();
                }
            });
        }
    });
    let size = Vec2::new(ui.available_width(), TALL_ROW_HEIGHT);
    ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |row| {
        label_column(row, "Uses its", config);
        if !availability.is_enabled() {
            row.disable();
        }
        let choices = [
            (MatteReading::Shape, "Shape"),
            (MatteReading::Brightness, "Brightness"),
        ];
        segmented(row, &choices, &mut wanted.reading, config);
    });
    if switch_row(ui, config, "Invert", matte.is_inverted, availability) {
        wanted.is_inverted = !matte.is_inverted;
    }
    if switch_row(
        ui,
        config,
        "Show that clip",
        matte.shows_source,
        availability,
    ) {
        wanted.shows_source = !matte.shows_source;
    }
    if wanted != *matte {
        push(edits, clip, Some(wanted));
    }
    if is_lost(document, matte, selection.playhead()) {
        let note = RichText::new(NOT_ON_SCREEN).color(config.theme.text_secondary);
        ui.add(Label::new(note.size(NOTE_SIZE)).wrap());
    }
}

/// Маски сейчас нет на экране, и потому не видно и самого клипа.
fn is_lost(document: &Project, matte: &Matte, at: Time) -> bool {
    let pieces = matte.pieces.iter();
    let mut working = pieces
        .filter_map(|piece| document.clip(*piece))
        .filter(|piece| piece.enabled())
        .peekable();
    !matte.is_inverted
        && working.peek().is_some()
        && !working.any(|piece| piece.timeline().contains(at))
}

/// Кого вырезает сам клип: иначе не понять, почему его не видно.
fn own_role(
    ui: &mut Ui,
    config: &AppConfig,
    cut: &[&Clip],
    availability: Availability,
    edits: &mut Edits,
) {
    let title = match cut {
        [only] => format!("Mask for {}", only.title()),
        many => format!("Mask for {} clips", many.len()),
    };
    if title_with_trash(ui, config, &title, "Stop masking", availability) {
        for clip in cut {
            push(edits, clip, None);
        }
        return;
    }
    let is_shown = cut
        .iter()
        .filter_map(|clip| clip.matte())
        .any(|matte| matte.shows_source);
    if switch_row(ui, config, "Show this clip", is_shown, availability) {
        for clip in cut {
            let matte = clip.matte().cloned();
            let matte = matte.map(|matte| Matte {
                shows_source: !is_shown,
                ..matte
            });
            push(edits, clip, matte);
        }
    }
}

/// Имя маски и корзина справа. Отдаёт, нажали ли корзину.
fn title_with_trash(
    ui: &mut Ui,
    config: &AppConfig,
    title: &str,
    hint: &'static str,
    availability: Availability,
) -> bool {
    let size = Vec2::new(ui.available_width(), TALL_ROW_HEIGHT);
    let line = Layout::right_to_left(Align::Center);
    ui.allocate_ui_with_layout(size, line, |end| {
        end.add_space(4.0);
        let is_removed = deed::leading(end, &["clip.set_matte"], |end| {
            small_button(end, IconKind::Trash, hint, availability, config)
        });
        end.with_layout(Layout::left_to_right(Align::Center), |row| {
            let title = RichText::new(title).color(config.theme.text_primary);
            row.add(Label::new(title).truncate());
        });
        is_removed
    })
    .inner
}

fn push(edits: &mut Edits, clip: &Clip, matte: Option<Matte>) {
    let clip = clip.id();
    let edit = FamilyEdit::SetMatte { clip, matte };
    edits.commands.push(EditorCommand::Family(edit));
}
