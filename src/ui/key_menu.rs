//! Меню ключевых кадров: плавность хода и удаление. Одно и то же в инспекторе и на таймлайне.

use crate::config::AppConfig;
use crate::curve_shelf::{CurveRequest, CurveShelf, SavedCurve};
use crate::editor::{EditorAction, EditorCommand};
use crate::model::keyframe::{
    Bend, Cycle, Easing, EasingPreset, KeyframeParameter, RepeatWay, ShownKey, Spring,
    StyleParameter,
};
use crate::model::project::{Clip, PathEdit, PlaceAxes};
use crate::model::time::Time;
use crate::theme::shape::icon_in;
use crate::ui::name_field;
use crate::widgets::curve_editor::curve_editor;
use crate::widgets::deed::{self, LeadsTo as _};
use crate::widgets::menu::{MENU_WIDTH, menu_header, menu_marked_row, menu_row, menu_separator};
use crate::widgets::segmented::segmented;
use crate::widgets::{
    chrome::report_button_accessibility,
    control::Availability,
    icons::{IconKind, draw_icon},
};
use egui::{
    Popup, PopupCloseBehavior, Rect, Response, ScrollArea, Sense, SetOpenCommand, Ui, Vec2,
};

/// О каких ключах меню.
#[derive(Clone, Copy)]
pub struct KeyMenu<'a> {
    pub clip: &'a Clip,
    pub parameter: KeyframeParameter,
    /// Ключ, который меню умеет удалить.
    pub key: Option<ShownKey>,
    /// Отрезок между ключами, плавность которого меняют.
    pub segment: Option<(ShownKey, ShownKey)>,
    /// Момент проекта на курсоре: на его значении ручка останется без анимации.
    pub playhead: Time,
    /// Свои плавности. `None` — полки под рукой нет.
    pub curves: Option<&'a CurveShelf>,
}

/// По какой кнопке мыши меню открывается.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuButton {
    /// Щелчок по этому месту больше ничего не значит.
    Any,
    /// Левая кнопка занята: выбирает ключ или ставит его.
    Secondary,
}

impl<'a> KeyMenu<'a> {
    /// Меню ключа `at`: ход от него к следующему, а у последнего — ход к нему.
    pub fn of_key(
        clip: &'a Clip,
        parameter: KeyframeParameter,
        at: Time,
        playhead: Time,
    ) -> Option<Self> {
        let track = clip.keyframe_track(parameter)?;
        let before = || {
            let previous = track.previous(at)?;
            track.segment_at(previous.at)
        };
        Some(Self {
            clip,
            parameter,
            key: track.key_at(at),
            segment: clip
                .changes_smoothly(parameter)
                .then(|| track.segment_at(at).or_else(before))
                .flatten(),
            playhead,
            curves: None,
        })
    }

    pub const fn with_curves(self, curves: Option<&'a CurveShelf>) -> Self {
        Self { curves, ..self }
    }

    pub fn show(
        self,
        response: &Response,
        button: MenuButton,
        config: &AppConfig,
        actions: &mut Vec<EditorAction>,
    ) {
        self.show_for(&[], response, button, config, actions);
    }

    /// То же меню, а под ним — строки хозяина ромбика.
    pub fn show_with(
        self,
        response: &Response,
        button: MenuButton,
        config: &AppConfig,
        actions: &mut Vec<EditorAction>,
        more: impl FnOnce(&mut Ui, &mut Vec<EditorAction>),
    ) {
        open_menu(response, button, |menu| {
            self.rows(&[], menu, response, config, actions);
            more(menu, actions);
        });
    }

    /// Показывает меню у `response`. Выбор плавности его не закрывает: видно, как меняется ход.
    /// Если ключ меню есть среди `selected`, правки достаются им всем.
    pub fn show_for(
        self,
        selected: &[(KeyframeParameter, Time)],
        response: &Response,
        button: MenuButton,
        config: &AppConfig,
        actions: &mut Vec<EditorAction>,
    ) {
        open_menu(response, button, |menu| {
            self.rows(selected, menu, response, config, actions);
        });
    }

    /// Ключи, которым достаётся правка: выбранные вместе с этим или он один.
    fn addressees(self, selected: &[(KeyframeParameter, Time)]) -> Vec<(KeyframeParameter, Time)> {
        let own = self.key.map(|key| (self.parameter, key.at));
        match own {
            Some(own) if selected.contains(&own) => selected.to_vec(),
            own => own.into_iter().collect(),
        }
    }

