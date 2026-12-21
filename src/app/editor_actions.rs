//! Общие действия редактора: shortcut, кнопка и контекстное меню называют один intent.
//!
//! Модуль не меняет `Project` и не рисует панели. Он описывает доступные намерения и снимает
//! события клавиатуры только тогда, когда их не удерживает текстовый ввод или modal/popup.

use super::EditorApp;
use crate::editor::{EditorAction, EditorCommand};
use crate::model::time::TimeSpan;
use crate::state::EditorInputZone;
use crate::state::player::ShuttleDirection;
use crate::ui::{file_menu::FileMenuChoice, notices};
use crate::widgets::control::Availability;
use egui::{Context, Key, Modifiers};

/// Намерение, единое для кнопки, shortcut и контекстного меню.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EditorActionRequest {
    TogglePlayback,
    SaveProject,
    OpenProject,
    Undo,
    Redo,
    DeletePrimaryClip,
    SplitPrimaryClip,
    CopySelection,
    PasteAtPlayhead,
    DuplicateSelection,
    SelectAllClips,
    StepFrames(i32),
    // Перемотка клавишами J/K/L: повторное нажатие ускоряет.
    Shuttle(ShuttleDirection),
    ZoomIn,
    ZoomOut,
    ZoomToFit,
}

/// Строка видимой таблицы и единственный источник подписей shortcut-ов.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ShortcutDescription {
    pub action: EditorActionRequest,
    pub keys: &'static str,
    pub label: &'static str,
}

/// Полный список реально подключённых сочетаний, а не декоративная справка.
pub(crate) const SHORTCUTS: &[ShortcutDescription] = &[
    ShortcutDescription {
        action: EditorActionRequest::TogglePlayback,
        keys: "Space",
        label: "Play / pause",
    },
    ShortcutDescription {
        action: EditorActionRequest::SaveProject,
        keys: "Ctrl+S",
        label: "Save project",
    },
    ShortcutDescription {
        action: EditorActionRequest::OpenProject,
        keys: "Ctrl+O",
        label: "Open project",
    },
    ShortcutDescription {
        action: EditorActionRequest::Undo,
        keys: "Ctrl+Z",
        label: "Undo",
    },
    ShortcutDescription {
        action: EditorActionRequest::Redo,
        keys: "Ctrl+Shift+Z / Ctrl+Y",
        label: "Redo",
    },
    ShortcutDescription {
        action: EditorActionRequest::DeletePrimaryClip,
        keys: "Delete",
        label: "Delete selected clip",
    },
    ShortcutDescription {
        action: EditorActionRequest::SplitPrimaryClip,
        keys: "Ctrl+B",
        label: "Split at playhead",
    },
    ShortcutDescription {
        action: EditorActionRequest::CopySelection,
        keys: "Ctrl+C",
        label: "Copy selected clips",
    },
    ShortcutDescription {
        action: EditorActionRequest::PasteAtPlayhead,
        keys: "Ctrl+V",
        label: "Paste at playhead",
    },
    ShortcutDescription {
        action: EditorActionRequest::DuplicateSelection,
        keys: "Ctrl+D",
        label: "Duplicate selected clips",
    },
    ShortcutDescription {
        action: EditorActionRequest::SelectAllClips,
        keys: "Ctrl+A",
        label: "Select all clips",
    },
    ShortcutDescription {
        action: EditorActionRequest::StepFrames(-1),
        keys: "Left",
        label: "Previous frame",
    },
    ShortcutDescription {
        action: EditorActionRequest::StepFrames(1),
        keys: "Right",
        label: "Next frame",
    },
    ShortcutDescription {
        action: EditorActionRequest::Shuttle(ShuttleDirection::Backward),
        keys: "J",
        label: "Play backward, again: faster",
    },
    ShortcutDescription {
        action: EditorActionRequest::Shuttle(ShuttleDirection::Stop),
        keys: "K",
        label: "Stop",
    },
    ShortcutDescription {
        action: EditorActionRequest::Shuttle(ShuttleDirection::Forward),
        keys: "L",
        label: "Play forward, again: faster",
    },
    ShortcutDescription {
        action: EditorActionRequest::ZoomIn,
        keys: "Ctrl++",
        label: "Timeline zoom in",
    },
    ShortcutDescription {
        action: EditorActionRequest::ZoomOut,
        keys: "Ctrl+-",
        label: "Timeline zoom out",
    },
    ShortcutDescription {
        action: EditorActionRequest::ZoomToFit,
        keys: "Ctrl+0",
        label: "Fit timeline",
    },
];

