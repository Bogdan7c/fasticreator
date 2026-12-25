//! Виды открытой графики в шапке просмотра: какой сейчас правят, и кнопка нового.
use super::PreviewAction;
use crate::{
    config::AppConfig,
    editor::{CompoundEdit, EditorAction, EditorCommand},
    model::{
        ids::CompoundId,
        project::{Look, LookEdit, Project, SequenceId},
    },
    widgets::{
        button::{list_button, toggle_button, toggle_width},
        control::Selection,
        menu::{MENU_WIDTH, menu_marked_row, menu_row, menu_separator},
    },
};
use egui::{Key, Popup, PopupCloseBehavior, Response, TextEdit, Ui};
use property::Id;

const NEW_LOOK: &str = "New look";
/// Столько места видам достаётся всегда: два-три коротких имени видны рядом и в небольшом окне, а
/// инструменты рисования ужимаются сами.
const LEAST_ROOM: f32 = 170.0;
/// Имя длиннее на кнопке укорачивается: целиком оно в меню и в подсказке.
const LONGEST_NAME: usize = 16;

fn short(name: &str) -> String {
    if name.chars().count() <= LONGEST_NAME {
        return name.to_owned();
    }
    let kept: String = name.chars().take(LONGEST_NAME - 1).collect();
    format!("{}…", kept.trim_end())
}

struct LooksBar<'a> {
    config: &'a AppConfig,
    compound: CompoundId,
    looks: &'a [Look],
    /// Открытый вид. `None` — вид один.
    current: Option<Id>,
}

/// `room` — сколько места в шапке свободно.
pub(super) fn show(
    row: &mut Ui,
    config: &AppConfig,
    document: &Project,
    room: f32,
    actions: &mut Vec<PreviewAction>,
) {
    let SequenceId::Compound(compound) = document.open_sequence() else {
        return;
    };
    // Виды — это про графику. Видео в составном клипе цветокорректируют, а не переодевают.
    let Some(entry) = document.compound(compound) else {
        return;
    };
    if !document.is_graphic(compound) && entry.looks().is_empty() {
        return;
    }
    let first = entry.looks().first().map(Look::id);
    let bar = LooksBar {
        config,
        compound,
        looks: entry.looks(),
        current: document.worn_look().map(Look::id).or(first),
    };
    row.add_space(8.0);
    let gap = row.spacing().item_spacing.x;
    let chips = entry.looks().iter();
    let wanted: f32 = chips
        .map(|look| toggle_width(row, &short(look.name())) + gap)
        .sum();
    // Кнопка «+» стоит в том же ряду. Где не помещается всё, остаётся одна кнопка со списком.
    if entry.looks().is_empty() || wanted + toggle_width(row, "+") <= room.max(LEAST_ROOM) {
        bar.chips(row, actions);
    } else {
        bar.list(row, actions);
    }
}

impl LooksBar<'_> {
    fn chips(&self, row: &mut Ui, actions: &mut Vec<PreviewAction>) {
        for look in self.looks {
            let is_current = Selection::of(self.current == Some(look.id()));
            let chip = toggle_button(row, &short(look.name()), is_current, self.config);
            if chip.clicked() {
                actions.push(PreviewAction::WearLook(look.id()));
            }
            self.menu(&chip, look, actions);
            chip.on_hover_text(format!(
                "{}: what you change here stays in this look. Right click to rename, copy or delete it",
                look.name()
            ));
        }
        let label = if self.looks.is_empty() { "+ Look" } else { "+" };
        let add = toggle_button(row, label, Selection::Normal, self.config);
        // Кнопка подписана значком: вслух у неё должно быть имя.
        add.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, NEW_LOOK));
        if add
            .on_hover_text("Another look of the same graphic: a light one, a small one")
            .clicked()
        {
            actions.push(self.edit(LookEdit::Add { like: self.current }));
        }
    }

    fn list(&self, row: &mut Ui, actions: &mut Vec<PreviewAction>) {
        let current = self
            .looks
            .iter()
            .find(|look| self.current == Some(look.id()));
        let name = current.map_or("Look", Look::name);
        let button = list_button(row, &short(name), self.config);
        // По правому щелчку у той же кнопки открывается другое меню: номера у них должны быть разные.
        let list = Popup::menu(&button).id(button.id.with("looks"));
        list.show(|menu| {
            for look in self.looks {
                let is_current = self.current == Some(look.id());
                if menu_marked_row(menu, look.name(), is_current, self.config).clicked() {
                    actions.push(PreviewAction::WearLook(look.id()));
                }
            }
            menu_separator(menu, self.config);
            if menu_row(menu, NEW_LOOK, self.config).clicked() {
                actions.push(self.edit(LookEdit::Add { like: self.current }));
            }
        });
        if let Some(current) = current {
            self.menu(&button, current, actions);
        }
    }

    fn menu(&self, chip: &Response, look: &Look, actions: &mut Vec<PreviewAction>) {
        Popup::context_menu(chip)
            // Щелчок в поле имени меню не закрывает.
            .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
            .show(|menu| {
                menu.set_width(MENU_WIDTH);
                self.name_field(menu, look, actions);
                menu_separator(menu, self.config);
                let like = Some(look.id());
                let edit = if menu_row(menu, "Copy this look", self.config).clicked() {
                    Some(LookEdit::Add { like })
                } else if menu_row(menu, "Delete this look", self.config).clicked() {
                    Some(LookEdit::Remove(look.id()))
                } else {
                    None
                };
                if let Some(edit) = edit {
                    actions.push(self.edit(edit));
                    menu.close();
                }
            });
    }

    fn name_field(&self, menu: &mut Ui, look: &Look, actions: &mut Vec<PreviewAction>) {
        let id = menu.make_persistent_id(("look-name", look.id()));
        let typed = menu.data(|data| data.get_temp::<String>(id));
        let mut typed = typed.unwrap_or_else(|| look.name().to_owned());
        let field = menu.add(
            TextEdit::singleline(&mut typed)
                .id(id)
                .desired_width(f32::INFINITY),
        );
        if field.changed() {
            menu.data_mut(|data| data.insert_temp(id, typed.clone()));
        }
        if field.lost_focus() {
            menu.data_mut(|data| data.remove::<String>(id));
            if menu.input(|input| input.key_pressed(Key::Escape)) {
                return;
            }
            let (look, name) = (look.id(), typed);
            actions.push(self.edit(LookEdit::Rename { look, name }));
            if menu.input(|input| input.key_pressed(Key::Enter)) {
                menu.close();
            }
        }
    }

    fn edit(&self, edit: LookEdit) -> PreviewAction {
        let compound = self.compound;
        let edit = CompoundEdit::Look { compound, edit };
        PreviewAction::Editor(EditorAction::Command(EditorCommand::Compound(edit)))
    }
}
