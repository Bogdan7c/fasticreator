//! Беды записи голоса, о которых человек обязан узнать: часть сказанного пропала, или дубль остался просто файлом.
//!
//! Сказать — ещё не всё. Свёрнутому окну кадров не дают, а строку сообщений занимает следующее сообщение. Поэтому слова лежат здесь, пока их не нарисовал кадр, и до тех пор окно само собой не
//! закрывается: [`VoiceAtClosing`](super::close::VoiceAtClosing). А если программу заканчивает система, рассказать уже некому: отложенный дубль снова становится незаконченным, и предложит его
//! следующий запуск.
use super::EditorApp;
use crate::terminal::say;
use egui::Context;
use media_engine::recording::{TakePart, leave_for_later};
use std::time::Instant;

#[derive(Debug, Default)]
pub(super) struct UnseenTrouble {
    words: Vec<String>,
    /// Готовые дубли, которые остались файлами.
    aside: Vec<TakePart>,
}

impl UnseenTrouble {
    /// Всё сразу: две беды в одном кадре — это одно сообщение, а не второе поверх первого.
    fn text(&self) -> Option<String> {
        (!self.words.is_empty()).then(|| self.words.join(" "))
    }
}

impl EditorApp {
    /// `aside` — дубли, о которых человек узнает только из этих слов.
    pub(super) fn tell_of_voice_trouble(&mut self, words: String, aside: &[TakePart]) {
        self.unseen_trouble.words.push(words);
        self.unseen_trouble.aside.extend_from_slice(aside);
        self.show_voice_trouble();
    }

    pub(super) fn has_unseen_voice_trouble(&self) -> bool {
        !self.unseen_trouble.words.is_empty()
    }

    /// Занимает строку сообщений, кто бы её ни занял с тех пор.
    pub(super) fn show_voice_trouble(&mut self) {
        let text = self.unseen_trouble.text();
        if let Some(text) = text.filter(|text| !self.state.shows_notice(text)) {
            self.state.notify(text);
        }
    }

    /// Панели нарисованы. `painted` — сообщение, которое стояло в строке до них: в этом кадре человек видит его.
    pub(super) fn follow_voice_trouble(&mut self, painted: Option<&str>, context: &Context) {
        let Some(text) = self.unseen_trouble.text() else {
            return;
        };
        if painted == Some(&*text) && self.state.shows_notice(&text) {
            self.unseen_trouble = UnseenTrouble::default();
        } else {
            self.show_voice_trouble();
            context.request_repaint();
        }
    }

    /// Программы сейчас не станет, и кадра уже не будет. Остаются терминал и следующий запуск.
    pub(super) fn leave_voice_trouble_for_later(&mut self, until: Instant) {
        let UnseenTrouble { words, aside } = std::mem::take(&mut self.unseen_trouble);
        words.iter().for_each(|words| say(format_args!("{words}")));
        if let Err(error) = leave_for_later(aside, until) {
            eprintln!("Дубль не предложат в следующий раз: {error}");
        }
    }
}
