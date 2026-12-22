//! Набор титра: какие буквы выделены и какой титр печатают прямо в просмотре.
//!
//! Выделение одно на оба места набора — поле инспектора и просмотр, — поэтому шрифт и цвет
//! из инспектора достаются выделенным буквам, где бы их ни выделили.
use crate::model::{ids::ClipId, project::Clip, project::ClipContent, text::TextRange};
use lettering::LetterSelection;

/// Выделенные буквы одного титра: байты его строки.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextSelection {
    pub clip: ClipId,
    pub range: TextRange,
}

/// Титр, который печатают в просмотре.
#[derive(Debug, Clone, Copy)]
pub struct Writing {
    pub clip: ClipId,
    /// Курсор и выделенные буквы.
    pub selection: LetterSelection,
    /// Выделено ещё не принятое слово метода ввода: следующее событие заменит его.
    pub composing: bool,
    /// Когда курсор двигали: сразу после этого он не мигает. Секунды часов окна.
    pub touched: f64,
}

/// Кому достаётся правка вида субтитра, сделанного из речи.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum CaptionScope {
    /// Всем таким субтитрам: в одном видео они выглядят одинаково.
    #[default]
    All,
    /// Только выделенным.
    This,
}

#[derive(Debug, Clone, Default)]
pub struct TitleTool {
    caption_scope: CaptionScope,
    selection: Option<TextSelection>,
    writing: Option<Writing>,
    /// Набор только что закончили: история должна об этом узнать.
    finished: bool,
}

impl TitleTool {
    pub const fn caption_scope(&self) -> CaptionScope {
        self.caption_scope
    }

    pub const fn style_captions(&mut self, scope: CaptionScope) {
        self.caption_scope = scope;
    }

    /// Выделенные буквы этого клипа. `None` — выделения нет, текст под ним успел измениться или
    /// выделен он весь: тогда ручки инспектора относятся ко всему титру, как и без выделения.
    pub fn part_of(&self, clip: &Clip) -> Option<TextRange> {
        let selection = self
            .selection
            .as_ref()
            .filter(|selection| selection.clip == clip.id())?;
        let ClipContent::Text { text } = clip.content() else {
            return None;
        };
        let range = selection.range.clone();
        let is_part = !range.is_empty() && range != (0..text.len());
        (is_part && text.get(range.clone()).is_some()).then_some(range)
    }

    /// Выделяет буквы; пустой отрезок снимает выделение.
    pub fn select(&mut self, selection: TextSelection) {
        self.selection = Some(selection).filter(|selection| !selection.range.is_empty());
    }

    pub fn deselect(&mut self) {
        self.selection = None;
        if let Some(writing) = &mut self.writing {
            writing.selection = writing.selection.collapsed();
        }
    }

    pub const fn writing(&self) -> Option<&Writing> {
        self.writing.as_ref()
    }

    /// Что выделили в инспекторе, пока титр печатают в просмотре. `None` — ничего нового.
    pub fn selected_elsewhere(&self) -> Option<TextRange> {
        let typed = self.writing?.selection.range();
        match &self.selection {
            Some(selection) => (selection.range != typed).then(|| selection.range.clone()),
            // Выделение сняли: остаётся курсор на его конце.
            None => (!typed.is_empty()).then_some(typed.end..typed.end),
        }
    }

    /// Начинает или продолжает набор в просмотре. Выделенные буквы видит и инспектор.
    pub fn write(&mut self, writing: Writing) {
        self.select(TextSelection {
            clip: writing.clip,
            range: writing.selection.range(),
        });
        self.writing = Some(writing);
    }

    /// Заканчивает набор: всё напечатанное остаётся.
    pub fn finish_writing(&mut self) {
        if self.writing.take().is_some() {
            self.selection = None;
            self.finished = true;
        }
    }

    /// Закончился ли набор с прошлого вопроса.
    pub fn take_finished(&mut self) -> bool {
        std::mem::take(&mut self.finished)
    }

    /// Забывает титры, которых больше нет в выделении.
    pub fn keep_only(&mut self, clips: &[ClipId]) {
        let kept = |clip| clips == [clip];
        self.selection.take_if(|selection| !kept(selection.clip));
        if self.writing.is_some_and(|writing| !kept(writing.clip)) {
            self.finish_writing();
        }
    }
}
