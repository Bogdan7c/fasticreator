//! Ряд кнопок с именами в шапке просмотра: виды графики, форматы кадра.
//!
//! Выбранный подсвечен, правый щелчок переименовывает и удаляет. Когда места мало, ряд сворачивается в одну
//! кнопку со списком. Что делать с нажатым, решает хозяин ряда: он получает номер и намерение.
use crate::{
    config::AppConfig,
    widgets::{
        button::{list_button, toggle_button, toggle_width},
        control::Selection,
        menu::{MENU_WIDTH, menu_marked_row, menu_row, menu_separator},
    },
};
use egui::{Key, Popup, PopupCloseBehavior, Response, TextEdit, Ui, WidgetInfo, WidgetType};
use std::{fmt::Debug, hash::Hash};

/// Столько места ряду достаётся всегда: два-три коротких имени видны рядом и в небольшом окне, а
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

/// Одна кнопка ряда.
pub(super) struct Chip<K> {
    pub(super) key: K,
    pub(super) name: String,
    /// Можно ли переименовать и удалить.
    pub(super) is_own: bool,
}

/// Слова ряда.
pub(super) struct Words {
    /// Кнопка нового, пока в ряду ничего нет.
    pub(super) first: &'static str,
    /// Как её зовут вслух и в списке.
    pub(super) new: &'static str,
    pub(super) new_hint: &'static str,
    /// Что происходит с правками в выбранном.
    pub(super) hint: &'static str,
    /// `None` — копировать нечего.
    pub(super) copy: Option<&'static str>,
    pub(super) delete: &'static str,
}

/// Что сделали с рядом.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum ChipEvent<K> {
    Choose(K),
    Rename(K, String),
    Copy(K),
    Delete(K),
}

pub(super) struct ChipsBar<'a, K> {
    pub(super) config: &'a AppConfig,
    pub(super) words: Words,
    pub(super) chips: &'a [Chip<K>],
    pub(super) current: K,
}

impl<K: Copy + PartialEq + Hash + Debug> ChipsBar<'_, K> {
    /// `room` — сколько места в шапке свободно. `add` наполняет то, что открывает кнопка нового, или сразу
    /// заводит его.
    pub(super) fn show(
        &self,
        row: &mut Ui,
        room: f32,
        mut add: impl FnMut(&mut Ui, NewPress<'_>),
    ) -> Vec<ChipEvent<K>> {
        let mut events = Vec::new();
        row.add_space(8.0);
        let gap = row.spacing().item_spacing.x;
        let wanted: f32 = self
            .chips
            .iter()
            .map(|chip| toggle_width(row, &short(&chip.name)) + gap)
            .sum();
        // Кнопка «+» стоит в том же ряду. Где не помещается всё, остаётся одна кнопка со списком.
        let fits = wanted + toggle_width(row, "+") <= room.max(LEAST_ROOM);
        if self.chips.is_empty() || fits {
            self.chips_in_row(row, &mut events, &mut add);
        } else {
            self.list(row, &mut events, &mut add);
        }
        events
    }

    fn chips_in_row(
        &self,
        row: &mut Ui,
        events: &mut Vec<ChipEvent<K>>,
        add: &mut impl FnMut(&mut Ui, NewPress<'_>),
    ) {
        for chip in self.chips {
            let is_current = Selection::of(self.current == chip.key);
            let button = toggle_button(row, &short(&chip.name), is_current, self.config);
            if button.clicked() {
                events.push(ChipEvent::Choose(chip.key));
            }
            if chip.is_own {
                self.menu(&button, chip, events);
            }
            button.on_hover_text(format!("{}: {}", chip.name, self.words.hint));
        }
        let label = if self.chips.is_empty() {
            self.words.first
        } else {
            "+"
        };
        let new = toggle_button(row, label, Selection::Normal, self.config);
        // Кнопка подписана значком: вслух у неё должно быть имя.
        new.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, self.words.new));
        add(row, NewPress::Button(&new));
        new.on_hover_text(self.words.new_hint);
    }

    fn list(
        &self,
        row: &mut Ui,
        events: &mut Vec<ChipEvent<K>>,
        add: &mut impl FnMut(&mut Ui, NewPress<'_>),
    ) {
        let current = self.chips.iter().find(|chip| self.current == chip.key);
        let name = current.map_or("", |chip| chip.name.as_str());
        let button = list_button(row, &short(name), self.config);
        // По правому щелчку у той же кнопки открывается другое меню: номера у них должны быть разные.
        let list = Popup::menu(&button).id(button.id.with("chips"));
        list.show(|menu| {
            for chip in self.chips {
                let is_current = self.current == chip.key;
                if menu_marked_row(menu, &chip.name, is_current, self.config).clicked() {
                    events.push(ChipEvent::Choose(chip.key));
                }
            }
            menu_separator(menu, self.config);
            add(menu, NewPress::Menu);
        });
        if let Some(current) = current.filter(|chip| chip.is_own) {
            self.menu(&button, current, events);
        }
    }

    fn menu(&self, button: &Response, chip: &Chip<K>, events: &mut Vec<ChipEvent<K>>) {
        Popup::context_menu(button)
            // Щелчок в поле имени меню не закрывает.
            .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
            .show(|menu| {
                menu.set_width(MENU_WIDTH);
                name_field(menu, chip, events);
                menu_separator(menu, self.config);
                let copies = |menu: &mut Ui| {
                    let row = self
                        .words
                        .copy
                        .map(|copy| menu_row(menu, copy, self.config));
                    row.is_some_and(|row| row.clicked())
                };
                let event = if copies(menu) {
                    Some(ChipEvent::Copy(chip.key))
                } else if menu_row(menu, self.words.delete, self.config).clicked() {
                    Some(ChipEvent::Delete(chip.key))
                } else {
                    None
                };
                if let Some(event) = event {
                    events.push(event);
                    menu.close();
                }
            });
    }
}

/// Где показана кнопка нового.
pub(super) enum NewPress<'a> {
    /// Кнопка в ряду.
    Button(&'a Response),
    /// Место внизу списка: строки рисует хозяин.
    Menu,
}

fn name_field<K: Copy + Hash + Debug>(
    menu: &mut Ui,
    chip: &Chip<K>,
    events: &mut Vec<ChipEvent<K>>,
) {
    let id = menu.make_persistent_id(("chip-name", chip.key));
    let typed = menu.data(|data| data.get_temp::<String>(id));
    let mut typed = typed.unwrap_or_else(|| chip.name.clone());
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
        events.push(ChipEvent::Rename(chip.key, typed));
        if menu.input(|input| input.key_pressed(Key::Enter)) {
            menu.close();
        }
    }
}
