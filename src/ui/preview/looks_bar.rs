//! Виды открытой графики в шапке просмотра: какой сейчас правят, и кнопка нового.
use super::{
    PreviewAction,
    chips_bar::{BarPlace, Chip, ChipDeeds, ChipEvent, ChipsBar, NewPress, Words},
};
use crate::{
    config::AppConfig,
    editor::{CompoundEdit, EditorAction, EditorCommand},
    model::project::{Look, LookEdit, Project, SequenceId},
    widgets::menu::menu_row,
};
use egui::Ui;
use property::Id;

const NEW_LOOK: &str = "New look";

/// Виды открытой графики. `None` — открыта не она.
pub(super) fn bar<'a>(
    config: &'a AppConfig,
    document: &Project,
) -> Option<ChipsBar<'a, Option<Id>>> {
    let SequenceId::Compound(compound) = document.open_sequence() else {
        return None;
    };
    // Виды — это про графику. Видео в составном клипе цветокорректируют, а не переодевают.
    let entry = document.compound(compound)?;
    if !document.is_graphic(compound) && entry.looks().is_empty() {
        return None;
    }
    let looks = entry.looks().iter();
    let chips: Vec<_> = looks
        .map(|look| Chip {
            key: Some(look.id()),
            name: look.name().to_owned(),
            is_own: true,
            address: Some(format!("look:{}/{}", compound.value(), look.id())),
        })
        .collect();
    let first = entry.looks().first().map(Look::id);
    let current = document.worn_look().map(Look::id).or(first);
    Some(ChipsBar {
        config,
        words: Words {
            title: "Looks",
            first: "+ Look",
            new: NEW_LOOK,
            new_hint: "Another look of the same graphic: a light one, a small one",
            hint: "what you change here stays in this look. Right click to rename, copy or delete it",
            copy: Some("Copy this look"),
            delete: "Delete this look",
            deeds: ChipDeeds {
                add: "look.add",
                rename: "look.rename",
                remove: "look.remove",
            },
        },
        chips,
        current,
        whose: Some(protocol::ObjectId::Compound(compound.value()).to_string()),
    })
}

pub(super) fn show(
    ui: &mut Ui,
    bar: &ChipsBar<'_, Option<Id>>,
    document: &Project,
    place: BarPlace,
    actions: &mut Vec<PreviewAction>,
) {
    let SequenceId::Compound(compound) = document.open_sequence() else {
        return;
    };
    let (config, current) = (bar.config, bar.current);
    let mut wants_new = false;
    let events = bar.show(ui, place, |ui, press| {
        wants_new |= match press {
            NewPress::Button(button) => button.clicked(),
            NewPress::Menu => menu_row(ui, NEW_LOOK, config).clicked(),
        };
    });
    let added = wants_new.then_some(LookEdit::Add { like: current });
    let edits = events.into_iter().filter_map(|event| match event {
        ChipEvent::Choose(look) => {
            actions.extend(look.map(PreviewAction::WearLook));
            None
        }
        ChipEvent::Rename(look, name) => look.map(|look| LookEdit::Rename { look, name }),
        ChipEvent::Copy(like) => Some(LookEdit::Add { like }),
        ChipEvent::Delete(look) => look.map(LookEdit::Remove),
    });
    let edits: Vec<_> = edits.chain(added).collect();
    actions.extend(edits.into_iter().map(|edit| {
        let edit = CompoundEdit::Look { compound, edit };
        PreviewAction::Editor(Box::new(EditorAction::Command(EditorCommand::Compound(
            edit,
        ))))
    }));
}
