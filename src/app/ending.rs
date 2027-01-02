//! Окно, которое закрывает не человек, а система: погасили компьютер, закрыли терминал, пропал экран, на котором оно стояло.
//!
//! Спрашивать здесь некого, поэтому решают сами: подтверждённая работа ложится в свой файл, а нельзя туда — копией в личную папку.
//! Бережёт её отдельный поток, раньше всего остального: главный в этот миг может ждать видеокарту или кадр, которого свёрнутому
//! окну никто не закажет. А вот проститься по-хорошему — дописать голос, настройки, отпустить помощников — может только главный.
//!
//! Зовут его сразу, а не после первой записи: файл проекта бывает и на зависшем диске, и ожидание съело бы время голоса.
//!
//! Одно исключение: диск полон, и работу не положить никуда или только туда, где её сотрёт перезагрузка. Тогда окно остаётся и
//! спрашивает, пока система не убьёт его сама.
use super::{EditorApp, close::CloseState};
use crate::ui::notices::{self, HoldsTheWindow};
use crate::{
    ending::{
        AtTheEnd, DISK_ANSWERS_WITHIN, HURRIED_PLACE_ANSWERS_WITHIN, Kept, LastSave, NotSafe, Stop,
    },
    export::ExportDesk,
    refusal_words::not_kept_text,
    session::project::{LOOKS_EVERY, PLACE_ANSWERS_WITHIN, ProjectHome},
    shelves::ShelvesHome,
    terminal::say,
    workspace::SettingsHome,
};
use kernel::{Host, NoEdits};
use std::{
    path::PathBuf,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

/// Сколько всего времени у окна на прощание. Не настройка: терпение здесь не у человека, а у системы. По умолчанию systemd ждёт
/// полторы минуты, но многие сборки, и CachyOS среди них, — десять секунд, а потом убивает. Оставшихся двух хватает, чтобы
/// сберечь работу, если главный поток так и не ответил.
pub(super) const ENDS_WITHIN: Duration = Duration::from_secs(8);

/// Сколько из этого времени остаётся тем, кто прощается после голоса: проекту, настройкам и помощникам.
const REST_AFTER_VOICE: Duration = Duration::from_secs(2);

/// Сколько из этого времени у помощника экспорта, чтобы убрать недописанное. Зависшего останавливают силой.
const HELPER_LEAVES_WITHIN: Duration = Duration::from_secs(3);

/// То, без чего работу не сберечь. Общее у главного потока и у того, который слышит систему.
#[derive(Clone)]
pub(super) struct LastWork {
    host: Host,
    save: Arc<Mutex<Save>>,
    home: ProjectHome,
    settings: SettingsHome,
    shelves: ShelvesHome,
    exports: ExportDesk,
    signs: Arc<Signs>,
}

struct Save {
    last: LastSave,
    /// Копия, о которой тому, кто читает терминал, уже сказали.
    told: Option<PathBuf>,
}

/// Что два потока говорят друг другу о прощании.
#[derive(Default)]
struct Signs {
    /// До какого мига система, скорее всего, подождёт. `None` — никто не торопит.
    until: Mutex<Option<Instant>>,
    /// Просят второй раз: дальше никого не ждут.
    is_asked_again: AtomicBool,
    /// Надёжного места работе не нашлось. Сама программа её не выбрасывает.
    is_homeless: AtomicBool,
    /// Человек решил остаться.
    person_stays: AtomicBool,
    /// Первую запись ведёт поток, который услышал систему. Второй раз стоять у того же файла окну незачем.
    is_saved_by_listener: AtomicBool,
}

impl Signs {
    fn begin(&self) {
        *self.until() = Some(Instant::now() + ENDS_WITHIN);
        self.person_stays.store(false, Ordering::Release);
    }

    fn until(&self) -> MutexGuard<'_, Option<Instant>> {
        self.until.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn is_out_of_time(&self) -> bool {
        self.until().is_some_and(|until| Instant::now() >= until)
    }

    fn is_hurried(&self) -> bool {
        self.is_asked_again.load(Ordering::Acquire) || self.is_out_of_time()
    }
}

/// Чем кончилось прощание.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[must_use = "работа могла остаться только в памяти"]
pub(crate) enum Farewell {
    /// Всё сбережено и остановлено: окну пора исчезнуть.
    Done,
    /// Надёжного места работе не нашлось, и окно спрашивает человека.
    PersonDecides,
}

impl LastWork {
    pub(super) fn of(
        host: Host,
        home: ProjectHome,
        (settings, shelves): (SettingsHome, ShelvesHome),
        exports: ExportDesk,
    ) -> Self {
        let last = LastSave::new(host.clone(), home.clone(), AtTheEnd::AskAutosaving);
        Self {
            host,
            save: Arc::new(Mutex::new(Save { last, told: None })),
            home,
            settings,
            shelves,
            exports,
            signs: Arc::default(),
        }
    }

    fn save(&self) -> MutexGuard<'_, Save> {
        // Упавший поток мог не дописать копию, но её тогда и не запомнил.
        self.save.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// С этого мига ни правок, ни настроек, ни вещей на полки от чужих программ не принимают. Зовут раньше последней записи: всё, на что им ответили
    /// «готово», в неё попадёт. Человек правит и дальше.
    pub(super) fn stop_accepting(&self) {
        self.host.refuse_edits(NoEdits::Ending);
        self.settings.stop_accepting();
        self.shelves.stop_accepting();
    }

    /// Окно остаётся.
    pub(super) fn accept_again(&self) {
        self.host.accept_edits(NoEdits::Ending);
        self.settings.accept_again();
        self.shelves.accept_again();
    }

    /// До какого мига ждать файл записи голоса. Срок общий со всем прощанием: система не ждёт микрофон отдельно. А не торопит никто — столько же, чтобы зависший диск не держал окна.
    pub(super) fn voice_is_kept_until(&self) -> Instant {
        let until = *self.signs.until();
        let until = until.unwrap_or_else(|| Instant::now() + ENDS_WITHIN);
        until.checked_sub(REST_AFTER_VOICE).unwrap_or(until)
    }

    /// Столько осталось у окна, как если бы его торопила система.
    #[cfg(test)]
    pub(super) fn ends_within(&self, left: Duration) {
        *self.signs.until() = Some(Instant::now() + left);
    }

    /// Бережёт то, чего ещё не сберегли. Ошибка — надёжного места нет.
    fn keep(&self) -> Result<(), NotSafe> {
        self.keep_while(&|| self.signs.is_hurried())
    }

    /// То же в первый раз. Если это уже делает другой поток, здесь не ждут.
    fn keep_first(&self) {
        if !self.signs.is_saved_by_listener.load(Ordering::Acquire) {
            let _ = self.keep();
        }
    }

    fn keep_while(&self, is_hurried: &dyn Fn() -> bool) -> Result<(), NotSafe> {
        let mut save = self.save();
        let kept = save.last.keep(DISK_ANSWERS_WITHIN, is_hurried);
        let is_homeless = kept.is_err();
        self.signs.is_homeless.store(is_homeless, Ordering::Release);
        match kept {
            Ok(Kept::InFile) => Ok(()),
            Ok(Kept::Aside { copy, .. }) if save.told.as_ref() == Some(&copy) => Ok(()),
            Ok(Kept::Aside { copy, why }) => {
                say(format_args!(
                    "The project is kept in {}: {why}",
                    copy.display()
                ));
                save.told = Some(copy);
                Ok(())
            }
            Err(why) => {
                match &why {
                    NotSafe::Nowhere(why) => say(format_args!(
                        "The project is not saved anywhere: {}",
                        not_kept_text(why)
                    )),
                    NotSafe::UntilRestart { copy, why } => say(format_args!(
                        "The project is kept only until the computer restarts, in {}: {}",
                        copy.display(),
                        not_kept_text(why)
                    )),
                    NotSafe::OnlyByHand { copy } => say(format_args!(
                        "The project is kept in {}, but no folder remembers it: open it from there",
                        copy.display()
                    )),
                }
                Err(why)
            }
        }
    }

    /// Человек остаётся со своей работой. Следующую просьбу системы слушают как первую.
    pub(super) fn person_stays(&self) {
        *self.signs.until() = None;
        self.signs.person_stays.store(true, Ordering::Release);
        self.signs
            .is_saved_by_listener
            .store(false, Ordering::Release);
        self.is_settled();
    }

    /// Судьбу работы человек решил сам: записал её или отказался от неё.
    pub(super) fn is_settled(&self) {
        self.signs.is_homeless.store(false, Ordering::Release);
        self.save().last.is_settled();
    }

    /// Останавливает экспорты и ждёт, пока помощник уйдёт.
    pub(super) fn stop_exports(&self) {
        self.exports.queue().stop_all(HELPER_LEAVES_WITHIN);
        // Очередь двигают и дальше: зависшего помощника останавливает она.
        let until = Instant::now() + HELPER_LEAVES_WITHIN + Duration::from_millis(500);
        while Instant::now() < until && !self.signs.is_hurried() {
            self.exports.advance();
            if !self.exports.queue().has_work() {
                return;
            }
            std::thread::sleep(LOOKS_EVERY);
        }
    }

    /// Ждёт просьбы системы и ведёт программу до конца.
    fn listen(&self, stop: &Stop, ask_the_window: impl Fn()) {
        let signs = &self.signs;
        let is_asked_again = || {
            if stop.is_asked_again() {
                signs.is_asked_again.store(true, Ordering::Release);
            }
            signs.is_asked_again.load(Ordering::Acquire)
        };
        loop {
            stop.wait();
            signs.begin();
            self.stop_accepting();
            signs.is_saved_by_listener.store(true, Ordering::Release);
            ask_the_window();
            // Не вышло — окно узнает об этом само и спросит человека.
            let _ = self.keep_while(&|| is_asked_again() || signs.is_out_of_time());
            // Простится окно само — программа кончится вместе с ним, и сюда уже никто не вернётся. А работу, которой не нашлось надёжного
            // места, не бросают: ждут, что решит человек, пока ждёт система.
            let is_homeless = || signs.is_homeless.load(Ordering::Acquire);
            let stays = || signs.person_stays.load(Ordering::Acquire);
            while !is_asked_again() && !stays() && (!signs.is_out_of_time() || is_homeless()) {
                std::thread::sleep(LOOKS_EVERY);
            }
            if is_asked_again() || !stays() {
                break;
            }
        }
        // Окно могло остаться и снова начать принимать.
        self.stop_accepting();
        let is_kept = self.keep().is_ok();
        self.settings.write_last(&|| signs.is_hurried());
        self.shelves.finish(&|| signs.is_hurried());
        // Помощник остановится сам, когда вместе с нами закроется его канал. Зависшего добить некому, кроме нас.
        self.exports.queue().stop_all(Duration::ZERO);
        self.exports.advance();
        self.home.let_go();
        self.home.finish_chores(match signs.is_hurried() {
            true => HURRIED_PLACE_ANSWERS_WITHIN,
            false => PLACE_ANSWERS_WITHIN,
        });
        std::process::exit(i32::from(!is_kept));
    }
}

impl EditorApp {
    /// Слушает систему с этого мига. `ask_the_window` просит главный поток позвать [`Self::end_by_system`]; кадра для этого ждать
    /// нельзя.
    pub(crate) fn end_with_the_system(
        &self,
        stop: Stop,
        ask_the_window: impl Fn() + Send + 'static,
    ) -> std::io::Result<()> {
        let last_work = self.last_work.clone();
        std::thread::Builder::new()
            .name("system-asks".to_owned())
            .spawn(move || last_work.listen(&stop, ask_the_window))?;
        Ok(())
    }

    /// Заканчивает без вопросов и без кадров. Спрашивает только тогда, когда надёжного места работе не нашлось: выбросить её за
    /// человека окно не вправе.
    pub(crate) fn end_by_system(&mut self) -> Farewell {
        if self.close == CloseState::Complete {
            return Farewell::Done;
        }
        self.voice_ends_with_the_system();
        // Дальше ждут микрофона и чужих программ, а времени может и не хватить. О неудаче скажет вторая попытка.
        self.last_work.keep_first();
        self.keep_voice_at_the_end();
        self.errands.give_up();
        self.engine_ports.pause();
        self.last_work.stop_accepting();
        self.door.close();
        self.follow_others();
        if self.door.is_unsaved() {
            say(format_args!("{}", notices::RIGHTS_CLOSE_QUESTION));
        }
        // Дубль голоса и правка чужой программы вышли уже после первой записи.
        if let Err(why) = self.last_work.keep() {
            // Окно остаётся, и дверь следующий кадр откроет снова.
            self.engine_ports.resume();
            self.last_work.accept_again();
            self.homeless = Some(HoldsTheWindow::NoPlace(why));
            self.homeless_asked_at = None;
            return Farewell::PersonDecides;
        }
        self.shut_down();
        Farewell::Done
    }

    /// Окна уже нет: пропало соединение с экраном или видеокарта. Спросить негде, и о работе, которой не нашлось места, расскажет
    /// следующий запуск. После обычного закрытия делать здесь нечего.
    pub(crate) fn end_without_a_window(&mut self) {
        if self.end_by_system() == Farewell::PersonDecides {
            self.shut_down();
        }
    }
}
