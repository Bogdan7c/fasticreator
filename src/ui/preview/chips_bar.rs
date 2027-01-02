//! Ряд кнопок с именами в шапке просмотра: виды графики, форматы кадра.
//!
//! Выбранный подсвечен, правый щелчок переименовывает и удаляет. Когда места мало, ряд сворачивается в одну
//! кнопку со списком. Что делать с нажатым, решает хозяин ряда: он получает номер и намерение.
use super::header_plan::{BarNeeds, BarUse};
use crate::widgets::deed::{self, LeadsTo as _, Onward};
use crate::{
    config::AppConfig,
    widgets::{
        button::{list_button, list_width, toggle_button, toggle_width},
        control::Selection,
        menu::{MENU_WIDTH, menu_header, menu_marked_row, menu_row, menu_separator},
    },
};
use egui::{Key, Popup, PopupCloseBehavior, Response, TextEdit, Ui, WidgetInfo, WidgetType};
use std::{fmt::Debug, hash::Hash};

/// Отступ ряда от названия панели.
const BAR_INSET: f32 = 8.0;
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
    /// Как эту вещь зовёт язык. Пусто — её в проекте нет.
    pub(super) address: Option<String>,
}

/// Слова ряда.
pub(super) struct Words {
    /// Заголовок в меню просмотра.
    pub(super) title: &'static str,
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
    pub(super) deeds: ChipDeeds,
}

/// Имена языка, которыми правят ряд.
#[derive(Debug, Clone, Copy)]
pub(super) struct ChipDeeds {
    pub(super) add: &'static str,
    pub(super) rename: &'static str,
    pub(super) remove: &'static str,
}

/// Что сделали с рядом.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum ChipEvent<K> {
    Choose(K),
    Rename(K, String),
    Copy(K),
    Delete(K),
}

/// Где стоит ряд.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum BarPlace {
    /// В шапке: `room` — сколько места ему досталось.
    Header { room: f32 },
    /// В меню просмотра: в шапке ряду тесно.
    Menu,
}

pub(super) struct ChipsBar<'a, K> {
    pub(super) config: &'a AppConfig,
    pub(super) words: Words,
    pub(super) chips: Vec<Chip<K>>,
    pub(super) current: K,
    /// Чей это ряд, как зовёт его язык. Пусто — всего проекта.
    pub(super) whose: Option<String>,
}

