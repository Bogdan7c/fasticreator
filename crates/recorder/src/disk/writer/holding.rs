//! Что в папке держит человек. Закрепления лежат рядом с журналом ([`pins`]), и перед удалением файла смотрят, не о закреплённом ли он.
use super::{Trouble, Writer, not_opened};
use crate::{
    disk::{
        Marks,
        files::{Span, run_and_number, span_of},
        pins::{self, DiskPin},
    },
    entry::Period,
    fragments::Hold,
    storage::StoredFile,
};
use std::{
    io::{self, ErrorKind, Write as _},
    time::Instant,
};

/// Насколько крепко держат файл.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Grip {
    Free,
    /// Держит фрагмент, который завёл сам рекордер: уступит, если иначе места нет.
    Loose,
    /// Держит человек.
    Firm,
}

impl Writer {
    /// Убирает закрепления прошлых запусков, чьих файлов в папке уже нет: держать там нечего. Смотрят на имена, а не на прочитанное: файл
    /// мог не открыться и на время.
    pub(super) fn remove_idle_pins(&mut self) {
        let files = self.storage.as_mut().map(|own| own.storage.files());
        let Some(Ok(files)) = files else {
            return;
        };
        let runs: Vec<&str> = files
            .iter()
            .filter_map(|file| run_and_number(&file.name).map(|(run, _)| run))
            .collect();
        let has_files = |pin: &DiskPin| runs.contains(&pin.run());
        let idle = self.pins.iter().filter(|pin| !has_files(pin));
        let idle: Vec<String> = idle.map(|pin| pin.name.clone()).collect();
        self.forget(&idle);
    }

    /// Снимает закрепления с этими именами: файлы журнала, которые они держали, становятся обычными. Само закрепление стирают, только если
    /// оно и сейчас наше.
    pub(super) fn forget(&mut self, names: &[String]) {
        for name in names {
            let place = self.pins.iter().position(|pin| pin.name == *name);
            let (Some(place), Some(claimed)) = (place, &mut self.storage) else {
                continue;
            };
            let removed = match pins::is_ours(&mut *claimed.storage, name) {
                Ok(true) => claimed.storage.remove(name),
                Ok(false) => Ok(()),
                Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
                Err(error) => Err(error),
            };
            if removed.is_ok() {
                self.stuck.remove(name);
                self.pins.remove(place);
            } else {
                self.stuck.insert(name.clone());
            }
        }
    }

    /// Приводит свои закрепления на диске к тем, что держит человек. Просьба исполнена, только когда отметка лежит рядом с записью. До того
    /// она ждёт: к ней возвращаются с каждой главой, даже не поместившейся, и по часам, если глав нет. Отказ в ответе говорит, что папку не
    /// открыть.
    ///
    /// Место под отметку не ищут и в квоту её не считают: она в сотню раз меньше одной главы, а при полной квоте, где всё держит человек,
    /// места и не нашлось бы. Не записалась — запись идёт дальше, а момент назван среди ждущих ([`Marks`]).
    pub(super) fn settle_pins(&mut self) -> Result<(), Trouble> {
        self.marks = Marks::default();
        self.pins_retry_at = None;
        let run = self.run.name.clone();
        let kept = self.run.holds.kept();
        if let Err(trouble) = self.reach_own_files() {
            self.marks.waiting = kept.iter().map(|hold| hold.id).collect();
            self.return_to_pins();
            return Err(trouble);
        }
        if self.storage.is_none() {
            // Ни одного файла этот запуск не завёл: на диске нет ничего, и пропавшее остаётся пропавшим.
            let missed = kept
                .iter()
                .filter(|hold| self.run.missed.overlaps(hold.period));
            self.marks.missed = missed.map(|hold| hold.id).collect();
            return Ok(());
        }
        let own = self.pins.iter().filter(|pin| pin.run() == &*run);
        let released = own.filter(|pin| !kept.iter().any(|hold| pin.is_of(&run, hold.id)));
        let released: Vec<String> = released.map(|pin| pin.name.clone()).collect();
        self.forget(&released);
        let mut has_failed = false;
        for hold in kept {
            if self.pins.iter().any(|pin| pin.is_of(&run, hold.id)) {
                self.marks.set.push(hold.id);
                continue;
            }
            if !self.may_tell_of(hold.period) {
                // Глава об этом времени либо ещё придёт, либо не поместилась, и тогда отмечать на диске нечего.
                if self.run.missed.overlaps(hold.period) {
                    self.marks.missed.push(hold.id);
                }
                continue;
            }
            // Носитель, отказавший одной отметке, откажет и следующей: попробуют в другой раз.
            if !has_failed {
                match self.mark(&hold) {
                    Ok(()) => {
                        self.marks.set.push(hold.id);
                        continue;
                    }
                    // Только вид: текст ошибки называет полный путь.
                    Err(error) => self.mark_failure = Some(error.kind().to_string()),
                }
                has_failed = true;
                self.return_to_pins();
            }
            self.marks.waiting.push(hold.id);
        }
        Ok(())
    }

