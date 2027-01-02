//! Видно ли на экране то, что выбрали последним.
//!
//! Отвечает тот, кто рисует: показал выбранное — отметил его ([`UiState::see`]). Правил «при какой вкладке что видно» здесь нет, и отстать
//! от окна они не могут. Прокрутка вещи не прячет: отмечают место, где она стоит, а не её точки на экране.
use super::{
    UiState,
    last_choice::{ChoiceTurn, LastChoice},
};

/// Что нарисовано выбранным: в этом кадре и в прошлом. Клавиши читают раньше, чем рисуют, и судят они по прошлому.
#[derive(Debug, Clone, Default)]
pub struct InSight {
    /// Что показано и на каком ходу выбора: нарисованное до нового выбора его не показывает.
    now: Vec<(LastChoice, ChoiceTurn)>,
    before: Vec<(LastChoice, ChoiceTurn)>,
    /// Ход выбора к началу этого кадра и прошлого. Выбранное позже показать ещё не успели.
    turn_now: ChoiceTurn,
    turn_before: ChoiceTurn,
}

impl UiState {
    /// Начался новый кадр.
    pub fn begin_frame(&mut self) {
        self.drawn_program = None;
        self.drawn_notice = None;
        let turn = self.choice_turn();
        let seen = &mut self.in_sight;
        seen.before = std::mem::take(&mut seen.now);
        seen.turn_before = std::mem::replace(&mut seen.turn_now, turn);
    }

    /// Вещь нарисована, и видно, что выбрана она.
    pub fn see(&mut self, chosen: LastChoice) {
        let turn = self.choice_turn();
        self.in_sight.now.push((chosen, turn));
    }

    /// Нарисованы дорожки и линейка со всем, что на них выделено.
    pub fn see_tracks(&mut self) {
        let transition = self.selection().transition().map(LastChoice::Transition);
        let marker = self.marker.selected().map(LastChoice::Marker);
        let seen = [
            Some(LastChoice::Clips),
            Some(LastChoice::Range),
            transition,
            marker,
        ];
        let turn = self.choice_turn();
        let seen = seen.into_iter().flatten().map(|chosen| (chosen, turn));
        self.in_sight.now.extend(seen);
    }

    /// Нарисовано ли выбранным именно то, что выбрали последним: в этом кадре или в прошлом. Только так Delete и Cut узнают, что стирают
    /// видимое. Тот же вид выбранного с прошлого хода не в счёт: таймлайн стоял на экране и до того, как выбрали другие клипы. Свежесть выбора этого не доказывает: выбрать всё можно и при спрятанном таймлайне. Ждать, пока нарисуют, им не
    /// приходится: кадр между выбором и стирающей клавишей даёт очередь нажатий (`app::keys_in_turn`).
    pub fn is_choice_shown(&self) -> bool {
        let seen = &self.in_sight;
        let chosen = (self.last_choice(), self.choice_turn());
        seen.now.contains(&chosen) || seen.before.contains(&chosen)
    }

    /// Видно ли выбранное последним для клавиш, которые ничего не стирают. Только что выбранное считается видимым: их очередь не
    /// задерживает, а нарисуют выбранное в следующем кадре.
    pub fn is_choice_in_sight(&self) -> bool {
        self.choice_turn() != self.in_sight.turn_before || self.is_choice_shown()
    }

    /// Кадр нарисован, а того, что выбрали ещё до него, на экране нет.
    pub fn has_choice_left_sight(&self) -> bool {
        let last = self.last_choice();
        let mut shown = self.in_sight.now.iter();
        self.choice_turn() == self.in_sight.turn_now && !shown.any(|(chosen, _)| *chosen == last)
    }

    /// Ход выбора к началу кадра: что выбрали позже, то выбрали нажатиями этого кадра.
    pub const fn turn_at_frame_start(&self) -> ChoiceTurn {
        self.in_sight.turn_now
    }
}
