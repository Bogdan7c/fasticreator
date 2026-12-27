//! Исправление распознанной речи: в памяти проекта и в субтитрах, уже сделанных из неё.
use super::{Clip, ClipContent, ClipOpError, EditOutcome, GapPolicy, LinkPolicy, Project};
use crate::model::{
    ids::{ClipId, MediaId},
    knowledge::Knowledge,
    speech_fixes::{SpeechFix, SpeechFixes},
    text::TextEdit,
    time::{Time, TimeRange},
};
use std::ops::Range;

impl Project {
    pub const fn speech_fixes(&self) -> &SpeechFixes {
        &self.speech_fixes
    }

    /// Запоминает, что на самом деле сказано в этом месте файла. `heard` — где это звучит в
    /// открытом монтаже: там исправляются и субтитры из речи.
    pub(crate) fn fix_speech(
        &mut self,
        media: MediaId,
        fix: SpeechFix,
        heard: TimeRange,
        knowledge: &Knowledge,
    ) -> Result<EditOutcome, ClipOpError> {
        if self.speech_fixes.of(media).contains(&fix) {
            return Ok(EditOutcome::Unchanged);
        }
        self.fix_captions(&fix, heard, knowledge)?;
        self.remember_speech_fix(media, fix)?;
        Ok(EditOutcome::Changed)
    }

    /// Записывает исправление, не трогая субтитров: так его возвращает файл проекта.
    pub(super) fn remember_speech_fix(
        &mut self,
        media: MediaId,
        fix: SpeechFix,
    ) -> Result<(), ClipOpError> {
        if self.media_source(media).is_none() {
            return Err(ClipOpError::MediaSourceNotFound);
        }
        self.speech_fixes.put(media, fix);
        Ok(())
    }

    fn fix_captions(
        &mut self,
        fix: &SpeechFix,
        heard: TimeRange,
        knowledge: &Knowledge,
    ) -> Result<(), ClipOpError> {
        let captions = self.captions().filter_map(|caption| {
            // Запертые субтитры остаются как есть: исправить текст речи это не мешает.
            self.editable_track_of(caption.id()).ok()?;
            let place = caption.spoken_text(heard)?;
            Some((caption.id(), caption.start(), place))
        });
        let mut captions: Vec<(ClipId, Time, Range<usize>)> = captions.collect();
        captions.sort_by_key(|(_, start, _)| *start);
        let texts = shared_between(fix, heard, &captions);
        for ((caption, _, range), text) in captions.into_iter().zip(texts) {
            if text.is_empty()
                && self
                    .clip(caption)
                    .is_some_and(|clip| clip.shows_only(&range))
            {
                // Исправленное короче прежнего, и этому субтитру слов не досталось.
                self.delete_clips(
                    &[caption],
                    GapPolicy::Keep,
                    LinkPolicy::IgnoreLinks,
                    knowledge,
                )?;
                continue;
            }
            self.edit_clip_text(caption, TextEdit::Replace { range, with: text }, knowledge)?;
        }
        Ok(())
    }
}

/// Делит исправленные слова между субтитрами, в которых звучали прежние.
fn shared_between(
    fix: &SpeechFix,
    heard: TimeRange,
    captions: &[(ClipId, Time, Range<usize>)],
) -> Vec<String> {
    let mut texts = vec![String::new(); captions.len()];
    let said = (fix.end().ticks() - fix.start().ticks()) as f64;
    let shown = (heard.end().ticks() - heard.start().ticks()) as f64;
    for (word, start, end) in fix.words() {
        let middle = start.ticks().midpoint(end.ticks()) - fix.start().ticks();
        let middle = heard.start().ticks() + (middle as f64 / said * shown) as i64;
        let begun = captions.partition_point(|(_, start, _)| start.ticks() <= middle);
        let Some(text) = texts.get_mut(begun.saturating_sub(1)) else {
            break;
        };
        if !text.is_empty() {
            text.push(' ');
        }
        text.push_str(&fix.text()[word]);
    }
    texts
}

impl Clip {
    /// Байты слов субтитра, которые звучат в отрезке `heard`.
    fn spoken_text(&self, heard: TimeRange) -> Option<Range<usize>> {
        let words = self.text_presentation()?.words().as_slice();
        let local = |at: Time| at.ticks() - self.start().ticks();
        let heard = local(heard.start())..local(heard.end());
        let mut inside = words
            .iter()
            .filter(|word| heard.contains(&word.start.ticks().midpoint(word.end.ticks())));
        let first = inside.next()?;
        let last = inside.next_back().unwrap_or(first);
        Some(first.text.start..last.text.end)
    }

    fn shows_only(&self, range: &Range<usize>) -> bool {
        match self.content() {
            ClipContent::Text { text } => text.trim().len() <= range.len(),
            _ => false,
        }
    }
}

#[cfg(test)]
#[path = "speech_fix_tests.rs"]
mod tests;
