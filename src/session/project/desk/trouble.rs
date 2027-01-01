//! В свой файл не записать: его изменила другая программа, или проект открыт ещё где-то. Чужая работа цела, своя в памяти, и что с
//! ними делать, решает человек.
use super::{
    FileChoice, PendingIntent, Person, ProjectDesk, SaveEvent, parting::Waiting, writing::Purpose,
};
use crate::{
    project_file::FileTrouble,
    saving::SaveReason,
    session::project::{ChosenFile, NotKept, PutAside, Spot, Wanted},
};
use std::path::PathBuf;

/// Вопрос о файле, в который не записать.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Stuck {
    trouble: FileTrouble,
    /// Место, куда не записать: ответ относится к нему и ни к какому другому.
    spot: Spot,
    /// Где проект жил, когда спросили. Переехал — до этого места ему дела больше нет.
    lived_at: Option<PathBuf>,
    /// Чего человек хотел, когда выяснилось, что записать нельзя: закрыть окно, открыть другой проект.
    pub(super) intent: Option<PendingIntent>,
    urgency: Urgency,
}

/// Можно ли с вопросом подождать.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Urgency {
    /// Человек сам просил записать и ждёт ответа.
    Now,
    /// Не вышло автосохранение: пусть сначала отпустит мышь и допечатает.
    WhenHandsAreFree,
}

impl ProjectDesk {
    /// Что спросить у человека. `None` — всё в порядке.
    pub fn stuck(&self) -> Option<(FileTrouble, Urgency)> {
        self.stuck
            .as_ref()
            .map(|stuck| (stuck.trouble, stuck.urgency))
    }

    /// Ждёт ли вопрос ответа прямо сейчас.
    pub fn asks_now(&self) -> bool {
        self.stuck
            .as_ref()
            .is_some_and(|stuck| stuck.urgency == Urgency::Now)
    }

    /// Отложенный вопрос показали: человек теперь занят им.
    pub fn is_asked(&mut self) {
        if let Some(stuck) = &mut self.stuck {
            stuck.urgency = Urgency::Now;
        }
    }

    /// Беда с файлом, в котором проект жил, когда на него смотрели.
    pub(super) fn is_stuck(&mut self, spot: Spot, trouble: FileTrouble, reason: SaveReason) {
        if self.home.path().as_deref() == Some(spot.path()) {
            self.is_stuck_at(spot, trouble, reason);
        }
    }

    pub(super) fn is_stuck_at(&mut self, spot: Spot, trouble: FileTrouble, reason: SaveReason) {
        let intent = self.after_write.take().map(|waiting| waiting.intent);
        // Вопрос уже задан, и отвечает человек на то, что видел: согласие заменить одну чужую запись другой не касается.
        let seen = self.stuck.as_ref().map(|stuck| stuck.trouble);
        let trouble = seen.filter(|seen| seen.is_like(trouble)).unwrap_or(trouble);
        let urgency = match reason {
            SaveReason::Autosave if intent.is_none() => Urgency::WhenHandsAreFree,
            _ => Urgency::Now,
        };
        self.stuck = Some(Stuck {
            trouble,
            spot,
            lived_at: self.home.path(),
            intent,
            urgency,
        });
    }

    /// Пока вопрос висел, беда прошла: другое окно закрыли, чужую запись отменили, а сам проект записали в другое место. Спрашивать больше не о чем.
    pub(super) fn follow_stuck(&mut self, person: &mut dyn Person, events: &mut Vec<SaveEvent>) {
        let home = &self.home;
        let is_over = |stuck: &mut Stuck| {
            let lives_at = home.path();
            let has_moved = lives_at != stuck.lived_at;
            let is_well = || home.trouble().is_none();
            has_moved || lives_at.as_deref() == Some(stuck.spot.path()) && is_well()
        };
        let settled = self.stuck.take_if(is_over);
        if let Some(intent) = settled.and_then(|stuck| stuck.intent) {
            self.request(intent, person, events);
        }
    }

    pub fn answer_trouble(
        &mut self,
        choice: FileChoice,
        person: &mut dyn Person,
        events: &mut Vec<SaveEvent>,
    ) {
        // Проект мог переехать и после того, как вопрос нарисовали: нажатие по прежнему вопросу не значит ничего.
        self.follow_stuck(person, events);
        let Some(stuck) = self.stuck.take() else {
            return;
        };
        // Проект записали — и то, чего человек хотел, делают дальше.
        let waiting = stuck.intent.map(Waiting::writing);
        match choice {
            // Ничего не меняется: работа в памяти и помечена несохранённой.
            FileChoice::Later => {}
            FileChoice::SaveAs => {
                self.after_write = waiting;
                self.ask_where_to_save(person, events);
            }
            FileChoice::Replace => {
                self.after_write = waiting;
                if let FileTrouble::ChangedOutside { found: seen } = stuck.trouble {
                    let chosen = ChosenFile::agreed(stuck.spot, seen);
                    self.write_to_chosen(chosen, person, events);
                } else if !self.start_write(person, events, Purpose::User) {
                    self.return_to_question();
                }
            }
            FileChoice::OpenTheirs if self.home.has_work(&self.host) => {
                // Своя версия тоже чьи-то часы работы: сначала её кладут копией в сторону.
                self.to_take = Some(stuck.spot.path().to_owned());
                self.scribe.put_aside();
            }
            FileChoice::OpenTheirs => {
                self.parted_at = Some(person.known_work());
                let theirs = Wanted::from(stuck.spot.path().to_owned());
                self.read(theirs, person, events);
            }
        }
    }

    /// Человек щёлкнул по состоянию файла в шапке. Беды уже нет — исчезнет и надпись, а есть — спросят, что делать.
    pub fn ask_about_file(&self) {
        self.scribe.look_again();
    }

    /// Своя версия лежит в стороне, и теперь открывают ту, что в файле. Копии не вышло — всё остаётся как было.
    pub(super) fn follow_put_aside(
        &mut self,
        aside: Result<PutAside, NotKept>,
        events: &mut Vec<SaveEvent>,
    ) {
        let Some(path) = self.to_take.take() else {
            // Пока копию клали, человек захотел другого. Проект тот же — копия осталась при нём, и сказать о ней надо.
            let now = self.host.project_turn();
            let is_here = |aside: &PutAside| aside.parting().project == now;
            let copy = aside.ok().filter(is_here);
            let copy = copy.map(|aside| aside.copy().path().to_owned());
            events.extend(copy.map(|copy| SaveEvent::CopyStays { copy }));
            return;
        };
        match aside {
            Ok(aside) => {
                // Расстаются ровно с тем, что лежит в копии. Вышла за это время ещё одна правка — спросят о ней.
                self.parted_at = Some(aside.parting());
                self.read_having_kept(aside, Wanted::from(path), events);
            }
            Err(why) => events.push(SaveEvent::VersionNotKept { why }),
        }
    }
}
