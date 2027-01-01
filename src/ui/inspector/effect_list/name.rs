//! Имя правки или папки набирают прямо в её строке.
use super::{
    EffectList,
    row::{DOT_WIDTH, NAME_SIZE},
};
use crate::widgets::deed::LeadsTo as _;
use crate::widgets::keyboard::take_keyboard;
use crate::{
    editor::EditorCommand,
    model::{
        creative::FolderEdit,
        effect_name::EffectName,
        ids::{EffectId, FolderId},
    },
    ui::inspector::rows::Edits,
    widgets::number_field::select_all,
};
use egui::{FontId, Id, Key, Rect, Response, TextEdit, Ui, WidgetInfo, WidgetType, vec2};

/// Чьё имя набирают.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Named {
    Effect(EffectId),
    Folder(FolderId),
}

#[derive(Debug, Clone)]
struct TypedName {
    owner: Named,
    text: String,
}

impl EffectList<'_> {
    fn typing_key(&self) -> Id {
        Id::new(("effect-name", self.clips.clip.id()))
    }

    pub(super) fn start_typing(&self, ui: &Ui, owner: Named, name: &str) {
        let text = name.to_owned();
        ui.data_mut(|kept| kept.insert_temp(self.typing_key(), TypedName { owner, text }));
        // Клавиатуру поле забирает уже сейчас, а нарисуют его в следующем кадре: иначе первые буквы достались бы сочетаниям окна.
        // Набранное сразу заменяет прежнее имя.
        let id = self.typing_field(owner);
        select_all(ui.ctx(), id, name);
        take_keyboard(ui.ctx(), id);
    }

    /// Свой у каждого имени: строка, на месте которой поле, для этого не нужна.
    fn typing_field(&self, owner: Named) -> Id {
        self.typing_key().with(owner)
    }

    /// Поле имени вместо самой строки. `false` — эту строку не переименовывают.
    pub(super) fn typed_name(
        &self,
        ui: &mut Ui,
        row: &Response,
        owner: Named,
        edits: &mut Edits,
    ) -> bool {
        let key = self.typing_key();
        let typed = ui.data(|kept| kept.get_temp::<TypedName>(key));
        let Some(mut typed) = typed.filter(|typed| typed.owner == owner) else {
            return false;
        };
        let id = self.typing_field(owner);
        let is_new = ui.ctx().memory(|memory| !memory.had_focus_last_frame(id));
        let area = Rect::from_min_max(row.rect.min + vec2(DOT_WIDTH - 4.0, 2.0), row.rect.max);
        let line = TextEdit::singleline(&mut typed.text).id(id);
        let field = ui.put(area, line.font(FontId::proportional(NAME_SIZE)));
        let label = match owner {
            Named::Effect(_) => "Correction name",
            Named::Folder(_) => "Folder name",
        };
        field.widget_info(|| WidgetInfo::labeled(WidgetType::TextEdit, true, label));
        let field = field.leads_to(match owner {
            Named::Effect(_) => &["effect.rename"],
            Named::Folder(_) => &["effect_folder.rename"],
        });
        if field.lost_focus() {
            ui.data_mut(|kept| kept.remove::<TypedName>(key));
            let is_cancelled = ui.input(|input| input.key_pressed(Key::Escape));
            if !is_cancelled && self.availability.is_enabled() {
                edits.commands.extend(self.rename(owner, &typed.text));
            }
            return true;
        }
        if is_new {
            field.request_focus();
            // Набранное сразу заменяет прежнее имя.
            select_all(ui.ctx(), id, &typed.text);
        }
        ui.data_mut(|kept| kept.insert_temp(key, typed));
        true
    }

    fn rename(&self, owner: Named, typed: &str) -> Option<EditorCommand> {
        let clip = self.clips.clip.id();
        let name = EffectName::new(typed);
        match owner {
            // Пустое поле или прежнее имя эффекта возвращают правке имя эффекта.
            Named::Effect(effect) => {
                let instance = self.clips.clip.effects().instance(effect);
                let label = instance.map(|instance| instance.kind().label());
                Some(EditorCommand::RenameClipEffect {
                    clip,
                    effect,
                    name: name.filter(|name| Some(name.as_str()) != label),
                })
            }
            // Безымянных папок не бывает: пустое поле оставляет прежнее имя.
            Named::Folder(folder) => name.map(|name| EditorCommand::EditEffectFolder {
                clip,
                folder,
                edit: FolderEdit::Rename(name),
            }),
        }
    }
}
