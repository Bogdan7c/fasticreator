//! Окно, которое закрывает не человек, а система: погасили компьютер, закрыли терминал, пропал экран, на котором оно стояло.
//!
//! Спрашивать здесь некого, поэтому решают сами: подтверждённая работа ложится в свой файл, а нельзя туда — копией в личную папку.
//! Бережёт её отдельный поток, раньше всего остального: главный в этот миг может ждать видеокарту или кадр, которого свёрнутому
//! окну никто не закажет. А вот проститься по-хорошему — дописать голос, настройки, отпустить помощников — может только главный.
use super::{EditorApp, close::CloseState};
use crate::{
    ending::{Aside, AtTheEnd, DISK_ANSWERS_WITHIN, Kept, LOOKS_EVERY, LastSave, Stop, say},
    export::ExportDesk,
    session::project::ProjectHome,
};
use kernel::Host;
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
const ENDS_WITHIN: Duration = Duration::from_secs(8);

/// Сколько из этого времени у помощника экспорта, чтобы убрать недописанное. Зависшего останавливают силой.
const HELPER_LEAVES_WITHIN: Duration = Duration::from_secs(3);

/// То, без чего работу не сберечь. Общее у главного потока и у того, который слышит систему.
#[derive(Clone)]
pub(super) struct LastWork {
    save: Arc<Mutex<Save>>,
    home: ProjectHome,
    exports: ExportDesk,
    /// Просят второй раз: дальше никого не ждут.
    is_hurried: Arc<AtomicBool>,
}

struct Save {
    last: LastSave,
    /// Копия, о которой тому, кто читает терминал, уже сказали.
    told: Option<PathBuf>,
}

impl LastWork {
    pub(super) fn of(host: Host, home: ProjectHome, exports: ExportDesk) -> Self {
        let last = LastSave::new(host, home.clone(), AtTheEnd::AskAutosaving);
        Self {
            save: Arc::new(Mutex::new(Save { last, told: None })),
            home,
            exports,
            is_hurried: Arc::default(),
        }
    }

    pub(super) fn keep_copies_in(&self, aside: Aside) {
        self.save().last.keep_copies_in(Some(aside));
    }

    fn save(&self) -> MutexGuard<'_, Save> {
        // Упавший поток мог не дописать копию, но её тогда и не запомнил.
        self.save.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Бережёт то, чего ещё не сберегли. `false` — работа пропала: класть её некуда.
    fn keep(&self) -> bool {
        let is_hurried = || self.is_hurried.load(Ordering::Acquire);
        let mut save = self.save();
        match save.last.keep(DISK_ANSWERS_WITHIN, &is_hurried) {
            Ok(Kept::InFile) => {}
            Ok(Kept::Aside { copy, .. }) if save.told.as_ref() == Some(&copy) => {}
            Ok(Kept::Aside { copy, why }) => {
                say(format_args!(
                    "The project is kept in {}: {why}",
                    copy.display()
                ));
                save.told = Some(copy);
            }
            Err(error) => {
                say(format_args!("The project is lost: {error:#}"));
                return false;
            }
        }
        true
    }

    /// Останавливает экспорты и ждёт, пока помощник уйдёт.
    fn stop_exports(&self) {
        self.exports.queue().stop_all(HELPER_LEAVES_WITHIN);
        // Очередь двигают и дальше: зависшего помощника останавливает она.
        let until = Instant::now() + HELPER_LEAVES_WITHIN + Duration::from_millis(500);
        while Instant::now() < until && !self.is_hurried.load(Ordering::Acquire) {
            let mut queue = self.exports.queue();
            queue.advance();
            if !queue.has_work() {
                return;
            }
            drop(queue);
            std::thread::sleep(LOOKS_EVERY);
        }
    }

    /// Ждёт просьбы системы и ведёт программу до конца.
    fn listen(&self, stop: &Stop, ask_the_window: impl Fn()) {
        stop.wait();
        let until = Instant::now() + ENDS_WITHIN;
        self.keep();
        ask_the_window();
        // Простится окно само — программа кончится вместе с ним, и сюда уже никто не вернётся.
        while Instant::now() < until && !stop.is_asked_again() {
            std::thread::sleep(LOOKS_EVERY);
        }
        self.is_hurried.store(true, Ordering::Release);
        let is_kept = self.keep();
        // Помощник остановится сам, когда вместе с нами закроется его канал. Зависшего добить некому, кроме нас.
        self.exports.queue().stop_all(Duration::ZERO);
        self.exports.queue().advance();
        self.home.let_go();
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

    /// Заканчивает без вопросов и без кадров. Зовут и тогда, когда окно пропало само: соединение с экраном или видеокарта. После
    /// обычного закрытия делать здесь нечего.
    pub(crate) fn end_by_system(&mut self) {
        if self.close == CloseState::Complete {
            return;
        }
        // Дальше ждут микрофона и чужих программ, а времени может и не хватить.
        self.last_work.keep();
        self.keep_voice_take_now();
        self.errands.give_up();
        self.engine_ports.pause();
        self.door.close();
        self.follow_others();
        // Дубль голоса и правка чужой программы вышли уже после первой записи.
        self.last_work.keep();
        self.shut_down();
        self.last_work.stop_exports();
    }
}
