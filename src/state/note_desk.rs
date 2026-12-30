//! Стол нот: что выбрано в сетке под таймлайном, что держит рука и докуда сетка прокручена.
use crate::{
    model::{
        ids::{ClipId, NoteId},
        pattern::Note,
        time::Time,
    },
    workspace::NotesView,
};

/// Что рука делает с нотами.
#[derive(Debug, Clone, PartialEq)]
pub enum NoteHand {
    /// Ставит новую: начало уже есть, а длину ведёт рука.
    Drawing { note: Note, round: i64 },
    /// Двигает выбранные. Запомнены они такими, какими были при нажатии.
    Moving {
        round: i64,
        grabbed: NoteId,
        held: Vec<(NoteId, Note)>,
        pressed_at: Time,
        pressed_pitch: i32,
    },
    /// Тянет за правый край выбранных.
    Stretching {
        round: i64,
        grabbed: NoteId,
        held: Vec<(NoteId, Note)>,
        pressed_at: Time,
    },
}

#[derive(Debug, Clone, Default)]
pub struct NoteDesk {
    pub choices: NotesView,
    /// Нижняя видимая нота. `None` — ту, с которой удобно начать, выберет сама сетка.
    pub lowest: Option<f32>,
    /// Сколько строк колесо уже накрутило, но ещё не хватает на целую.
    pub rolled: f32,
    /// Клип, чьи ноты показаны. У другого — своё место прокрутки и свой выбор.
    clip: Option<ClipId>,
    /// Нарисована ли сама сетка: свёрнутая и та, которой не хватило высоты, — нет. Решает тот, кто рисует.
    pub is_drawn: bool,
    selected: Vec<NoteId>,
    /// Выбранное только что поставили щелчком, а сам человек ничего не выбирал.
    is_placed: bool,
    pub hand: Option<NoteHand>,
    /// Угол рамки, которой выбирают ноты. Документ она не трогает.
    pub framed_from: Option<egui::Pos2>,
    /// Клип, дорожку которого пора показать: сетка только что раскрылась и могла её закрыть.
    unseen: Option<ClipId>,
}

impl NoteDesk {
    /// Показывает ноты этого клипа.
    pub fn show(&mut self, clip: ClipId) {
        if self.clip != Some(clip) {
            *self = Self {
                choices: self.choices,
                clip: Some(clip),
                unseen: Some(clip),
                ..Self::default()
            };
        }
    }

    /// Просьба показать дорожку клипа. Отдаётся один раз: дальше человек прокручивает сам.
    pub fn take_unseen(&mut self) -> Option<ClipId> {
        self.unseen.take()
    }

    /// Сетки на экране больше нет: инструмент не выбран, открыли другой монтаж или проект. Выбранное в ней кончается вместе с ней, а
    /// как её показывать, решил человек.
    pub fn close(&mut self) {
        *self = Self {
            choices: self.choices,
            ..Self::default()
        };
    }

    pub fn selected(&self) -> &[NoteId] {
        &self.selected
    }

    pub fn is_selected(&self, note: NoteId) -> bool {
        self.selected.contains(&note)
    }

    pub(super) fn select(&mut self, notes: Vec<NoteId>) {
        self.selected = notes;
        self.is_placed = false;
    }

    pub(super) fn select_placed(&mut self, notes: Vec<NoteId>) {
        self.selected = notes;
        self.is_placed = true;
    }

    /// Ставит ли щелчок по пустому месту ноту. Выбор, который сделал человек, щелчок мимо сперва снимает.
    pub fn places_by_click(&self) -> bool {
        self.selected.is_empty() || self.is_placed
    }

    pub(super) fn toggle_selected(&mut self, note: NoteId) {
        self.is_placed = false;
        match self.selected.iter().position(|one| *one == note) {
            Some(index) => {
                self.selected.remove(index);
            }
            None => self.selected.push(note),
        }
    }

    /// Забывает ноты, которых больше нет: их убрали отменой или другой рукой.
    pub fn keep_known(&mut self, is_known: impl Fn(NoteId) -> bool) {
        self.selected.retain(|note| is_known(*note));
    }

    pub(super) fn clear_selection(&mut self) {
        self.selected.clear();
    }
}