    /// Есть ли сбережённое, о котором ещё ждут главу: дойдёт ли оно до диска, пока неизвестно.
    pub(super) fn awaits_news_of_kept(&self) -> bool {
        let kept = self.run.holds.kept();
        kept.iter().any(|hold| !self.marks.know(hold.id))
    }

    fn return_to_pins(&mut self) {
        self.pins_retry_at = Some(Instant::now() + self.settings.retry_after);
    }

    /// Открывает папку, если этот запуск в ней уже писал: сделать это мог прежний приёмник, а нынешнему глав ещё не приносили. Папку, где
    /// своих файлов нет, не занимают: отмечать в ней нечего.
    fn reach_own_files(&mut self) -> Result<(), Trouble> {
        if self.storage.is_some() || !self.run.has_files() {
            return Ok(());
        }
        let files = self.run.storages.folder(&self.folder)?.files()?;
        let is_own = |file: &StoredFile| {
            run_and_number(&file.name).is_some_and(|(run, _)| *run == *self.run.name)
        };
        if files.iter().any(is_own) {
            self.open_storage()?;
        }
        Ok(())
    }

    /// Кладёт рядом с журналом отметку об этом моменте.
    fn mark(&mut self, hold: &Hold) -> io::Result<()> {
        let (name, content) = pins::written(&self.run.name, self.run.opening, hold)?;
        let claimed = self.storage.as_mut().ok_or_else(not_opened)?;
        let mut sink = claimed.storage.create(&name)?;
        let written = sink.write_all(&content).and_then(|()| sink.settle());
        if let Err(error) = written {
            drop(sink);
            // Оборванное закрепление держало бы весь запуск. Не убралось — так и будет: это лучше потери.
            let _ = claimed.storage.remove(&name);
            return Err(error);
        }
        self.pins.push(DiskPin::just_written(name, &content));
        Ok(())
    }

    /// Может ли в папке лежать что-то этого запуска об этом времени. Сообщение о том, что оно потеряно, не в счёт. Непрочитанному файлу верят
    /// на слово, пока ничего не потеряно; потеряно — спрашивают сами файлы, и начинают с нового: закрепляют обычно недавнее.
    fn may_tell_of(&mut self, period: Period) -> bool {
        let current = self.current.as_ref();
        if current.is_some_and(|current| current.telling.recalls(period)) {
            return true;
        }
        let is_in_doubt = self.run.missed.overlaps(period);
        let run = self.run.name.clone();
        let own = (0..self.kept.len()).rev();
        let own: Vec<usize> = own
            .filter(|index| self.kept[*index].run() == Some(&*run))
            .collect();
        own.into_iter().any(|index| {
            if is_in_doubt {
                self.read_span(index);
            }
            match &self.kept[index].span {
                Span::Told(telling) => telling.recalls(period),
                Span::Unread | Span::Unreadable => true,
            }
        })
    }

    /// Узнаёт из самого файла, о каком он времени, если ещё не знает.
    fn read_span(&mut self, index: usize) {
        if self.kept[index].span == Span::Unread
            && let Some(claimed) = &mut self.storage
        {
            self.kept[index].span = span_of(&mut *claimed.storage, &self.kept[index].name);
        }
    }

    /// Держит ли файл кто-нибудь. Время каждого запуска своё, поэтому свои закрепления судят только о файлах этого запуска.
    pub(super) fn grip(&mut self, index: usize) -> Grip {
        let file = &self.kept[index];
        let Some(run) = file.run().map(str::to_owned) else {
            return Grip::Free;
        };
        let is_own = *run == *self.run.name;
        let is_pinned = self.pins.iter().any(|pin| *pin.run() == *run);
        if !is_pinned && (!is_own || self.run.holds.is_empty()) {
            return Grip::Free;
        }
        self.read_span(index);
        let grip_of = |period: Period| {
            let holds = &self.run.holds;
            let mut pins = self.pins.iter().filter(|pin| *pin.run() == *run);
            if is_own && holds.keeps(period) || !is_own && pins.any(|pin| pin.holds(period)) {
                Grip::Firm
            } else if is_own && holds.covers(period) {
                Grip::Loose
            } else {
                Grip::Free
            }
        };
        match &self.kept[index].span {
            // И сообщение о потере в сбережённом времени — часть рассказа о нём.
            Span::Told(telling) => telling.periods().map(grip_of).max().unwrap_or(Grip::Free),
            // О каком он времени, не узнать: значит, он может быть и о закреплённом.
            Span::Unread | Span::Unreadable => grip_of(Period::ALWAYS),
        }
    }
}
