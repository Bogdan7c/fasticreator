//! Форматы кадра в шапке просмотра: один монтаж для горизонтального видео, вертикального и квадратного.
use super::{
    PreviewAction,
    chips_bar::{BarPlace, Chip, ChipDeeds, ChipEvent, ChipsBar, NewPress, Words},
};
use crate::{
    config::AppConfig,
    editor::{EditorAction, EditorCommand},
    model::{
        project::{FrameEdit, Project, SequenceId},
        settings::FrameSize,
    },
    widgets::menu::menu_row,
    workspace::FrameFormatSettings,
};
use egui::{Popup, Ui};
use property::Id;

/// Форматы проекта. `None` — открыт составной клип: его содержимое живёт в основном кадре.
pub(super) fn bar<'a>(
    config: &'a AppConfig,
    document: &Project,
) -> Option<ChipsBar<'a, Option<Id>>> {
    if document.open_sequence() != SequenceId::Root {
        return None;
    }
    let formats = document.formats();
    let mut chips = Vec::new();
    if !formats.is_empty() {
        chips.push(Chip {
            key: None,
            name: document.settings().material_frame().aspect_label(),
            is_own: false,
            address: None,
        });
        chips.extend(formats.iter().map(|format| Chip {
            key: Some(format.id()),
            name: format.name().to_owned(),
            is_own: true,
            address: Some(format!("format:{}", format.id())),
        }));
    }
    Some(ChipsBar {
        config,
        words: Words {
            title: "Frame formats",
            first: "+ Format",
            new: "New format",
            new_hint: "The same edit in another frame: vertical, square. Cuts, text and sound stay shared",
            hint: "moving, scaling and hiding clips here changes only this format",
            copy: None,
            delete: "Delete this format",
            deeds: ChipDeeds {
                add: "format.add",
                rename: "format.rename",
                remove: "format.remove",
            },
        },
        chips,
        current: document.worn_format().map(|format| format.id()),
        whose: None,
    })
}

pub(super) fn show(
    ui: &mut Ui,
    bar: &ChipsBar<'_, Option<Id>>,
    document: &Project,
    offered: &FrameFormatSettings,
    place: BarPlace,
    actions: &mut Vec<PreviewAction>,
) {
    let config = bar.config;
    let main = document.settings().material_frame();
    let formats = document.formats();
    let taken: Vec<FrameSize> = std::iter::once(main)
        .chain(formats.iter().map(|format| format.size()))
        .collect();
    let mut offered = offered.sizes(main);
    offered.retain(|size| !taken.contains(size));
    let mut added = None;
    let events = bar.show(ui, place, |ui, press| match press {
        NewPress::Button(button) => {
            Popup::menu(button).show(|menu| added = added.or(presets(menu, config, &offered)));
        }
        NewPress::Menu => added = added.or(presets(ui, config, &offered)),
    });
    let edits = events.into_iter().filter_map(|event| match event {
        ChipEvent::Choose(format) => {
            actions.push(PreviewAction::WearFormat(format));
            None
        }
        ChipEvent::Rename(format, name) => format.map(|format| FrameEdit::Rename { format, name }),
        ChipEvent::Delete(format) => format.map(FrameEdit::Remove),
        ChipEvent::Copy(_) => None,
    });
    let added = added.map(|size| FrameEdit::Add {
        size,
        name: String::new(),
    });
    let edits: Vec<_> = edits.chain(added).collect();
    let command = |edit| {
        let command = EditorAction::Command(EditorCommand::Frames(edit));
        PreviewAction::Editor(Box::new(command))
    };
    actions.extend(edits.into_iter().map(command));
}

/// Готовые размеры, которых в проекте ещё нет. Любой другой задают в настройках проекта: они меняют тот
/// кадр, который на экране.
fn presets(menu: &mut Ui, config: &AppConfig, offered: &[FrameSize]) -> Option<FrameSize> {
    let mut chosen = None;
    for size in offered {
        let label = format!("{}  ·  {}", size.aspect_label(), size.label());
        if menu_row(menu, &label, config).clicked() {
            chosen = Some(*size);
        }
    }
    chosen
}
