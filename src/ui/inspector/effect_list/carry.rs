//! Перетаскивание правок и папок: черта показывает, куда встанет то, что несут.
use super::{EffectList, row::ROW_GAP};
use crate::{
    editor::EditorCommand,
    model::{
        creative::{EffectPlacement, FolderEdit},
        ids::{ClipId, EffectId, FolderId},
    },
    ui::inspector::rows::Edits,
};
use egui::{Rangef, Response, Sense, Stroke, Ui, vec2};

const DROP_LINE: f32 = 2.0;
/// Полоска под последней папкой: сюда правку кладут после папки, а не в неё.
const END_STRIP: f32 = 8.0;

/// Что несут мышью.
#[derive(Debug, Clone, Copy)]
pub(super) enum Carried {
    Effect(EffectId),
    Folder(FolderId),
}

/// Ноша помнит свой клип: на чужом списке она ничего не меняет.
#[derive(Debug, Clone, Copy)]
struct Load {
    clip: ClipId,
    carried: Carried,
}

/// Куда попадёт ноша, отпущенная на верхней и на нижней половине строки.
#[derive(Debug, Clone, Copy)]
pub(super) struct Landing {
    pub(super) above: EffectPlacement,
    pub(super) below: EffectPlacement,
    /// Насколько правее строки ляжет ноша, отпущенная на нижней половине.
    pub(super) below_indent: f32,
}

impl EffectList<'_> {
    pub(super) fn carry(&self, row: &Response, carried: Carried) {
        let clip = self.clips.clip.id();
        row.dnd_set_drag_payload(Load { clip, carried });
    }

    pub(super) fn receive(&self, ui: &Ui, row: &Response, landing: Landing, edits: &mut Edits) {
        let load = row.dnd_hover_payload::<Load>();
        let pointer = ui.input(|input| input.pointer.interact_pos());
        let (Some(load), Some(pointer)) = (load, pointer) else {
            return;
        };
        let clip = self.clips.clip.id();
        if load.clip != clip {
            return;
        }
        let place = row.rect;
        let (line, indent, placement) = if pointer.y < place.center().y {
            (place.top() - ROW_GAP / 2.0, 0.0, landing.above)
        } else {
            let line = place.bottom() + ROW_GAP / 2.0;
            (line, landing.below_indent, landing.below)
        };
        // Черта начинается там же, где встанет строка: видно, в папке она окажется или нет.
        let left = place.left() + indent;
        let stroke = Stroke::new(DROP_LINE, self.config.theme.accent);
        ui.painter()
            .hline(Rangef::new(left, place.right()), line, stroke);
        if row.dnd_release_payload::<Load>().is_none() {
            return;
        }
        edits.commands.push(match load.carried {
            Carried::Effect(effect) => EditorCommand::MoveClipEffect {
                clip,
                effect,
                placement,
            },
            Carried::Folder(folder) => EditorCommand::EditEffectFolder {
                clip,
                folder,
                edit: FolderEdit::Move(placement),
            },
        });
    }

    pub(super) fn end_strip(&self, ui: &mut Ui, edits: &mut Edits) {
        let size = vec2(ui.available_width(), END_STRIP);
        let (_, strip) = ui.allocate_exact_size(size, Sense::hover());
        let landing = Landing {
            above: EffectPlacement::Last,
            below: EffectPlacement::Last,
            below_indent: 0.0,
        };
        self.receive(ui, &strip, landing, edits);
    }
}
