//! Субтитры из речи: как длинный текст делится на подписи и когда каждая видна.
//!
//! | Модуль | За что отвечает |
//! | --- | --- |
//! | `cut` | Где кончается одна подпись и начинается другая, перенос строк |
//! | `timing` | Когда подпись появляется и уходит |
//! | `srt` | Запись субтитров в файл SRT |
//!
//! Здесь только расчёт: ни документа, ни экрана модуль не знает.
mod cut;
mod srt;
mod timing;

pub use srt::srt_text;

use crate::model::{
    project::{Caption, CaptionDress},
    settings::{FrameRate, FrameSize},
    text::{SubtitleOrigin, TextLayer, TextPresentation, ready_templates},
    time::Time,
};
use crate::state::transcript::TranscriptLine;

/// Сколько текста показывать за раз.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptionLength {
    /// Фразами до двух строк: для обычного видео.
    Phrases,
    /// По нескольку крупных слов с выделением звучащего: для вертикального видео.
    FewWords,
}

/// Во сколько раз буквы меньше короткой стороны кадра, если показывать по нескольку слов.
const FEW_WORDS_SHARE: u32 = 11;
/// Больше букв в строке глаз не охватывает одним взглядом.
const LONGEST_LINE: f32 = 42.0;
const LONGEST_FEW_WORDS: f32 = 20.0;
/// Ширина строчной буквы относительно кегля: средняя у встроенного шрифта с запасом на широкие
/// буквы.
const LETTER_WIDTH: f32 = 0.58;
/// Доля ширины кадра, которую занимает полоса титра.
const LINE_SHARE: f32 = 0.9;

/// Пределы одной подписи.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Limits {
    /// Ширина строки в буквах.
    line: usize,
    lines: usize,
    words: usize,
    longest: Time,
}

impl CaptionLength {
    pub const ALL: [Self; 2] = [Self::Phrases, Self::FewWords];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Phrases => "Full phrases",
            Self::FewWords => "A few words",
        }
    }

    pub const fn about(self) -> &'static str {
        match self {
            Self::Phrases => "Up to two lines at the bottom",
            Self::FewWords => "Large, with the spoken word highlighted",
        }
    }

    /// Что обычно подходит такому кадру.
    pub const fn usual_for(frame: FrameSize) -> Self {
        if frame.height() > frame.width() {
            Self::FewWords
        } else {
            Self::Phrases
        }
    }

    /// Вид, с которым такие субтитры появляются впервые.
    pub fn fresh_dress(self, frame: FrameSize) -> CaptionDress {
        let mut text = TextPresentation::subtitle(SubtitleOrigin::Automatic).fitted_to(frame);
        let style = text.style().clone();
        let mut style = match self {
            Self::Phrases => style,
            Self::FewWords => {
                let spoken = ready_templates()
                    .into_iter()
                    .find(|template| template.style.look.is_on(TextLayer::Spoken));
                let mut spoken = spoken.map_or(style, |template| template.style);
                let side = frame.width().min(frame.height());
                spoken.format.size = (side / FEW_WORDS_SHARE) as f32;
                spoken
            }
        };
        // На светлой картинке белые буквы без края пропадают.
        style.look.switch(TextLayer::Outline, true);
        text = TextPresentation::new(text.kind(), style);
        CaptionDress {
            text,
            motions: Vec::new(),
            place: crate::model::clip_style::ClipStyle::default(),
        }
    }

    fn limits(self, dress: &CaptionDress, frame: FrameSize) -> Limits {
        let letter = (dress.text.style().format.size * LETTER_WIDTH).max(1.0);
        let fits = frame.width() as f32 * LINE_SHARE / letter;
        match self {
            Self::Phrases => Limits {
                line: fits.min(LONGEST_LINE) as usize,
                lines: 2,
                words: usize::MAX,
                longest: Time::from_ticks(6 * crate::model::time::TICKS_PER_SECOND),
            },
            Self::FewWords => Limits {
                line: fits.min(LONGEST_FEW_WORDS) as usize,
                lines: 1,
                words: 3,
                longest: Time::from_ticks(3 * crate::model::time::TICKS_PER_SECOND),
            },
        }
    }
}

/// Монтаж, для которого делаются субтитры.
#[derive(Debug, Clone, Copy)]
pub struct CaptionStage {
    pub frame: FrameSize,
    pub rate: FrameRate,
    /// Дольше монтажа последняя подпись не висит.
    pub end: Time,
}

/// Делит речь на подписи. Буквы считаются по размеру из `dress`: крупным нужно больше места.
pub fn captions(
    lines: &[TranscriptLine],
    length: CaptionLength,
    dress: &CaptionDress,
    stage: &CaptionStage,
) -> Vec<Caption> {
    // Вырезанные слова зритель не услышит, значит и читать их незачем.
    let heard: Vec<_> = lines.iter().filter_map(TranscriptLine::heard).collect();
    let limits = length.limits(dress, stage.frame);
    timing::timed(cut::cut(&heard, &limits), stage)
}

#[cfg(test)]
mod tests;