impl<K: Copy + PartialEq + Hash + Debug> ChipsBar<'_, K> {
    /// Сколько места нужно самому короткому виду ряда.
    pub(super) fn needs(&self, ui: &Ui) -> BarNeeds {
        let gap = ui.spacing().item_spacing.x;
        if self.chips.is_empty() {
            let only = BAR_INSET + toggle_width(ui, self.words.first) + gap;
            return BarNeeds {
                least: only,
                full: only,
                use_of_bar: BarUse::Offer,
            };
        }
        let list = list_width(ui, &short(self.current_name()));
        BarNeeds {
            least: BAR_INSET + list.min(self.row_width(ui)) + gap,
            full: BAR_INSET + self.row_width(ui) + gap,
            use_of_bar: BarUse::Choice,
        }
    }

    /// Все имена рядом и кнопка «+».
    fn row_width(&self, ui: &Ui) -> f32 {
        let gap = ui.spacing().item_spacing.x;
        let chips = self.chips.iter();
        let names: f32 = chips
            .map(|chip| toggle_width(ui, &short(&chip.name)) + gap)
            .sum();
        names + toggle_width(ui, "+")
    }

    fn current_name(&self) -> &str {
        let current = self.chips.iter().find(|chip| self.current == chip.key);
        current.map_or("", |chip| chip.name.as_str())
    }

    /// `add` наполняет то, что открывает кнопка нового, или сразу заводит его.
    pub(super) fn show(
        &self,
        ui: &mut Ui,
        place: BarPlace,
        add: impl FnMut(&mut Ui, NewPress<'_>),
    ) -> Vec<ChipEvent<K>> {
        let onward = Onward::from_here(ui);
        let events = match place {
            BarPlace::Header { room } => self.show_in_header(ui, room, add),
            BarPlace::Menu => self.show_in_menu(ui, add),
        };
        onward.belongs_to(ui, &self.whose);
        events
    }

    fn show_in_header(
        &self,
        row: &mut Ui,
        room: f32,
        mut add: impl FnMut(&mut Ui, NewPress<'_>),
    ) -> Vec<ChipEvent<K>> {
        let mut events = Vec::new();
        row.add_space(BAR_INSET);
        // Где не помещается всё, остаётся одна кнопка со списком.
        let fits = BAR_INSET + self.row_width(row) + row.spacing().item_spacing.x <= room;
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
        for chip in &self.chips {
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
        let new = new.leads_to(&[self.words.deeds.add]);
        deed::leading(row, &[self.words.deeds.add], |row| {
            add(row, NewPress::Button(&new));
        });
        new.on_hover_text(self.words.new_hint);
    }

    fn list(
        &self,
        row: &mut Ui,
        events: &mut Vec<ChipEvent<K>>,
        add: &mut impl FnMut(&mut Ui, NewPress<'_>),
    ) {
        let current = self.chips.iter().find(|chip| self.current == chip.key);
        let button = list_button(row, &short(self.current_name()), self.config);
        // По правому щелчку у той же кнопки открывается другое меню: номера у них должны быть разные.
        let list = Popup::menu(&button).id(button.id.with("chips"));
        list.show(|menu| self.rows(menu, events, add));
        if let Some(current) = current.filter(|chip| chip.is_own) {
            self.menu(&button, current, events);
        }
    }

    /// Весь ряд внутри меню просмотра: в шапке ему не хватило места.
    fn show_in_menu(
        &self,
        menu: &mut Ui,
        mut add: impl FnMut(&mut Ui, NewPress<'_>),
    ) -> Vec<ChipEvent<K>> {
        let mut events = Vec::new();
        menu_header(menu, self.words.title, self.config);
        self.rows(menu, &mut events, &mut add);
        menu_separator(menu, self.config);
        events
    }

    fn rows(
        &self,
        menu: &mut Ui,
        events: &mut Vec<ChipEvent<K>>,
        add: &mut impl FnMut(&mut Ui, NewPress<'_>),
    ) {
        for chip in &self.chips {
            let is_current = self.current == chip.key;
            if menu_marked_row(menu, &chip.name, is_current, self.config).clicked() {
                events.push(ChipEvent::Choose(chip.key));
            }
        }
        if !self.chips.is_empty() {
            menu_separator(menu, self.config);
        }
        deed::leading(menu, &[self.words.deeds.add], |menu| {
            add(menu, NewPress::Menu);
        });
    }

    fn menu(&self, button: &Response, chip: &Chip<K>, events: &mut Vec<ChipEvent<K>>) {
        Popup::context_menu(button)
            // Щелчок в поле имени меню не закрывает.
            .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
            .show(|menu| {
                menu.set_width(MENU_WIDTH);
                let onward = Onward::from_here(menu);
                deed::leading(menu, &[self.words.deeds.rename], |menu| {
                    name_field(menu, chip, events);
                });
                menu_separator(menu, self.config);
                let copies = |menu: &mut Ui| {
                    let row = self.words.copy.map(|copy| {
                        menu_row(menu, copy, self.config).leads_to(&[self.words.deeds.add])
                    });
                    row.is_some_and(|row| row.clicked())
                };
                let event = if copies(menu) {
                    Some(ChipEvent::Copy(chip.key))
                } else if menu_row(menu, self.words.delete, self.config)
                    .leads_to(&[self.words.deeds.remove])
                    .clicked()
                {
                    Some(ChipEvent::Delete(chip.key))
                } else {
                    None
                };
                onward.belongs_to(menu, &chip.address);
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
