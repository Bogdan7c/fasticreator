//! Меню ключевых кадров: плавность хода и удаление. Одно и то же в инспекторе и на таймлайне.

use crate::config::AppConfig;
use crate::editor::{EditorAction, EditorCommand};
use crate::model::keyframe::{
    Bend, Easing, EasingPreset, KeyframeParameter, ShownKey, StyleParameter,
};
use crate::model::project::{Clip, PathEdit, PlaceAxes};
use crate::model::time::Time;
use crate::widgets::curve_editor::curve_editor;
use crate::widgets::menu::{MENU_WIDTH, menu_header, menu_marked_row, menu_row, menu_separator};
use egui::{Popup, PopupCloseBehavior, Response, SetOpenCommand, Ui};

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
        })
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
        let popup = Popup::context_menu(response);
        let popup = if button == MenuButton::Any && response.clicked() {
            popup.open_memory(SetOpenCommand::Bool(true))
        } else {
            popup
        };
        popup
            .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
            .show(|menu| {
                menu.set_min_width(MENU_WIDTH);
                menu.spacing_mut().item_spacing.y = 2.0;
                self.rows(selected, menu, config, actions);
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
        config: &AppConfig,
        actions: &mut Vec<EditorAction>,
    ) {
        let keys = self.addressees(selected);
        let clip = self.clip.id();
        let title = self.clip.parameter_label(self.parameter);
        menu_header(menu, &title.unwrap_or_default(), config);
        self.path_rows(menu, config, actions);
        if let Some((from, _)) = self.segment {
            self.easing_rows(menu, from, &keys, config, actions);
            menu_separator(menu, config);
        }
        let label = if keys.len() > 1 {
            "Delete selected keyframes"
        } else {
            "Delete keyframe"
        };
        if !keys.is_empty() && menu_row(menu, label, config).clicked() {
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
        if menu_row(menu, "Remove all keyframes", config).clicked()
            && let Some(value) = self.clip.parameter_at(self.parameter, self.playhead)
        {
            actions.push(EditorAction::Command(EditorCommand::StopClipAnimation {
                clip: self.clip.id(),
                parameter: self.parameter,
                value,
            }));
            menu.close();
        }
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
                        if menu_marked_row(menu, label, marked, config).clicked() && !marked {
                            let edit = PathEdit::Bend { at: key.at, bend };
                            chosen = Some(EditorCommand::EditClipPath { clip, edit });
                        }
                    }
                }
                // Скорость выравнивают между ключами: у двух ключей она и так одна.
                if track.keys().len() > 2
                    && menu_row(menu, "Same speed all the way", config).clicked()
                {
                    let edit = PathEdit::EvenOut;
                    chosen = Some(EditorCommand::EditClipPath { clip, edit });
                }
                if menu_row(menu, "Separate X and Y", config).clicked() {
                    chosen = Some(axes(PlaceAxes::Apart));
                }
            }
            KeyframeParameter::Style(StyleParameter::PositionX | StyleParameter::PositionY) => {
                if menu_row(menu, "Join X and Y", config).clicked() {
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
        let edit = curve_editor(menu, from.easing, MENU_WIDTH, config);
        let handles = [&edit.start, &edit.finish];
        if handles.iter().any(|handle| handle.drag_started()) {
            actions.push(EditorAction::BeginGesture);
        }
        actions.extend(edit.changed.map(command));
        if handles.iter().any(|handle| handle.drag_stopped()) {
            actions.push(EditorAction::CommitGesture);
        }
    }
}