    fn rows(
        self,
        selected: &[(KeyframeParameter, Time)],
        menu: &mut Ui,
        opener: &Response,
        config: &AppConfig,
        actions: &mut Vec<EditorAction>,
    ) {
        let keys = self.addressees(selected);
        let clip = self.clip.id();
        let title = self.clip.parameter_label(self.parameter);
        menu_header(menu, &title.unwrap_or_default(), config);
        self.path_rows(menu, config, actions);
        if let Some((from, _)) = self.segment {
            deed::leading(menu, &["key.set_easing"], |menu| {
                self.easing_rows(menu, from, &keys, config, actions);
            });
            if let Some(shelf) = self.curves {
                deed::leading(menu, &["shelf.put"], |menu| {
                    save_row(menu, opener, shelf, from.easing, config);
                });
            }
            menu_separator(menu, config);
        }
        self.repeat_rows(menu, config, actions);
        let label = if keys.len() > 1 {
            "Delete selected keyframes"
        } else {
            "Delete keyframe"
        };
        if !keys.is_empty()
            && menu_row(menu, label, config)
                .leads_to(&["key.delete"])
                .clicked()
        {
            let parts = keys
                .iter()
                .map(|(parameter, at)| EditorCommand::DeleteClipKeyframe {
                    clip,
                    parameter: *parameter,
                    at: *at,
                });
            let group = EditorCommand::Group(parts.collect());
            actions.push(EditorAction::Command(group));
            menu.close();
        }
        if menu_row(menu, "Remove all keyframes", config)
            .leads_to(&["knob.stop"])
            .clicked()
            && let Some(value) = self.clip.parameter_at(self.parameter, self.playhead)
        {
            // Ведущая остаётся и прибавит своё сама.
            let own = self
                .clip
                .own_for_shown(self.parameter, value.clone(), self.playhead);
            actions.push(EditorAction::Command(EditorCommand::StopClipAnimation {
                clip: self.clip.id(),
                parameter: self.parameter,
                value: own.unwrap_or(value),
            }));
            menu.close();
        }
    }

    /// Что идёт после последнего ключа.
    fn repeat_rows(self, menu: &mut Ui, config: &AppConfig, actions: &mut Vec<EditorAction>) {
        let track = self.clip.keyframe_track(self.parameter);
        let Some(track) = track.filter(|track| track.keys().len() > 1) else {
            return;
        };
        if !self.parameter.can_repeat() {
            return;
        }
        let current = track.cycle().map(Cycle::way);
        menu_header(menu, "After the last keyframe", config);
        let [again, back] = RepeatWay::ALL.map(|way| (Some(way), way.label()));
        let mut way = current;
        deed::leading(menu, &["key.repeat"], |menu| {
            segmented(menu, &[(None, "Stay"), again, back], &mut way, config);
        });
        if way != current {
            actions.push(EditorAction::Command(EditorCommand::RepeatClipKeyframes {
                clip: self.clip.id(),
                parameter: self.parameter,
                way,
            }));
        }
        menu_separator(menu, config);
    }

    /// То, что есть только у места клипа: изгиб пути, ровная скорость и раздельные оси.
    fn path_rows(self, menu: &mut Ui, config: &AppConfig, actions: &mut Vec<EditorAction>) {
        let clip = self.clip.id();
        let axes = |axes| EditorCommand::SetClipPlaceAxes { clip, axes };
        let mut chosen = None;
        match self.parameter {
            KeyframeParameter::Position => {
                let track = self.clip.keyframes().path().track();
                if let Some(key) = self.key.and_then(|key| track.key_at(key.at)) {
                    for (bend, label) in [(Bend::Smooth, "Curve"), (Bend::Corner, "Corner")] {
                        let marked = key.value.bend() == bend;
                        if menu_marked_row(menu, label, marked, config)
                            .leads_to(&["path.bend"])
                            .clicked()
                            && !marked
                        {
                            let edit = PathEdit::Bend { at: key.at, bend };
                            chosen = Some(EditorCommand::EditClipPath { clip, edit });
                        }
                    }
                }
                // Скорость выравнивают между ключами: у двух ключей она и так одна.
                if track.keys().len() > 2
                    && menu_row(menu, "Same speed all the way", config)
                        .leads_to(&["path.even_out"])
                        .clicked()
                {
                    let edit = PathEdit::EvenOut;
                    chosen = Some(EditorCommand::EditClipPath { clip, edit });
                }
                if menu_row(menu, "Separate X and Y", config)
                    .leads_to(&["clip.set_place_axes"])
                    .clicked()
                {
                    chosen = Some(axes(PlaceAxes::Apart));
                }
            }
            KeyframeParameter::Style(StyleParameter::PositionX | StyleParameter::PositionY) => {
                if menu_row(menu, "Join X and Y", config)
                    .leads_to(&["clip.set_place_axes"])
                    .clicked()
                {
                    chosen = Some(axes(PlaceAxes::Together));
                }
            }
            _ => return,
        }
        if let Some(command) = chosen {
            actions.push(EditorAction::Command(command));
            menu.close();
        }
        menu_separator(menu, config);
    }

