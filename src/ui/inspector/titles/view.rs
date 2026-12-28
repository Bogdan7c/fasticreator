//! Титры выделения: общие значения и правки, которые достаются каждому из них.
use super::super::{
    LivePreview,
    selection_view::{InspectorSelection, PropertyValue, common_value, pack_commands},
};
use crate::{
    editor::{EditorCommand, text_edit::commands_for_text},
    model::{
        project::ClipContent,
        text::{TextEdit, TextParameter, TextPresentation, TextStyle, TextTemplate},
    },
};

impl InspectorSelection<'_> {
    pub(super) fn text_value(&self) -> PropertyValue<String> {
        common_value(self.clips().filter_map(|clip| match clip.content() {
            ClipContent::Text { text } => Some(text.clone()),
            ClipContent::Media(_)
            | ClipContent::Shape(_)
            | ClipContent::Simulation(_)
            | ClipContent::Matter
            | ClipContent::Instrument(_)
            | ClipContent::Adjustment
            | ClipContent::Group { .. }
            | ClipContent::Force
            | ClipContent::Compound(_) => None,
        }))
    }

    /// Свойство вида, каким он виден на курсоре.
    pub(super) fn title_style<T: Clone + PartialEq>(
        &self,
        read: impl Fn(&TextStyle) -> T,
    ) -> PropertyValue<T> {
        common_value(self.clips().filter_map(|clip| {
            let style = clip
                .text_presentation()?
                .style_at(clip.local_time(self.playhead()));
            Some(read(&style))
        }))
    }

    /// Вид единственного титра под именем `name`.
    pub(super) fn title_template(&self, name: String) -> Option<TextTemplate> {
        let clip = self.single_clip()?;
        let title = clip.text_presentation()?;
        let local = clip.local_time(self.playhead());
        Some(TextTemplate::of(name, title, clip.motions().kinds(), local))
    }

    /// Правка для показа под мышью.
    pub(super) fn title_preview(
        &self,
        edit: impl Fn(&TextPresentation) -> TextEdit,
    ) -> LivePreview {
        let edits = self
            .clips()
            .filter_map(|clip| Some((clip.id(), edit(clip.text_presentation()?))));
        LivePreview::Titles(edits.collect())
    }

    /// Одна правка на каждый титр. `None` — титр уже такой.
    pub(super) fn edit_titles(
        &self,
        edit: impl Fn(&TextPresentation) -> Option<TextEdit>,
    ) -> Option<EditorCommand> {
        let parts = self.clips().filter_map(|clip| {
            Some(EditorCommand::EditClipText {
                clip: clip.id(),
                edit: edit(clip.text_presentation()?)?,
            })
        });
        pack_commands(parts.collect())
    }

    /// Ставит ручку каждому титру: анимированной — ключом на курсоре.
    pub(super) fn set_title_knob(
        &self,
        parameter: TextParameter,
        value: f32,
    ) -> Option<EditorCommand> {
        let wanted = [(parameter, value)];
        let parts = self
            .clips()
            .flat_map(|clip| commands_for_text(clip, self.moment(), &wanted));
        pack_commands(parts.collect())
    }
}