/// Снимает shortcut-ы документа из текущего кадра.
///
/// Вызывающий уже проверил text-focus, modal и popup. Мы потребляем каждую клавишу ровно здесь,
/// поэтому она не запускает второе действие у нижележащей панели.
pub(crate) fn collect_shortcuts(
    context: &Context,
    zone: EditorInputZone,
) -> Vec<EditorActionRequest> {
    context.input_mut(|input| {
        let mut actions = Vec::new();
        let ctrl = Modifiers::CTRL;
        if input.consume_key(ctrl, Key::S) {
            actions.push(EditorActionRequest::SaveProject);
        }
        if input.consume_key(ctrl, Key::O) {
            actions.push(EditorActionRequest::OpenProject);
        }
        if input.consume_key(ctrl, Key::Z) {
            actions.push(EditorActionRequest::Undo);
        }
        if input.consume_key(
            Modifiers {
                shift: true,
                ..ctrl
            },
            Key::Z,
        ) || input.consume_key(ctrl, Key::Y)
        {
            actions.push(EditorActionRequest::Redo);
        }

        // Монтажные команды требуют конкретной document zone: ни один shortcut не выбирает
        // «похожий» объект сам и не подменяет текстовый Ctrl+A своим выделением.
        if zone == EditorInputZone::Timeline {
            if input.consume_key(Modifiers::NONE, Key::Delete) {
                actions.push(EditorActionRequest::DeletePrimaryClip);
            }
            if input.consume_key(ctrl, Key::B) {
                actions.push(EditorActionRequest::SplitPrimaryClip);
            }
            // egui-winit заменяет native clipboard keys на semantic events.
            // Headless Key и native Copy/Paste сходятся здесь ровно в одно действие.
            if input.consume_key(ctrl, Key::C)
                || input
                    .events
                    .iter()
                    .any(|event| matches!(event, egui::Event::Copy))
            {
                input
                    .events
                    .retain(|event| !matches!(event, egui::Event::Copy));
                actions.push(EditorActionRequest::CopySelection);
            }
            if input.consume_key(ctrl, Key::V)
                || input
                    .events
                    .iter()
                    .any(|event| matches!(event, egui::Event::Paste(_)))
            {
                input
                    .events
                    .retain(|event| !matches!(event, egui::Event::Paste(_)));
                actions.push(EditorActionRequest::PasteAtPlayhead);
            }
            if input.consume_key(ctrl, Key::D) {
                actions.push(EditorActionRequest::DuplicateSelection);
            }
            if input.consume_key(ctrl, Key::A) {
                actions.push(EditorActionRequest::SelectAllClips);
            }
            if input.consume_key(ctrl, Key::Plus) {
                actions.push(EditorActionRequest::ZoomIn);
            }
            if input.consume_key(ctrl, Key::Minus) {
                actions.push(EditorActionRequest::ZoomOut);
            }
            if input.consume_key(ctrl, Key::Num0) {
                actions.push(EditorActionRequest::ZoomToFit);
            }
        }
        if matches!(zone, EditorInputZone::Timeline | EditorInputZone::Preview) {
            if input.consume_key(Modifiers::NONE, Key::Space) {
                actions.push(EditorActionRequest::TogglePlayback);
            }
            if input.consume_key(Modifiers::NONE, Key::ArrowLeft) {
                actions.push(EditorActionRequest::StepFrames(-1));
            }
            if input.consume_key(Modifiers::NONE, Key::ArrowRight) {
                actions.push(EditorActionRequest::StepFrames(1));
            }
            for (key, direction) in [
                (Key::J, ShuttleDirection::Backward),
                (Key::K, ShuttleDirection::Stop),
                (Key::L, ShuttleDirection::Forward),
            ] {
                if input.consume_key(Modifiers::NONE, key) {
                    actions.push(EditorActionRequest::Shuttle(direction));
                }
            }
        }
        actions
    })
}

impl EditorApp {
    // Проверяем, перекрывает ли верхний слой документные shortcuts и Escape жеста.
    pub(super) fn modal_blocks_editor_input(&self) -> bool {
        self.save.question().is_some() || self.export_ui.is_open() || self.state.shortcuts_open()
    }

