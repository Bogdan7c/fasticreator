//! Жесты: по одному на автора. Чужого предпросмотра никто не видит, а чужая правка пересчитывает жест целиком.
use super::EditorController;
use crate::{
    editor::{
        author::{Author, Signature},
        command::EditorCommand,
        error::CommandError,
        gesture::{GestureError, GestureOutcome, GestureStamp, OpenGesture, StampError},
        outcome::{CommandOutcome, Snapshots},
        rebase::Hand,
    },
    model::project::Place,
};

impl EditorController {
    /// Открывает жест в месте `place`: дальше документ меняется живым предпросмотром, а история ждёт подтверждения.
    pub fn begin_gesture(&mut self, place: Place) -> Result<(), GestureError> {
        self.begin_gesture_by(Author::OWNER, place).map(|_| ())
    }

    /// То же для другого клиента. Отдаёт метку: по ней он подтвердит то, что видел.
    pub fn begin_gesture_by(
        &mut self,
        author: Author,
        place: Place,
    ) -> Result<GestureStamp, GestureError> {
        // Второй жест той же руки перепутал бы записи истории.
        if self.gestures.contains_key(&author) {
            return Err(GestureError::AlreadyOpen);
        }
        self.meet(author);
        self.gestures_begun += 1;
        // Начало жеста само по себе документ не меняет.
        let confirmed = (&self.confirmed, self.revision);
        let gesture = OpenGesture::begin(place, confirmed, self.gestures_begun);
        let stamp = gesture.stamp();
        self.gestures.insert(author, gesture);
        Ok(stamp)
    }

    /// Показывает жест: документ на момент нажатия плюс эта команда.
    ///
    /// Прошлый кадр того же жеста забывается целиком. Вне жеста это обычная команда.
    pub fn preview(
        &mut self,
        place: Place,
        command: EditorCommand,
    ) -> Result<CommandOutcome, CommandError> {
        let gesture = self.gestures.get(&Author::OWNER);
        if !gesture.is_some_and(|open| open.place() == place) {
            return self.apply(place, command);
        }
        self.preview_by(Author::OWNER, command)
    }

    /// Новый кадр своего жеста. Без жеста — отказ: чужому клиенту нажатие и правка — разные просьбы.
    pub fn preview_by(
        &mut self,
        author: Author,
        command: EditorCommand,
    ) -> Result<CommandOutcome, CommandError> {
        let gesture = self.gestures.get_mut(&author);
        let gesture = gesture.ok_or(CommandError::NoGesture)?;
        let place = gesture.place();
        let before = gesture.shown().clone();
        let knowledge = &self.knowledge;
        let change = gesture.preview(command, Hand { place, knowledge })?;
        let after = gesture.shown().clone();
        let snapshots = Snapshots { before, after };
        Ok(CommandOutcome::new(self.revision, place, change, snapshots))
    }

    /// Под рукой некуда встать: монтаж показан таким, каким был до жеста.
    pub fn preview_nothing(&mut self) {
        self.preview_nothing_by(Author::OWNER);
    }

    pub fn preview_nothing_by(&mut self, author: Author) {
        if let Some(gesture) = self.gestures.get_mut(&author) {
            gesture.preview_nothing();
        }
    }

    // Подтверждаем жест: весь предпросмотр становится одной записью истории.
    pub fn commit_gesture(&mut self) -> GestureOutcome {
        self.commit_gesture_by(&Signature::OWNER)
    }

    /// Подтверждает жест, каким его видели с меткой `stamp`. Чужая правка его с тех пор пересчитала — подтверждать нечего:
    /// клиент сперва посмотрит на новый кадр.
    pub fn commit_previewed(
        &mut self,
        signature: &Signature,
        stamp: GestureStamp,
    ) -> Result<GestureOutcome, StampError> {
        let open = self.gestures.get(&signature.author).map(OpenGesture::stamp);
        match open {
            None => Err(StampError::Closed),
            Some(open) if open.gesture != stamp.gesture => Err(StampError::Closed),
            Some(open) if open != stamp => Err(StampError::Recounted(open)),
            Some(_) => Ok(self.commit_gesture_by(signature)),
        }
    }

    fn commit_gesture_by(&mut self, signature: &Signature) -> GestureOutcome {
        let author = signature.author;
        loop {
            let Some(draft) = self.gesture_draft(author) else {
                // Подтверждать нечего: сигнал пришёл от устаревшего кадра.
                return GestureOutcome::AlreadyClosed;
            };
            match draft.finish() {
                Ok(finished) => {
                    // Отказ бывает один: номера уборки заняла соседняя правка.
                    if let Ok(outcome) = self.release_gesture(finished, signature) {
                        self.finish_chores();
                        return GestureOutcome::Committed(outcome);
                    }
                }
                Err(outcome) => {
                    self.cancel_gesture_by(author);
                    drop(self.take_leftovers());
                    return outcome;
                }
            }
        }
    }

    // Отменяем жест: его снимок выбрасывается, подтверждённый документ лежал рядом нетронутым.
    pub fn cancel_gesture(&mut self) -> GestureOutcome {
        let outcome = self.cancel_gesture_by(Author::OWNER);
        drop(self.take_leftovers());
        outcome
    }

    pub fn cancel_gesture_by(&mut self, author: Author) -> GestureOutcome {
        // Забираем жест у контроллера: дальше он закрыт.
        let Some(gesture) = self.gestures.remove(&author) else {
            // Отменять нечего: сигнал пришёл от устаревшего кадра.
            return GestureOutcome::AlreadyClosed;
        };
        let has_moved = gesture.has_moved();
        self.forget_gesture(author, gesture);
        // Отменённый жест не оставил записи: история осталась прежней.
        if has_moved {
            GestureOutcome::Cancelled
        } else {
            GestureOutcome::NothingChanged
        }
    }

    /// Жест кончился ничем. Номера, которые он держал, возвращаются только у окна: другой клиент мог успеть назвать созданное
    /// жестом в команде, которая ещё идёт, и под этим номером она застала бы чужой объект.
    fn forget_gesture(&mut self, author: Author, gesture: OpenGesture) {
        if author == Author::OWNER {
            self.confirmed.give_back_numbers(gesture.held_numbers());
        }
        self.leave(gesture);
    }

    // Открыт ли жест прямо сейчас.
    pub fn gesture_active(&self) -> bool {
        // Интерфейс по этому признаку гасит кнопки истории и следит за отпусканием мыши.
        self.gestures.contains_key(&Author::OWNER)
    }

    /// Почему жест этого автора снят, хотя рука его ещё держит. `None` — он на месте или его нет вовсе.
    pub fn lost_gesture(&self, author: Author) -> Option<&CommandError> {
        self.gestures.get(&author)?.lost()
    }

    /// Метка открытого жеста этого автора: какой жест и какой его кадр сейчас виден.
    pub fn gesture_stamp(&self, author: Author) -> Option<GestureStamp> {
        self.gestures.get(&author).map(OpenGesture::stamp)
    }
}
