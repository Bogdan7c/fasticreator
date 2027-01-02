//! Беды записи голоса, о которых человек обязан узнать: часть сказанного пропала, или дубль остался просто файлом.
//!
//! Сказать — ещё не всё, и собрать кадр — тоже. Свёрнутому окну кадров не дают, первый кадр собирают и в спрятанном, а строку сообщений занимает следующее сообщение. Поэтому слова лежат здесь, пока
//! не доказано, что кадр с ними побывал на экране ([`Sights`](super::Sights)). До тех пор они не гаснут, и само собой окно не закрывается: [`VoiceAtClosing`](super::close::VoiceAtClosing).
//!
//! Заканчивает программу система — рассказать уже некому. Сам дубль от этого не прячется: рядом с ним лежит отметка «ещё не в проекте», и предложит его следующий запуск.
use super::{EditorApp, SignNumber};
use crate::widgets::deadline::wake_after;
use crate::{
    terminal::say,
    ui::notices::{VoiceTrouble, voice_troubles},
};
use egui::Context;

#[derive(Debug, Default)]
pub(super) struct UnseenTrouble {
    told: Vec<VoiceTrouble>,
    /// Добавилась беда — слова уже другие, и показать их надо заново.
    sign: SignNumber,
    /// Стоят ли эти слова в строке кадра, который собирают.
    is_in_line: bool,
}

impl UnseenTrouble {
    /// Строка и подсказка. Всё сразу: две беды в одном кадре — это одно сообщение, а не второе поверх первого.
    fn words(&self) -> Option<(String, String)> {
        (!self.told.is_empty()).then(|| voice_troubles(&self.told))
    }
}

impl EditorApp {
    pub(super) fn tell_of_voice_trouble(&mut self, trouble: VoiceTrouble) {
        self.unseen_trouble.told.push(trouble);
        self.unseen_trouble.sign = self.unseen_trouble.sign.next();
        self.show_voice_trouble();
    }

    pub(super) fn has_unseen_voice_trouble(&self) -> bool {
        !self.unseen_trouble.told.is_empty()
    }

    /// Занимает строку сообщений, кто бы её ни занял с тех пор.
    pub(super) fn show_voice_trouble(&mut self) {
        let words = self.unseen_trouble.words();
        match words.filter(|(line, _)| !self.state.shows_notice(line)) {
            // Добавить к строке нечего.
            Some((line, hint)) if line == hint => self.state.notify(line),
            Some((line, hint)) => self.state.notify_with(line, hint),
            None => {}
        }
    }

    /// Строка о беде, которой человек ещё не видел.
    #[cfg(test)]
    pub(super) fn unseen_voice_words(&self) -> String {
        self.unseen_trouble.words().unwrap_or_default().0
    }

    /// Панели нарисованы. `painted` — сообщение, которое стояло в строке до них.
    pub(super) fn follow_voice_trouble(&mut self, painted: Option<&str>, context: &Context) {
        let Some((line, _)) = self.unseen_trouble.words() else {
            return;
        };
        let is_in_line = painted == Some(&*line) && self.state.shows_notice(&line);
        self.unseen_trouble.is_in_line = is_in_line;
        if !is_in_line {
            self.show_voice_trouble();
            context.request_repaint();
        }
    }

    /// Сообщение гаснет в срок. О пропавшем голосе — не раньше, чем его увидят: часы пойдут оттуда, а доказывает это следующий кадр.
    pub(super) fn fade_last_notice(&mut self, now: f64, context: &Context) {
        if self.has_unseen_voice_trouble() {
            if self.unseen_trouble_sign(context).is_some() {
                context.request_repaint();
            }
            return;
        }
        #[cfg(test)]
        if let Some(words) = &self.state.last_notice
            && self.stand_screen.fate == gpu::FrameFate::Completed
            && self.words_seen.last() != Some(words)
        {
            self.words_seen.push(words.clone());
        }
        if let Some(left) = self.state.fade_notice(now) {
            wake_after(context, left);
        }
    }

    /// Слова о беде, которых ещё не видели, если в собранном кадре они есть: строка на экране, и ничего на ней не лежит.
    pub(super) fn unseen_trouble_sign(&self, context: &Context) -> Option<SignNumber> {
        let own = &self.unseen_trouble;
        if own.told.is_empty() || !own.is_in_line || self.is_out_of_sight(context) {
            return None;
        }
        let strip = self.state.drawn_notice?;
        strip.is_uncovered(context).then_some(own.sign)
    }

    /// Кадр с этими словами побывал на экране.
    pub(super) fn trouble_is_seen(&mut self, sign: SignNumber) {
        if self.unseen_trouble.sign != sign {
            return;
        }
        #[cfg(test)]
        if let Some((line, hint)) = self.unseen_trouble.words() {
            self.words_seen.push(format!("{line}\n{hint}"));
        }
        self.unseen_trouble.told.clear();
    }

    /// Программы сейчас не станет, и кадра уже не будет. Остаются терминал и следующий запуск.
    pub(super) fn say_voice_trouble_in_terminal(&mut self) {
        for trouble in std::mem::take(&mut self.unseen_trouble.told) {
            say(format_args!("{}", trouble.whole));
        }
    }
}