    fn easing_rows(
        self,
        menu: &mut Ui,
        from: ShownKey,
        keys: &[(KeyframeParameter, Time)],
        config: &AppConfig,
        actions: &mut Vec<EditorAction>,
    ) {
        // У одного ключа меню правит показанный отрезок: у последнего ключа это ход к нему.
        let starts = if keys.len() > 1 {
            keys.to_vec()
        } else {
            vec![(self.parameter, from.at)]
        };
        let command = |easing: Easing| {
            let parts = starts
                .iter()
                .map(|(parameter, at)| EditorCommand::SetClipKeyframeEasing {
                    clip: self.clip.id(),
                    parameter: *parameter,
                    at: *at,
                    easing,
                });
            EditorAction::Command(EditorCommand::Group(parts.collect()))
        };
        let current = from.easing.preset();
        for preset in EasingPreset::ALL {
            let marked = current == Some(preset);
            if menu_marked_row(menu, preset.label(), marked, config).clicked() && !marked {
                actions.push(command(preset.easing()));
            }
        }
        let is_spring = matches!(from.easing, Easing::Spring(_));
        if menu_marked_row(menu, "Spring", is_spring, config).clicked() && !is_spring {
            actions.push(command(Easing::Spring(Spring::USUAL)));
        }
        if let Some(shelf) = self.curves
            && let Some(easing) = saved_rows(menu, shelf, from.easing, config)
        {
            actions.push(command(easing));
        }
        let edit = curve_editor(menu, from.easing, MENU_WIDTH, config);
        let handles = &edit.handles;
        if handles.iter().any(|handle| handle.drag_started()) {
            actions.push(EditorAction::BeginGesture);
        }
        actions.extend(edit.changed.map(command));
        if handles.iter().any(|handle| handle.drag_stopped()) {
            actions.push(EditorAction::CommitGesture);
        }
    }
}

fn open_menu(response: &Response, button: MenuButton, rows: impl FnOnce(&mut Ui)) {
    let popup = Popup::context_menu(response);
    let popup = if button == MenuButton::Any && response.clicked() {
        popup.open_memory(SetOpenCommand::Bool(true))
    } else {
        popup
    };
    popup
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
        .show(|menu| {
            // Ширина твёрдая: переключатель внутри занял бы всё окно.
            menu.set_width(MENU_WIDTH);
            menu.spacing_mut().item_spacing.y = 2.0;
            rows(menu);
        });
}

const DELETE_BUTTON: f32 = 20.0;
/// Место под четыре своих плавности, остальные прокручиваются: меню обязано влезать в окно.
const SAVED_HEIGHT: f32 = 112.0;

/// Строки своих плавностей. Отдаёт выбранную.
fn saved_rows(
    menu: &mut Ui,
    shelf: &CurveShelf,
    current: Easing,
    config: &AppConfig,
) -> Option<Easing> {
    let mut chosen = None;
    let list = ScrollArea::vertical().id_salt("saved-curves");
    let list = list
        .max_height(SAVED_HEIGHT)
        .min_scrolled_height(SAVED_HEIGHT);
    list.show(menu, |menu| {
        for curve in shelf.saved() {
            let marked = curve.easing == current;
            let row = menu_marked_row(menu, &curve.name, marked, config);
            // Корзина видна у строки под мышью: в покое список остаётся списком имён.
            // Справа от неё остаётся место для галочки.
            let center = row.rect.right_center() - Vec2::new(DELETE_BUTTON * 1.5, 0.0);
            let place = Rect::from_center_size(center, Vec2::splat(DELETE_BUTTON));
            let button = menu.interact(place, row.id.with("delete"), Sense::click());
            let label = format!("Delete curve {}", curve.name);
            report_button_accessibility(&button, Availability::enabled(), &label);
            let button = button.leads_to(&["shelf.remove"]);
            if row.contains_pointer() || button.hovered() {
                let color = if button.hovered() {
                    config.theme.text_primary
                } else {
                    config.theme.text_secondary
                };
                let sign = Rect::from_center_size(center, Vec2::splat(icon_in(DELETE_BUTTON)));
                draw_icon(menu.painter(), sign, IconKind::Trash, color);
            }
            if button.clicked() {
                let name = curve.name.clone();
                shelf.ask(CurveRequest::Forget { name });
            } else if row.clicked() && !marked {
                chosen = Some(curve.easing);
            }
        }
    });
    chosen
}

/// Сохранить показанный ход под именем. Строка стоит всегда: появись она посреди протяжки, меню
/// выросло бы и точка кривой уехала бы из-под руки.
fn save_row(
    menu: &mut Ui,
    opener: &Response,
    shelf: &CurveShelf,
    easing: Easing,
    config: &AppConfig,
) {
    let id = opener.id.with("name-the-curve");
    let is_naming = menu.data(|kept| kept.get_temp::<bool>(id)).unwrap_or(false);
    if !is_naming {
        if menu_row(menu, "Save this curve…", config).clicked() {
            menu.data_mut(|kept| kept.insert_temp(id, true));
            name_field::open(menu, "Curve name");
        }
        return;
    }
    if let Some(name) = name_field::show(menu, opener, "Curve name", config).entered {
        shelf.ask(CurveRequest::Save(SavedCurve { name, easing }));
        menu.data_mut(|kept| kept.insert_temp(id, false));
    }
}
