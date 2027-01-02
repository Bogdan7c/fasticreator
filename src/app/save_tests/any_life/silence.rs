//! Диск под файлом проекта замолкает навсегда. Сохранить ещё раз, сохранить в другое место и закрыть окно можно и так, а проснувшаяся запись ничего не портит.
use super::*;
use crate::{app::close::Closing, ui::confirm::HomelessAnswer};

/// Столько ждут замолчавшую запись: настоящего срока здесь ждать некогда.
const SILENCE_IS_OVER_IN: Duration = Duration::from_millis(30);

pub(super) fn disk_goes_silent(life: &mut Life) {
    let disk = life.disk.now();
    let is_busy =
        disk.is_held || disk.is_broken || life.copies.is_held() || life.app.save.is_waiting();
    let is_asked = life.app.save.question().is_some() || life.app.save.stuck().is_some();
    if is_busy || is_asked || life.app.save.location().is_none() {
        return;
    }
    acts::person_edits(life);
    life.app
        .controller
        .home()
        .waits_for_writes(SILENCE_IS_OVER_IN);
    life.disk.becomes(|now| {
        now.hangs_next = 1;
        now.lets_go = false;
    });
    // Пока диск молчит, работу берегут копией, даже если срок её ещё не вышел.
    life.ledger.is_set_aside(&life.open);
    acts::person_saves(life);
    if !life.waits_until_hung() {
        // До диска не дошло: файл занят или изменён снаружи.
        life.disk.becomes(|now| now.hangs_next = 0);
        life.app.controller.home().waits_for_writes(HELD_AT_MOST);
        return;
    }
    if life.dice.roll(2) == 0 {
        acts::person_edits(life);
        life.ledger.is_set_aside(&life.open);
    }
    let is_closed = match life.dice.roll(3) {
        0 => {
            life.told.push("  сохраняет ещё раз".to_owned());
            acts::person_saves(life);
            false
        }
        1 => {
            life.told.push("  сохраняет в другое место".to_owned());
            acts::person_saves_as(life);
            false
        }
        _ => {
            life.told.push("  закрывает окно".to_owned());
            life.closes_over_the_silence()
        }
    };
    if is_closed {
        life.disk.becomes(|now| now.lets_go = true);
        life.begins_again();
        return;
    }
    life.settle();
    // Копию редактор положил сам, и узнать о ней надо раньше, чем решать, что стало с файлом.
    let disk = life.found();
    life.ledger.sees_copies(life.line, &disk);
    life.follow_the_file();
    life.follow_the_copy();
    life.wakes_the_disk();
    life.app.controller.home().waits_for_writes(HELD_AT_MOST);
}

impl Life {
    /// Пока диск молчал, редактор сам положил копию. Лежит в ней открытая работа — предложить обязаны её, а нашлось ей место ненадёжное — об этом сказано.
    fn follow_the_copy(&mut self) {
        let home = self.app.controller.home();
        let is_homeless = home.is_homeless(self.app.controller.host());
        let disk = self.found();
        let is_there = disk
            .iter()
            .any(|found| found.is_copy && found.work == self.open);
        if self.needs_no_copies() || !is_there {
            return;
        }
        match is_homeless {
            true => self.ledger.may_be_asked_about(&self.open),
            false => self.ledger.owes(self.line, &self.open),
        }
    }

    /// Дошла ли запись до диска, который её не отпустит.
    fn waits_until_hung(&mut self) -> bool {
        let until = Instant::now() + HELD_AT_MOST;
        while self.disk.now().hanging == 0 {
            self.app.pump_save();
            if !self.app.save.is_waiting() && self.disk.now().hanging == 0 {
                return false;
            }
            assert!(Instant::now() < until, "запись так и не началась");
            std::thread::sleep(Duration::from_micros(200));
        }
        true
    }

    /// Просит закрыть окно и отвечает на то, что спросят. Ответ — закрылось ли оно.
    fn closes_over_the_silence(&mut self) -> bool {
        let until = Instant::now() + HELD_AT_MOST;
        let mut closing = self.app.close_is_asked();
        while closing == Closing::Underway {
            assert!(Instant::now() < until, "окно держит мёртвый диск");
            std::thread::sleep(Duration::from_micros(200));
            closing = self.app.follow_closing();
        }
        if self.app.homeless.is_none() {
            // Спросили о правках: на это отвечают другие действия.
            return false;
        }
        // Человек знает, что диск молчит и где лежит копия, и уходит. Копию ему потом предложат.
        self.closes_without_a_place();
        self.app.answer_homeless(HomelessAnswer::CloseAnyway);
        if !self.app.follow_close_approval(&self.context) {
            return false;
        }
        self.told.push("  окно закрылось".to_owned());
        self.has_closed();
        true
    }

    /// Окно закрывают, хотя надёжного места работе не нашлось. Копии нет вовсе — это отказ от работы, и сказано так и на кнопке. А есть — о ней спросят.
    pub(super) fn closes_without_a_place(&mut self) {
        let held = self.app.homeless.as_ref();
        if held.is_some_and(|held| held.copy().is_none()) {
            self.refused.insert(self.open.clone());
            self.ledger.is_given_up(&self.open);
        }
    }

    /// Диск наконец ответил. Всё, что лежало на нём, лежит, как лежало: от той записи давно отступились.
    fn wakes_the_disk(&mut self) {
        let before = FILES.map(|name| FilePrint::on_disk(&self.folder.file(name)).ok().flatten());
        self.disk.becomes(|now| now.lets_go = true);
        let until = Instant::now() + HELD_AT_MOST;
        while self.disk.now().hanging > 0 {
            assert!(Instant::now() < until, "запись не кончилась");
            std::thread::sleep(Duration::from_micros(200));
        }
        let after = FILES.map(|name| FilePrint::on_disk(&self.folder.file(name)).ok().flatten());
        let is_waited_for = self.app.save.is_waiting();
        if before != after && !is_waited_for {
            self.fails("проснувшаяся запись изменила файл", &self.found());
        }
    }
}
