//! Общие действия редактора: shortcut, кнопка и контекстное меню называют один intent.
//!
//! Модуль не меняет `Project` и не рисует панели. Он описывает доступные намерения и снимает
//! события клавиатуры только тогда, когда их не удерживает текстовый ввод или modal/popup.

use super::EditorApp;
use crate::editor::{EditorAction, EditorCommand};
use crate::engine::solids::KeepPlace;
use crate::library::CardKey;
use crate::model::ids::TableId;
use crate::model::project::GapPolicy;
use crate::model::project::Material;
use crate::model::time::TimeSpan;
use crate::state::EditorInputZone;
use crate::state::player::TransportAction;
pub(crate) use crate::ui::editor_request::EditorActionRequest;
use crate::ui::editor_request::{KeyboardOwner, collect_shortcuts};
use crate::ui::left_library::LibraryAction;
use crate::ui::timeline::toolbar::anchor_for_playhead;
use crate::ui::{file_menu::FileMenuChoice, notices};
use crate::widgets::control::Availability;
use egui::{Context, Key, Modifiers};

impl EditorApp {
    // Проверяем, перекрывает ли верхний слой документные shortcuts и Escape жеста.
    pub(super) fn modal_blocks_editor_input(&self) -> bool {
        self.save.question().is_some()
            || self.save.asks_now()
            || self.save.dialog_open()
            || self.close == super::close::CloseState::AsksAboutExport
            || self.export_ui.is_open()
            || self.project_settings.is_open()
            || self.state.shortcuts_open()
            || self.state.settings.is_open()
            || self.state.effect_source.is_some()
            || self.state.variants.is_asking()
            || self.homeless.is_some()
            || self.left_over.is_asked()
    }

    fn keyboard_owner(&self, context: &Context) -> KeyboardOwner {
        if self.modal_blocks_editor_input() {
            KeyboardOwner::Dialog
        } else if context.egui_wants_keyboard_input() {
            KeyboardOwner::TextField
        } else if self.state.input_zone() == EditorInputZone::Table {
            KeyboardOwner::Table
        } else if self.state.input_zone() == EditorInputZone::Library
            && self.state.tables.open_table().is_some()
        {
            // Монтажа за таблицей не видно: вставка и повтор вслепую не нужны никому.
            if self.has_library_choice() {
                KeyboardOwner::Shelf
            } else {
                KeyboardOwner::Table
            }
        } else {
            KeyboardOwner::Editor
        }
    }

    /// Есть ли в библиотеке то, к чему относится Delete: карточка, материал или слова расшифровки.
    fn has_library_choice(&self) -> bool {
        self.selected_speech().is_some()
            || self.selected_table_to_delete().is_some()
            || self.library_selection_to_delete().is_some()
    }

    /// Команда файла во время набора: поле отпускает фокус и отдаёт набранное в этом кадре,
    /// а сама команда ждёт следующего. Иначе проект сохранился бы без последнего значения.
    fn finish_typing_before(&mut self, actions: Vec<EditorActionRequest>, context: &Context) {
        if actions.is_empty() {
            return;
        }
        context.memory_mut(|memory| {
            if let Some(field) = memory.focused() {
                memory.surrender_focus(field);
            }
        });
        self.actions_after_typing = actions;
        context.request_repaint();
    }

