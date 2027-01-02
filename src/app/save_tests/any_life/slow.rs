//! Медленное: правка, которая вышла, пока файл пишут, и папка, которая при запуске ответила не сразу.
use super::*;
use crate::session::project::Work as KeptWork;
use protocol::FileState;

/// Запись началась и стоит, а человек правит дальше, и срок страховочной копии выходит. Дописали — копия того, чего в файле нет, остаётся.
pub(super) fn edits_while_saving(life: &mut Life) {
    let is_busy = life.disk.now().is_held || life.copies.is_held() || life.app.save.is_writing();
    if is_busy || life.app.save.question().is_some() || life.app.save.stuck().is_some() {
        return;
    }
    // Отменённая метка свой номер уже потратила, и след от неё в проекте остаётся. А отменённый размер кадра возвращает всё ровно как было.
    match life.dice.roll(2) {
        0 => acts::person_edits(life),
        _ => acts::person_resizes(life),
    }
    life.disk.becomes(|now| now.is_held = true);
    match life.dice.roll(2) {
        0 => acts::person_saves(life),
        _ => acts::person_saves_as(life),
    }
    // Место человек называет в диалоге, и начинается запись не сразу.
    let until = Instant::now() + HELD_AT_MOST;
    while life.app.controller.host().file_state() != FileState::Saving {
        assert!(Instant::now() < until, "запись так и не началась");
        life.app.pump_save();
        std::thread::sleep(Duration::from_micros(200));
    }
    for _ in 0..=life.dice.roll(2) {
        match life.dice.roll(3) {
            0 => acts::person_edits(life),
            _ => acts::person_undoes(life),
        }
    }
    life.follow_consents();
    life.app.controller.look();
    life.ledger.is_set_aside(&life.open);
    // То же делает и писарь, пока ждёт свою руку.
    let (host, home) = (
        life.app.controller.host().clone(),
        life.app.controller.home().clone(),
    );
    let is_needed = home.has_work(&host);
    let work = Arc::new(KeptWork::of(&host, &home));
    let kept = is_needed.then(|| home.keep_safe(&work, &|| HELD_AT_MOST));
    life.disk.becomes(|now| now.is_held = false);
    life.settle();
    if matches!(kept, Some(Ok(_))) {
        life.told.push("  копия легла раньше файла".to_owned());
        life.ledger.owes_anew(life.line, &life.open);
        let own = life.app.controller.home().path();
        if own.and_then(|own| life.work_at(&own)).as_ref() == Some(&life.open) {
            // Человек отменил и вернул: в файле лежит то же самое, но место у копии новее. Судят по местам, и о ней вправе спросить лишний раз.
            life.ledger.may_be_asked_again(life.line);
        }
    }
    if matches!(kept, Some(Err(_))) {
        // Надёжного места не нашлось, а в ненадёжное она лечь могла: найдут её — спросят, не найдут — об этом сказано.
        life.ledger.may_be_asked_about(&life.open);
    }
    life.follow_the_file();
    if life.dice.roll(2) == 0 {
        life.told.push("  и редактор убили".to_owned());
        life.ledger.is_given_up(&life.open);
        life.begins_again();
    }
}

impl Life {
    /// Запуск, при котором личная папка просыпается не сразу. Дождались и её — первой предлагают всё равно последнюю работу.
    pub(super) fn launches_beside_a_sleeping_folder(&mut self) {
        self.told.push("  личная папка ещё спит".to_owned());
        self.copies.sleeps(true);
        let hurried = self
            .places
            .clone()
            .waits_for_places(Duration::from_millis(5));
        self.app = window(
            &self.folder,
            (&self.copies, &hurried),
            (&self.disk, recent(self.remembers_recent)),
            &self.hand,
        );
        self.copies.sleeps(false);
        let until = Instant::now() + HELD_AT_MOST;
        while self.app.left_over.is_searching() {
            assert!(Instant::now() < until, "папка так и не ответила");
            self.app.follow_left_over();
            std::thread::sleep(Duration::from_micros(200));
        }
    }
}
