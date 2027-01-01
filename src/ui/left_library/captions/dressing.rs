//! Как выглядит текст фразы: звучащее слово, выделенные, вырезанные и паузы между ними.
//!
//! Паузы стоят прямо в тексте, поэтому нарисованная строка длиннее самой фразы. Перевод между
//! ними живёт здесь же.
use super::lines::TEXT_SIZE;
use crate::widgets::deed::LeadsTo as _;
use crate::{
    model::time::Time,
    spoken::{
        TranscriptLine, WordKey,
        gaps::{CutGap, GapKind, SpeechGap},
    },
    state::{speech_selection::SelectedWords, transcript::GapsView},
    theme::AppTheme,
    ui::left_library::{GapsAction, LibraryAction, TranscriptAction},
};
use egui::{
    Color32, FontId, Galley, Pos2, Rect, Sense, Stroke, Ui, WidgetInfo, WidgetType,
    text::{CCursor, LayoutJob, TextFormat},
};
use std::{collections::HashMap, ops::Range};

/// Что особенного в строке прямо сейчас.
pub(super) struct LineLook<'a> {
    /// Курсор, если фраза сейчас звучит.
    pub(super) moment: Option<Time>,
    pub(super) selected: Option<&'a SelectedWords<'a>>,
    pub(super) chips: &'a Chips,
}

/// Отметка в тексте: пауза, запинка или то, что от них уже вырезано.
#[derive(Clone, Copy)]
enum Chip {
    Open { gap: SpeechGap, is_skipped: bool },
    Cut(CutGap),
}

impl Chip {
    /// Неразрывные пробелы держат отметку на одной строке.
    fn text(&self) -> String {
        let seconds = |length: Time| format!("{:.1}\u{a0}s", length.as_secs_f64());
        match self {
            Self::Open { gap, .. } => match gap.kind {
                GapKind::Pause => format!("\u{a0}{}\u{a0}", seconds(gap.length)),
                GapKind::Hum => format!("\u{a0}uh\u{a0}{}\u{a0}", seconds(gap.length)),
            },
            Self::Cut(gap) => format!("\u{a0}{}\u{a0}", seconds(gap.length())),
        }
    }

    fn name(&self) -> String {
        let (what, length) = match self {
            Self::Open { gap, .. } if gap.kind == GapKind::Hum => ("Hesitation", gap.length),
            Self::Open { gap, .. } => ("Pause", gap.length),
            Self::Cut(gap) => ("Removed", gap.length()),
        };
        format!("{what} {:.1} s", length.as_secs_f64())
    }

    /// Чем отметка отличается от других на экране.
    fn id(&self) -> egui::Id {
        match self {
            Self::Open { gap, .. } => egui::Id::new((gap.key, gap.after)),
            Self::Cut(gap) => egui::Id::new(gap.place.before),
        }
    }

    const fn hint(&self) -> &'static str {
        match self {
            Self::Open { is_skipped, .. } if *is_skipped => "Stays as it is. Click to shorten.",
            Self::Open { .. } => "Will be shortened. Click to keep it as it is.",
            Self::Cut(_) => "Cut out earlier. Click to put it back.",
        }
    }

    const fn press(&self) -> GapsAction {
        match self {
            Self::Open { gap, .. } => GapsAction::Toggle(gap.key),
            Self::Cut(gap) => GapsAction::Return(*gap),
        }
    }
}

/// Отметки по словам, после которых они стоят.
#[derive(Default)]
pub(super) struct Chips(HashMap<WordKey, Vec<Chip>>);

impl Chips {
    pub(super) fn of(gaps: &GapsView) -> Self {
        let mut chips = HashMap::<_, Vec<_>>::new();
        for gap in &gaps.found.cut {
            chips.entry(gap.after).or_default().push(Chip::Cut(*gap));
        }
        for gap in &gaps.found.open {
            let is_skipped = gaps.skipped.contains(&gap.key);
            let chip = Chip::Open {
                gap: *gap,
                is_skipped,
            };
            chips.entry(gap.after).or_default().push(chip);
        }
        Self(chips)
    }

    fn after(&self, word: WordKey) -> &[Chip] {
        self.0.get(&word).map_or(&[], Vec::as_slice)
    }
}

/// Отметка, вставленная в текст.
struct Insert {
    chip: Chip,
    /// Байт фразы, перед которым она стоит.
    at: usize,
    /// Буквы нарисованной строки вместе с пробелом перед отметкой.
    letters: Range<usize>,
}

/// Нарисованная строка: текст фразы и отметки в нём.
pub(super) struct Dressed {
    line: String,
    inserts: Vec<Insert>,
}