    // Набор текста и открытые окна оставляют монтажу только безопасные сочетания.
    pub(super) fn follow_editor_shortcuts(&mut self, ui: &egui::Ui) {
        let context = ui.ctx();
        for action in std::mem::take(&mut self.actions_after_typing) {
            self.invoke_editor_action(action, context);
        }
        let owner = self.keyboard_owner(context);
        match owner {
            KeyboardOwner::Editor | KeyboardOwner::Table | KeyboardOwner::Shelf => {}
            KeyboardOwner::TextField => {
                let actions = collect_shortcuts(context, owner);
                self.finish_typing_before(actions, context);
                return;
            }
            KeyboardOwner::Dialog => {
                for action in collect_shortcuts(context, owner) {
                    self.invoke_editor_action(action, context);
                }
                return;
            }
        }
        // Escape после жеста принадлежит верхнему popup: он не запускает монтаж под меню.
        if egui::Popup::is_any_open(context)
            && context.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape))
        {
            egui::Popup::close_all(context);
            return;
        }
        for action in collect_shortcuts(context, owner) {
            self.invoke_editor_action(action, context);
        }
    }

    // Выполняем одно высокоуровневое действие независимо от источника ввода.
    //
    // Здесь намерение переводится к владельцу данных: controller для документа, PlayerState для
    // транспорта, SaveFlow для файлов и TimelineState для масштаба. Ни кнопка, ни shortcut не
    // получают второго пути к mutable `Project`.
    /// Открытая обрезка заканчивается раньше любого другого действия: иначе оно вошло бы в её
    /// жест и исчезло вместе с Cancel. Отмена отменяет саму обрезку, повторный Shift+C применяет.
    ///
    /// `true` — действие на этом исчерпано.
    fn finish_crop_before(&mut self, action: EditorActionRequest) -> bool {
        if self.state.canvas.crop_subject().is_none() {
            return false;
        }
        if action == EditorActionRequest::Undo {
            self.apply_actions(vec![EditorAction::CancelGesture]);
            return true;
        }
        self.finish_open_crop();
        action == EditorActionRequest::CropSelection
    }

    /// Принимает открытую обрезку, как кнопка Apply.
    pub(super) fn finish_open_crop(&mut self) {
        if self.state.canvas.crop_subject().is_some() {
            self.apply_actions(vec![EditorAction::CommitGesture]);
        }
    }

    pub(super) fn invoke_editor_action(&mut self, action: EditorActionRequest, context: &Context) {
        if self.finish_crop_before(action) || self.undo_drawing_before(action) {
            return;
        }
        if self.edit_selected_notes(action) {
            return;
        }
        let availability = self.editor_action_availability(action);
        if !availability.is_enabled() {
            if let Some(reason) = availability.reason() {
                self.state.notify(reason);
            }
            return;
        }

        match action {
            EditorActionRequest::TogglePlayback => {
                self.apply_transport_action(TransportAction::TogglePlayback)
            }
            EditorActionRequest::RecordVoice => self.toggle_voice_recording(),
            EditorActionRequest::NewProject => {
                self.apply_file_choice(FileMenuChoice::New, context.input(|input| input.time))
            }
            EditorActionRequest::ImportMedia => {
                self.apply_library_actions(vec![LibraryAction::ImportFiles]);
            }
            EditorActionRequest::ExportVideo => self.open_export(),
            EditorActionRequest::SaveProject => {
                self.apply_file_choice(FileMenuChoice::Save, context.input(|input| input.time))
            }
            EditorActionRequest::SaveProjectAs => {
                self.apply_file_choice(FileMenuChoice::SaveAs, context.input(|input| input.time))
            }
            EditorActionRequest::OpenProject => {
                self.apply_file_choice(FileMenuChoice::Open, context.input(|input| input.time))
            }
            EditorActionRequest::OpenSettings => self.open_settings(),
            EditorActionRequest::Quit => self.request_close(),
            EditorActionRequest::Undo => self.apply_actions(vec![EditorAction::Undo]),
            EditorActionRequest::Redo => self.apply_actions(vec![EditorAction::Redo]),
            EditorActionRequest::SelectTool(tool) => self.state.timeline.select_tool(tool),
            // Щелчок был по словам расшифровки: из монтажа уходят они.
            EditorActionRequest::DeleteSelection | EditorActionRequest::RippleDeleteSelection
                if self.selected_speech().is_some() =>
            {
                self.cut_speech();
            }
            EditorActionRequest::DeleteSelection | EditorActionRequest::RippleDeleteSelection
                if let Some(table) = self.selected_table_to_delete() =>
            {
                self.apply_library_actions(vec![LibraryAction::DeleteTable(table)]);
            }
            // Щелчок был по карточке библиотеки: стереть вместо неё клип монтажа нельзя.
            EditorActionRequest::DeleteSelection | EditorActionRequest::RippleDeleteSelection
                if let Some(material) = self.library_selection_to_delete() =>
            {
                self.apply_library_actions(vec![match material {
                    Material::Media(media) => LibraryAction::DeleteSource { media },
                    Material::Compound(compound) => LibraryAction::DeleteCompound { compound },
                }]);
            }
            EditorActionRequest::DeleteSelection => self.delete_selection(self.gap_policy()),
            EditorActionRequest::RippleDeleteSelection => self.delete_selection(GapPolicy::Close),
            EditorActionRequest::SplitAtPlayhead => self.split_at_playhead(),
            EditorActionRequest::SplitAllAtPlayhead => self.split_all_at_playhead(),
            EditorActionRequest::TrimToPlayhead(edge) => self.trim_to_playhead(edge),
            EditorActionRequest::PlaceSource(edit) => self.place_selected_source(edit),
            EditorActionRequest::PasteAttributes => self.paste_attributes(),
            EditorActionRequest::PasteEffects => self.paste_effects(),
            EditorActionRequest::LinkSelection => self.link_selection(),
            EditorActionRequest::DetachAudio => self.detach_audio(),
            EditorActionRequest::SelectClipAtPlayhead => self.select_clip_at_playhead(),
            EditorActionRequest::ToggleClipsEnabled => self.toggle_clips_enabled(),
            EditorActionRequest::FreezeFrame => self.freeze_frame(),
            EditorActionRequest::ReverseSelection => self.reverse_selection(),
            EditorActionRequest::ToggleSpeedLine => self.state.timeline.speed_line.toggle(),
            EditorActionRequest::AddSpeedPoint => self.add_speed_point(),
            EditorActionRequest::Range(edit) => self.edit_range(edit),
            EditorActionRequest::CheckOriginals => self.toggle_originals(),
            EditorActionRequest::NudgeFrames(frames) => self.nudge_selection(frames),
            EditorActionRequest::CompoundSelection => self.compound_selection(),
            EditorActionRequest::BreakApartCompound => self.break_apart_selection(),
            EditorActionRequest::GroupSelection => self.group_selection(),
            EditorActionRequest::UngroupSelection => self.ungroup_selection(),
            EditorActionRequest::ToggleMaskBelow => self.toggle_mask_below(),
            EditorActionRequest::MakeCompoundIndependent => self.make_selection_independent(),
            EditorActionRequest::PreparePhysics => self.keep_physics(KeepPlace::Cache),
            EditorActionRequest::KeepPhysics => self.keep_physics(KeepPlace::Project),
            EditorActionRequest::ForgetKeptPhysics => self.forget_kept_physics(),
            EditorActionRequest::OpenCompound => self.open_selected_compound(),
            EditorActionRequest::RelinkDrawing => self.choose_drawing_file(),
            EditorActionRequest::SaveTemplate(save) => self.save_template(save),
            EditorActionRequest::UpdateFromTemplate(copies) => self.update_from_template(copies),
            EditorActionRequest::OpenChartTable => self.open_chart_table(),
            EditorActionRequest::CloseCompound => self.close_compound(),
            EditorActionRequest::MirrorSelection => self.mirror_selection(),
            EditorActionRequest::RotateSelection => self.rotate_selection(),
            EditorActionRequest::CropSelection => self.crop_selection(),
            EditorActionRequest::AddMarker => {
                self.apply_actions(vec![EditorAction::Command(EditorCommand::AddMarker {
                    at: self.edit_point(),
                })])
            }
            EditorActionRequest::GoToEdit(target) => self.go_to_edit(target),
            EditorActionRequest::GoToStart => {
                self.apply_transport_action(TransportAction::GoToStart)
            }
            EditorActionRequest::GoToEnd => self.apply_transport_action(TransportAction::GoToEnd),
            EditorActionRequest::CutSelection => {
                self.invoke_editor_action(EditorActionRequest::CopySelection, context);
                self.delete_selection(self.gap_policy());
            }
            EditorActionRequest::CopySelection => {
                let selected = self.state.selection().clips();
                match self.controller.document().copy_clip_fragment(selected) {
                    Ok(fragment) => {
                        self.clipboard = Some(fragment);
                        // Fragment остаётся у editor, а текстовая подпись обеспечивает native
                        // Paste event даже при ранее пустом системном clipboard. Это не формат
                        // межпроцессного обмена монтажом; TextEdit получает обычный текст.
                        context.copy_text("Fasticreator clip selection".to_owned());
                        self.state.notify("Copied selected clips.");
                    }
                    Err(error) => self.state.notify(notices::clip_error_text(error)),
                }
            }
            EditorActionRequest::PasteAtPlayhead => {
                if let Some(fragment) = self.clipboard.clone() {
                    let at = self.edit_point();
                    // Курсор встаёт в конец копии: следующая вставка ляжет встык.
                    if let Some(end) = self.paste_fragment(fragment, at) {
                        self.apply_transport_action(TransportAction::Seek(end));
                    }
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
                        // Буфер обмена не трогаем: там может лежать другой клип.
                        if self.paste_fragment(fragment, at).is_some() {
                            self.state.notify("Duplicated.");
                        }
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
            EditorActionRequest::Shuttle(direction) => {
                self.apply_transport_action(TransportAction::Shuttle(direction))
            }
            EditorActionRequest::StepFrames(direction) => {
                self.apply_transport_action(TransportAction::StepFrames(direction))
            }
            EditorActionRequest::ZoomIn
            | EditorActionRequest::ZoomOut
            | EditorActionRequest::ZoomToFit => self.apply_timeline_zoom(action),
        }
    }

    /// Материал, к которому относится Delete: последний щелчок был в библиотеке.
    fn library_selection_to_delete(&self) -> Option<Material> {
        (self.state.input_zone() == EditorInputZone::Library)
            .then(|| self.state.library.selected_material())
            .flatten()
    }

    fn selected_table_to_delete(&self) -> Option<TableId> {
        let is_here = self.state.input_zone() == EditorInputZone::Library;
        match self.state.library.selected_card() {
            Some(CardKey::Table(table)) if is_here => Some(table),
            _ => None,
        }
    }

    // Центральная доступность одинакова для кнопки, shortcut и context menu.
    fn editor_action_availability(&self, action: EditorActionRequest) -> Availability {
        const NO_SELECTED_CLIP: &str = "Select a clip first.";
        const EMPTY_CLIPBOARD: &str = "Copy one or more clips before pasting.";
        match action {
            EditorActionRequest::Undo => self.history_buttons().undo,
            EditorActionRequest::Redo => self.history_buttons().redo,
            EditorActionRequest::PasteAttributes | EditorActionRequest::PasteEffects
                if self.clipboard.is_none() =>
            {
                Availability::disabled(EMPTY_CLIPBOARD)
            }
            EditorActionRequest::DeleteSelection | EditorActionRequest::RippleDeleteSelection
                if self.selected_speech().is_some()
                    || self.selected_table_to_delete().is_some()
                    || self.library_selection_to_delete().is_some() =>
            {
                Availability::enabled()
            }
            EditorActionRequest::DeleteSelection | EditorActionRequest::RippleDeleteSelection
                if self.state.selection().clips().is_empty()
                    && (self.state.selection().transition().is_some()
                        || self.state.marker.selected().is_some()
                        || self.selected_range().is_some()) =>
            {
                Availability::enabled()
            }
            EditorActionRequest::DeleteSelection
            | EditorActionRequest::RippleDeleteSelection
            | EditorActionRequest::PasteAttributes
            | EditorActionRequest::PasteEffects
            | EditorActionRequest::LinkSelection
            | EditorActionRequest::DetachAudio
            | EditorActionRequest::ToggleClipsEnabled
            | EditorActionRequest::ReverseSelection
            | EditorActionRequest::NudgeFrames(_)
            | EditorActionRequest::CompoundSelection
            | EditorActionRequest::BreakApartCompound
            | EditorActionRequest::GroupSelection
            | EditorActionRequest::UngroupSelection
            | EditorActionRequest::ToggleMaskBelow
            | EditorActionRequest::MakeCompoundIndependent
            | EditorActionRequest::OpenCompound
            | EditorActionRequest::MirrorSelection
            | EditorActionRequest::RotateSelection
            | EditorActionRequest::CropSelection
            | EditorActionRequest::CopySelection
            | EditorActionRequest::CutSelection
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

    // Меняет только presentation scale таймлайна; документ и viewport preview не затрагиваются.
    // Курсор при этом остаётся на месте, как и у кнопок масштаба.
    fn apply_timeline_zoom(&mut self, action: EditorActionRequest) {
        let width = self.state.timeline.body_width();
        let project = TimeSpan::of_project(self.controller.document().content_duration());
        let view = self.state.timeline.view(project, width);
        let anchor = anchor_for_playhead(view, width, self.state.player.playhead());
        match action {
            EditorActionRequest::ZoomIn => self.state.timeline.zoom_in(anchor, project, width),
            EditorActionRequest::ZoomOut => self.state.timeline.zoom_out(anchor, project, width),
            EditorActionRequest::ZoomToFit => self.state.timeline.fit(project),
            _ => unreachable!("масштаб вызывается только zoom action"),
        }
    }
}