    // Читаем document shortcuts только когда egui не отдал клавиатуру TextEdit или верхнему popup.
    pub(super) fn follow_editor_shortcuts(&mut self, ui: &egui::Ui) {
        let context = ui.ctx();
        if self.modal_blocks_editor_input() || context.egui_wants_keyboard_input() {
            return;
        }
        // Escape после жеста принадлежит верхнему popup: он не запускает монтаж под меню.
        if egui::Popup::is_any_open(context)
            && context.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape))
        {
            egui::Popup::close_all(context);
            return;
        }
        for action in collect_shortcuts(context, self.state.input_zone()) {
            self.invoke_editor_action(action, context);
        }
    }

    // Выполняем одно высокоуровневое действие независимо от источника ввода.
    //
    // Здесь намерение переводится к владельцу данных: controller для документа, PlayerState для
    // транспорта, SaveFlow для файлов и TimelineState для масштаба. Ни кнопка, ни shortcut не
    // получают второго пути к mutable `Project`.
    pub(super) fn invoke_editor_action(&mut self, action: EditorActionRequest, context: &Context) {
        let availability = self.editor_action_availability(action);
        if !availability.is_enabled() {
            if let Some(reason) = availability.reason() {
                self.state.notify(reason);
            }
            return;
        }

        match action {
            EditorActionRequest::TogglePlayback => {
                self.apply_transport_action(crate::state::player::TransportAction::TogglePlayback)
            }
            EditorActionRequest::SaveProject => {
                self.apply_file_choice(FileMenuChoice::Save, context.input(|input| input.time))
            }
            EditorActionRequest::OpenProject => {
                self.apply_file_choice(FileMenuChoice::Open, context.input(|input| input.time))
            }
            EditorActionRequest::Undo => self.apply_actions(vec![EditorAction::Undo]),
            EditorActionRequest::Redo => self.apply_actions(vec![EditorAction::Redo]),
            EditorActionRequest::DeletePrimaryClip => {
                self.delete_primary_from_editor_action(context)
            }
            EditorActionRequest::SplitPrimaryClip => {
                if let Some(clip) = self.state.primary_clip() {
                    self.split_primary_from_editor_action(clip);
                }
            }
            EditorActionRequest::CopySelection => {
                let selected = self.state.selection().clips();
                match self.controller.document().copy_clip_fragment(selected) {
                    Ok(fragment) => {
                        self.clipboard = Some(fragment);
                        // Fragment остаётся у editor, а текстовая подпись обеспечивает native
                        // Paste event даже при ранее пустом системном clipboard. Это не формат
                        // межпроцессного обмена монтажом; TextEdit получает обычный текст.
                        context.copy_text("Fasticut clip selection".to_owned());
                        self.state.notify("Copied selected clips.");
                    }
                    Err(error) => self.state.notify(notices::clip_error_text(error)),
                }
            }
            EditorActionRequest::PasteAtPlayhead => {
                if let Some(fragment) = self.clipboard.clone() {
                    self.apply_actions(vec![EditorAction::Command(
                        EditorCommand::PasteClipFragment {
                            fragment,
                            at: self.state.player.playhead(),
                        },
                    )]);
                }
            }
            EditorActionRequest::DuplicateSelection => {
                let selected = self.state.selection().clips();
                match self.controller.document().copy_clip_fragment(selected) {
                    Ok(fragment) => {
                        let latest_end = selected
                            .iter()
                            .filter_map(|clip| {
                                self.controller
                                    .document()
                                    .clip(*clip)
                                    .map(|clip| clip.end())
                            })
                            .max();
                        // Fragment собран, значит выделение непусто; но состояние не доверяем
                        // слепо: исчезнувший клип — видимый отказ, а не panic в UI-пути.
                        let Some(at) = latest_end else {
                            self.state.notify(notices::clip_error_text(
                                crate::model::project::ClipOpError::ClipNotFound,
                            ));
                            return;
                        };
                        self.clipboard = Some(fragment.clone());
                        self.apply_actions(vec![EditorAction::Command(
                            EditorCommand::PasteClipFragment { fragment, at },
                        )]);
                    }
                    Err(error) => self.state.notify(notices::clip_error_text(error)),
                }
            }
            EditorActionRequest::SelectAllClips => {
                let clips = self
                    .controller
                    .document()
                    .tracks()
                    .iter()
                    .flat_map(|track| track.clips().iter().map(|clip| clip.id()))
                    .collect::<Vec<_>>();
                self.state.set_selection(&clips, false);
                self.state.notify("Selected all clips.");
            }
            EditorActionRequest::Shuttle(direction) => self
                .apply_transport_action(crate::state::player::TransportAction::Shuttle(direction)),
            EditorActionRequest::StepFrames(direction) => self.apply_transport_action(
                crate::state::player::TransportAction::StepFrames(direction),
            ),
            EditorActionRequest::ZoomIn
            | EditorActionRequest::ZoomOut
            | EditorActionRequest::ZoomToFit => self.apply_timeline_zoom(action, context),
        }
    }

    // Центральная доступность одинакова для кнопки, shortcut и context menu.
    fn editor_action_availability(&self, action: EditorActionRequest) -> Availability {
        const NO_SELECTED_CLIP: &str = "Select a clip first.";
        const EMPTY_CLIPBOARD: &str = "Copy one or more clips before pasting.";
        match action {
            EditorActionRequest::Undo => self.history_buttons().undo,
            EditorActionRequest::Redo => self.history_buttons().redo,
            EditorActionRequest::DeletePrimaryClip
            | EditorActionRequest::SplitPrimaryClip
            | EditorActionRequest::CopySelection
            | EditorActionRequest::DuplicateSelection => {
                let selected = self.state.selection().clips();
                if selected.is_empty()
                    || selected
                        .iter()
                        .any(|clip| self.controller.document().clip(*clip).is_none())
                {
                    Availability::disabled(NO_SELECTED_CLIP)
                } else {
                    Availability::enabled()
                }
            }
            EditorActionRequest::PasteAtPlayhead if self.clipboard.is_none() => {
                Availability::disabled(EMPTY_CLIPBOARD)
            }
            _ => Availability::enabled(),
        }
    }

    // Удаление делегирует существующему planner-у магнита и link-групп, а не изобретает его заново.
    fn delete_primary_from_editor_action(&mut self, context: &Context) {
        let Some(clip) = self.state.primary_clip() else {
            return;
        };
        let modes = crate::ui::timeline::gesture::EditModes {
            snapping: false,
            magnet: self.state.timeline.main_magnet,
            linked: self.state.timeline.linked_tracks,
            snap_threshold_px: 0.0,
        };
        let outcome =
            crate::ui::timeline::delete::delete_clip(self.controller.document(), clip, modes);
        match (outcome.refusal, outcome.blocked) {
            (Some(error), _) => self.state.notify(notices::clip_error_text(error)),
            (None, true) => self.state.notify(notices::LINKED_EDIT_BLOCKED),
            (None, false) => self.apply_timeline_actions(outcome.actions, context),
        }
    }

    // Разрез shortcut-ом использует тот же linked planner, что инструмент и контекстное меню.
    fn split_primary_from_editor_action(&mut self, clip: crate::model::ids::ClipId) {
        let outcome = crate::ui::timeline::split::split_clip(
            self.controller.document(),
            clip,
            self.state.player.playhead(),
            self.state.timeline.linked_tracks,
        );
        match (outcome.refusal, outcome.blocked) {
            (Some(error), _) => self.state.notify(notices::clip_error_text(error)),
            (None, true) => self.state.notify(notices::LINKED_EDIT_BLOCKED),
            (None, false) => self.apply_actions(outcome.actions),
        }
    }

    // Меняет только presentation scale таймлайна; документ и viewport preview не затрагиваются.
    fn apply_timeline_zoom(&mut self, action: EditorActionRequest, context: &Context) {
        let width = context.content_rect().width().max(1.0);
        let project = TimeSpan::of_project(self.controller.document().content_duration());
        let anchor = width / 2.0;
        match action {
            EditorActionRequest::ZoomIn => self.state.timeline.zoom_in(anchor, project, width),
            EditorActionRequest::ZoomOut => self.state.timeline.zoom_out(anchor, project, width),
            EditorActionRequest::ZoomToFit => self.state.timeline.fit(project),
            _ => unreachable!("масштаб вызывается только zoom action"),
        }
    }
}