impl Dressed {
    /// Строка и её раскраска.
    pub(super) fn of(
        index: usize,
        line: &TranscriptLine,
        look: &LineLook<'_>,
        theme: &AppTheme,
    ) -> (Self, LayoutJob) {
        let ink = if line.is_doubtful {
            theme.text_secondary
        } else {
            theme.text_primary
        };
        let spoken = look.moment.and_then(|at| line.word_at(at));
        let is_selected = |word: usize| {
            let mut selected = look.selected.into_iter();
            selected.any(|words| words.contains(index, word))
        };
        let backing = |is_on: bool| {
            if is_on {
                theme.accent_soft
            } else {
                Color32::TRANSPARENT
            }
        };
        let mut job = LayoutJob::default();
        let mut inserts = Vec::new();
        let mut reached = 0;
        for (place, word) in line.words.iter().enumerate() {
            // Подложка не рвётся на пробелах между выделенными словами.
            let is_joined = place > 0 && is_selected(place - 1) && is_selected(place);
            let space = line.text.get(reached..word.text.start);
            append(&mut job, space, ink, backing(is_joined), Struck::No);
            let color = if word.cut.is_some() {
                // На подложке самый бледный цвет уже не прочесть.
                if is_selected(place) {
                    theme.text_secondary
                } else {
                    theme.text_disabled
                }
            } else if spoken.as_ref() == Some(&word.text) {
                theme.accent
            } else {
                ink
            };
            let struck = Struck::when(word.cut.is_some());
            let text = line.text.get(word.text.clone());
            append(&mut job, text, color, backing(is_selected(place)), struck);
            reached = word.text.end;
            for chip in look.chips.after(WordKey::of(word)) {
                let start = job.text.chars().count();
                append(&mut job, Some(" "), ink, Color32::TRANSPARENT, Struck::No);
                let (color, background, struck) = match chip {
                    Chip::Open {
                        is_skipped: false, ..
                    } => (theme.accent, theme.accent_soft, Struck::No),
                    Chip::Open { .. } => (theme.text_secondary, theme.surface_hover, Struck::No),
                    Chip::Cut(_) => (theme.text_disabled, Color32::TRANSPARENT, Struck::Yes),
                };
                append(&mut job, Some(&chip.text()), color, background, struck);
                inserts.push(Insert {
                    chip: *chip,
                    at: reached,
                    letters: start..job.text.chars().count(),
                });
            }
        }
        let rest = line.text.get(reached..);
        append(&mut job, rest, ink, Color32::TRANSPARENT, Struck::No);
        let line = line.text.clone();
        (Self { line, inserts }, job)
    }

    /// Сколько букв нарисовано перед байтом `byte` фразы.
    pub(super) fn letters_before(&self, byte: usize) -> usize {
        let own = self.line.char_indices();
        let own = own.take_while(|(at, _)| *at < byte).count();
        let inserted = self.inserts.iter().filter(|insert| insert.at <= byte);
        own + inserted.map(|insert| insert.letters.len()).sum::<usize>()
    }

    /// Байт фразы, которому отвечает нарисованная буква. Отметка отвечает слову перед ней.
    pub(super) fn byte_of_line(&self, letter: usize) -> usize {
        let mut inserted = 0;
        for insert in &self.inserts {
            if letter < insert.letters.start {
                break;
            }
            if letter < insert.letters.end {
                return insert.at.saturating_sub(1);
            }
            inserted += insert.letters.len();
        }
        let mut letters = self.line.char_indices();
        letters
            .nth(letter - inserted)
            .map_or(self.line.len(), |(byte, _)| byte)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Struck {
    Yes,
    No,
}

impl Struck {
    const fn when(is_cut: bool) -> Self {
        if is_cut { Self::Yes } else { Self::No }
    }
}

fn append(
    job: &mut LayoutJob,
    part: Option<&str>,
    color: Color32,
    background: Color32,
    struck: Struck,
) {
    let Some(part) = part.filter(|part| !part.is_empty()) else {
        return;
    };
    let mut format = TextFormat::simple(FontId::proportional(TEXT_SIZE), color);
    format.background = background;
    if struck == Struck::Yes {
        format.strikethrough = Stroke::new(1.0, color);
    }
    job.append(part, 0.0, format);
}

/// Нажатия на отметки. Они лежат поверх строки, поэтому щелчок по ним до неё не доходит.
pub(super) fn press_chips(
    ui: &Ui,
    dressed: &Dressed,
    text: &Galley,
    text_at: Pos2,
    actions: &mut Vec<LibraryAction>,
) {
    for insert in &dressed.inserts {
        // Первая буква — обычный пробел перед отметкой: на нём строка может переноситься.
        let edge = |letter: usize| text.pos_from_cursor(CCursor::new(letter));
        let start = edge(insert.letters.start + 2);
        let end = edge(insert.letters.end - 1);
        let place = Rect::from_min_max(start.min, end.max).translate(text_at.to_vec2());
        let id = ui.id().with(("speech gap", insert.chip.id()));
        let response = ui.interact(place, id, Sense::click());
        response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, insert.chip.name()));
        let press = insert.chip.press();
        let response = response.leads_to(press.leads_to());
        if response.on_hover_text(insert.chip.hint()).clicked() {
            let press = TranscriptAction::Gaps(insert.chip.press());
            actions.push(LibraryAction::Transcript(press));
        }
    }
}
