//! Маска и клавиатура: Escape, Enter и Delete, пока инструмент маски открыт, и его открытие
//! из инспектора.
use super::EditorApp;
use crate::{
    editor::{EditorAction, EditorCommand},
    model::{ids::ClipId, mask::MaskOwner, project::MaskEdit},
    ui::{editor_request::EditorActionRequest, inspector::MaskRequest},
};
use egui::{Key, Modifiers};

const PICKING_OUT_OF_SIGHT: &str = "Move the playhead over the clip to pick an object.";
const DRAWING_OUT_OF_SIGHT: &str = "Move the playhead over the clip to draw its mask.";

impl EditorApp {
    pub(super) fn follow_mask_request(&mut self, request: MaskRequest) {
        // На кадре работает что-то одно.
        self.state.color_hand.put_away();
        self.state.track_tool.close();
        self.state.pin_tool.close();
        match request {
            MaskRequest::ShowPlace(is_shown) => self.state.mask_tool.show_place(is_shown),
            MaskRequest::Open(mask) => self.state.mask_tool.edit(mask),
            MaskRequest::Close => self.state.mask_tool.close(),
            MaskRequest::Draw { clip, owner } => self.start_mask_drawing(clip, owner),
            MaskRequest::ShowObject { clip, owner } => self.start_showing_object(clip, owner),
            MaskRequest::CutOut => self.cut_out_now(),
            MaskRequest::PutTitleBehind(mask) => self.put_title_behind(mask),
            MaskRequest::TakeFixTool(tool) => self.take_fix_tool(tool),
            MaskRequest::SetFixBrush(percent) => self.set_fix_brush(percent),
            MaskRequest::SetEdgeSnapping(percent) => self.set_edge_snapping(percent),
            MaskRequest::GoToFix(mask, number) => self.go_to_object_fix(mask, number),
            MaskRequest::RemoveFix(mask, number) => self.remove_object_fix(mask, number),
            MaskRequest::Retry(mask) => self.retry_cutout(mask),
            MaskRequest::FetchNetworks => self.fetch_object_networks(),
            MaskRequest::StopFetching => self.stop_fetching_object_networks(),
        }
    }

    fn start_mask_drawing(&mut self, clip: ClipId, owner: MaskOwner) {
        // Рисовать вслепую нельзя: контур ставят по картинке.
        match self.out_of_sight(clip, DRAWING_OUT_OF_SIGHT) {
            None => self.state.mask_tool.draw(clip, owner),
            Some(reason) => self.state.notify(reason),
        }
    }

    fn start_showing_object(&mut self, clip: ClipId, owner: MaskOwner) {
        // Модель могли положить в папку мимо программы.
        self.look_for_object_networks();
        match self.out_of_sight(clip, PICKING_OUT_OF_SIGHT) {
            None => self.state.mask_tool.show_object(clip, owner),
            Some(reason) => self.state.notify(reason),
        }
    }

    /// Клавиши открытого инструмента. Вызывается раньше сочетаний редактора: Backspace во
    /// время рисования убирает точку, а не клип.
    pub(super) fn follow_mask_keys(&mut self, ui: &egui::Ui) {
        if !self.state.mask_tool.is_open() {
            return;
        }
        let pressed = |key| ui.input_mut(|input| input.consume_key(Modifiers::NONE, key));
        if pressed(Key::Escape) {
            // Сначала кладут инструмент правки, потом закрывают саму маску.
            if self.state.mask_tool.fixing.tool().is_some() {
                self.take_fix_tool(None);
                return;
            }
            self.state.mask_tool.close();
            return;
        }
        if self.state.mask_tool.draft().is_some() {
            if pressed(Key::Enter) {
                self.finish_mask_drawing();
            } else if pressed(Key::Backspace) || pressed(Key::Delete) {
                self.undo_draft_point();
            }
        } else if self.state.held_delete().is_none()
            && let Some(mask) = self.state.mask_tool.mask_to_delete()
            && (pressed(Key::Backspace) || pressed(Key::Delete))
        {
            let clips = self.state.selection().clips();
            let clip = self.controller.document().sole_subject(clips);
            if let Some(clip) = clip.map(|clip| clip.id()) {
                self.edit_clip_mask(clip, MaskEdit::Remove { mask });
            }
        }
    }

    /// Пока маску тянут, Delete молчит: дальше по цепочке он удалил бы клип.
    pub(super) fn ignore_delete_under_the_hand(&self, ui: &egui::Ui) {
        ui.input_mut(|input| {
            for key in [Key::Backspace, Key::Delete] {
                input.consume_key(Modifiers::NONE, key);
            }
        });
    }

    /// Отмена во время рисования убирает последнюю точку: контура в истории ещё нет.
    ///
    /// `true` — действие на этом исчерпано.
    pub(super) fn undo_drawing_before(&mut self, action: EditorActionRequest) -> bool {
        let undoes = action == EditorActionRequest::Undo;
        undoes && (self.undo_draft_point() || self.state.draw_tool.undo_point())
    }

    fn undo_draft_point(&mut self) -> bool {
        let Some(draft) = self.state.mask_tool.draft_mut() else {
            return false;
        };
        if !draft.undo_point() {
            self.state.mask_tool.close();
        }
        true
    }

    fn finish_mask_drawing(&mut self) {
        let draft = self.state.mask_tool.draft();
        let ready = draft.and_then(|draft| {
            let clip = self.controller.document().clip(draft.clip())?;
            let template = draft.template_for(clip)?;
            let owner = draft.owner();
            Some((draft.clip(), MaskEdit::Add { owner, template }))
        });
        if let Some((clip, edit)) = ready {
            self.state.mask_tool.close();
            self.edit_clip_mask(clip, edit);
        }
    }

    pub(super) fn edit_clip_mask(&mut self, clip: ClipId, edit: MaskEdit) {
        let command = EditorCommand::EditClipMask { clip, edit };
        self.apply_actions(vec![EditorAction::Command(command)]);
    }
}
