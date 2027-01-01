//! Поиски предметов глазами окна: что обвели, как идёт поиск и что показать, когда предмет нашёлся.
//!
//! Ищет служба [`tracking.object.search`](crate::session::services::objects::search), а плохой кусок известного пути —
//! [`tracking.object.repair`](crate::session::services::objects::repair): о починке говорит [`tracking_repair`](super::tracking_repair), а ждут обеих здесь. До конца поиска документ ничего не знает, а путь, который растёт на глазах, окно
//! берёт из её памяти.
use super::{EditorApp, aim_desk::WAS_CUT};
use crate::{
    editor::DocumentChange,
    engine::object_tracking::Sought,
    model::{
        ids::{ClipId, ObjectId},
        media::{MediaContentKey, MediaSource},
        project::{
            DrawnBox, Follower, Place, Project, RepairSpot, TrackFor, TrackPlace, TrackRepair,
        },
        time::Time,
        tracking::{Corners, MotionPath, Outline, Pose, TrackedObject, WhenHidden},
    },
    session::{
        services::objects::{
            repair::{REPAIR, RepairInput},
            search::{self, Followed, SEARCH, SearchInput, Subject},
            track_again::{TRACK_AGAIN, TrackAgainInput},
            uncut::Uncut,
        },
        works::{PriorEdit, Ticket},
    },
    state::{
        client_view::Seat,
        last_choice::ChoiceTurn,
        track_tool::{Search, SearchStage},
    },
};
use kernel::{ProjectTurn, reasons};
use protocol::{JobId, JobState, Refusal, Value, VariantId};

const NO_PICTURE: &str = "There is no video under the box. Draw it on the picture.";
pub(super) const NO_FILE: &str = "The file of this clip is missing.";
const CHANGED_MEANWHILE: &str = "This part of the path has changed meanwhile, so it was left alone. Press Track again to look for it anew.";
const OTHER_VIDEO: &str = "The file holds another video now, so the tracking has stopped. Press Track here to look for the object in it, from the same box.";
const FOLLOWER_LEFT: &str = "The object is tracked, but there is nothing to attach to it anymore.";

/// Что ищут и ради чего.
#[derive(Debug, Clone)]
pub(super) struct Quest {
    pub(super) subject: TrackFor,
    /// Откуда смотрели, когда обвели предмет: привязка возможна только в этой ветке и этом монтаже, а место на кадре — в этом виде и формате.
    pub(super) seen_from: Seat,
    /// Момент монтажа, в который обвели предмет.
    pub(super) at: Time,
    pub(super) place: TrackPlace,
    /// Как назвать найденное.
    pub(super) called: Subject,
    /// Углы поверхности на картинке файла, если предмет выбрали щелчком по ней.
    pub(super) surface: Option<Corners>,
    /// Бросок на картинку, частью которого станет найденное: отменятся они вместе. `None` — предмет ищут сам по себе.
    pub(super) sake: Option<Sake>,
    /// Что делать привязанному, пока предмета не видно.
    pub(super) when_hidden: WhenHidden,
    /// На каком ходу выбора обвели.
    pub(super) asked: ChoiceTurn,
}

/// Бросок, ради которого ищут.
#[derive(Debug, Clone, Copy)]
pub(super) struct Sake {
    /// Правка, к которой допишут путь.
    pub(super) completes: Option<PriorEdit>,
    /// Каким был брошенный клип: разрежут — путь ему не доедет.
    pub(super) uncut: Option<Uncut>,
}

/// Чего ждут.
pub(super) enum Wish {
    /// Новый предмет.
    Find(Quest),
    /// Путь прежнего.
    Mend(Mending),
}

impl Wish {
    /// В какой ветке его ждут. Соседней до него дела нет, хотя предметы и клипы в ней под теми же номерами.
    const fn variant(&self) -> VariantId {
        match self {
            Self::Find(quest) => quest.seen_from.variant,
            Self::Mend(mending) => mending.variant,
        }
    }

    const fn quest(&self) -> Option<&Quest> {
        match self {
            Self::Find(quest) => Some(quest),
            Self::Mend(_) => None,
        }
    }
}

/// Поиск, которого ждёт человек.
struct Awaited {
    /// По этому номеру его отменяют из панелей.
    number: u64,
    work: Ticket,
    project: ProjectTurn,
    wish: Wish,
    share: f32,
    /// Найденное, каким его видели в последний раз. Служба забывает путь вместе с концом работы, а предмет окно увидит кадром позже.
    path: Option<MotionPath>,
    /// Файл, в котором обводили. У починки его нет: сама она не повторяется.
    footage: Option<MediaContentKey>,
}

/// Поиск, который не повторили: видео на месте прежнего другое.
struct Unsure {
    number: u64,
    project: ProjectTurn,
    quest: Quest,
}

#[derive(Default)]
pub(super) struct SearchDesk {
    awaited: Vec<Awaited>,
    /// Ждут не работу, а человека: искать ли на новом видео.
    unsure: Vec<Unsure>,
    last_number: u64,
    /// Какие находки уже прочитаны.
    seen: u64,
}

impl SearchDesk {
    /// Номер следующего поиска или починки.
    const fn next_number(&mut self) -> u64 {
        self.last_number += 1;
        self.last_number
    }

    /// Другой проект: прежние поиски ядро остановило само.
    pub(super) fn forget_project(&mut self) {
        self.awaited.clear();
        self.unsure.clear();
    }
}

impl EditorApp {
    /// Раз в кадр: заказывает обведённое, обновляет ход поисков и показывает найденное.
    pub(super) fn follow_searches(&mut self) {
        if let Some((subject, drawn)) = self.state.track_tool.take_drawn() {
            self.search_in_box(subject, drawn);
        }
        self.stop_undone_drops();
        let version = self.engine_ports.objects().paths().version();
        let has_news = std::mem::replace(&mut self.searches.seen, version) != version;
        for mut awaited in std::mem::take(&mut self.searches.awaited) {
            if awaited.project != self.controller.project_turn() {
                continue;
            }
            match self.controller.work_state(&awaited.work) {
                JobState::Done { result } => match &awaited.wish {
                    Wish::Find(quest) => self.show_object_of(quest, result.as_ref()),
                    Wish::Mend(mending) => self.show_mended(mending),
                },
                JobState::Failed { refusal } => match awaited.wish {
                    Wish::Find(quest) if is_other_video(&refusal) => {
                        self.ask_about_video(awaited.number, quest);
                    }
                    _ => self.state.notify(self.controller.refusal_text(&refusal)),
                },
                JobState::Outdated => match &awaited.wish {
                    Wish::Find(_) => self.search_again(awaited),
                    Wish::Mend(mending) => self.leave_as_put(mending),
                },
                // Остановил сам человек, отсюда или из общей полосы, либо убрали ветку: найденному лечь некуда.
                JobState::Cancelled => {}
                state => {
                    if let JobState::Running { progress } | JobState::Publishing { progress } =
                        state
                    {
                        awaited.share = progress.unwrap_or(awaited.share);
                    }
                    if has_news {
                        awaited.path = self.path_seen(&awaited).or(awaited.path);
                    }
                    self.searches.awaited.push(awaited);
                }
            }
        }
        self.forget_needless_questions();
        self.withdraw_needless_offer();
        self.show_searches();
    }

    /// Что уже нашли. У починки это прежний путь, в который новый кусок уже вшит.
    fn path_seen(&self, awaited: &Awaited) -> Option<MotionPath> {
        let paths = self.engine_ports.objects().paths();
        let found = paths.path_of(awaited.work.job()?)?;
        match &awaited.wish {
            Wish::Find(_) => Some(found),
            // В соседней ветке путь у предмета свой. Пока смотрят её, показывать починку негде.
            Wish::Mend(mending) if mending.variant == self.controller.variant() => {
                let document = self.controller.document();
                match &mending.repair {
                    Some(repair) => document.repaired_path(repair, &found),
                    None => Some(found),
                }
            }
            Wish::Mend(_) => None,
        }
    }

    /// Что видят панели: только то, чего ждут в открытой ветке. Остальное видно в общей полосе работ.
    fn show_searches(&mut self) {
        let document = self.controller.document();
        let variant = self.controller.variant();
        let mut names: Vec<String> = Vec::new();
        let mut searches = Vec::new();
        let mut sought = |quest: &Quest, (number, stage), path| {
            // Имя предмет получит в конце. До тех пор показывают то, какое он получит, если всё останется как есть.
            let name = quest.called.free_name(|name| {
                let mut objects = document.tracked_objects().iter();
                objects.any(|object| object.name() == name) || names.iter().any(|own| own == name)
            });
            names.push(name.clone());
            Search {
                number,
                subject: quest.subject,
                clip: quest.place.clip,
                name,
                outline: quest.place.outline,
                stage,
                path,
                repairs: None,
                is_laying: quest.surface.is_some(),
            }
        };
        let own = self.searches.awaited.iter();
        for awaited in own.filter(|own| own.wish.variant() == variant) {
            let (number, stage) = (awaited.number, SearchStage::Looking(awaited.share));
            let path = awaited.path.clone();
            searches.push(match &awaited.wish {
                Wish::Find(quest) => sought(quest, (number, stage), path),
                Wish::Mend(mending) => Search {
                    number,
                    subject: TrackFor::Clip(mending.asked_by),
                    clip: mending.host,
                    name: mending.name.clone(),
                    outline: mending.outline,
                    stage,
                    path,
                    repairs: Some(mending.object),
                    is_laying: false,
                },
            });
        }
        let unsure = self.searches.unsure.iter();
        for own in unsure.filter(|own| own.quest.seen_from.variant == variant) {
            let stage = SearchStage::OtherVideo;
            searches.push(sought(&own.quest, (own.number, stage), None));
        }
        self.state.track_tool.searches = searches;
    }

    /// Обвели предмет на кадре.
    fn search_in_box(&mut self, subject: TrackFor, drawn: DrawnBox) {
        let document = self.controller.document();
        let at = document.shown_time(self.state.player.playhead());
        let Some(place) = document.track_place(subject, at, drawn, self.controller.knowledge())
        else {
            self.state.notify(NO_PICTURE);
            return;
        };
        self.search(Quest {
            subject,
            seen_from: self.controller.seat(),
            at,
            place,
            called: Subject::Object,
            surface: None,
            sake: None,
            when_hidden: WhenHidden::default(),
            asked: self.turn_of_request(),
        });
    }

    /// Просит найти предмет. `false` — искать негде, и причина уже на экране.
    pub(super) fn search(&mut self, quest: Quest) -> bool {
        let number = self.searches.next_number();
        self.order_search(number, quest, None)
    }

    /// `repeats` — работа, которую повторяют: искать станут, только если видео то же, что смотрела она.
    fn order_search(&mut self, number: u64, quest: Quest, repeats: Option<JobId>) -> bool {
        let Ok(document) = self.controller.read_near(quest.seen_from) else {
            return false;
        };
        let source = document.media_source(quest.place.source);
        if source.and_then(|source| source.asset_path()).is_none() {
            self.state.notify(NO_FILE);
            return false;
        }
        let footage = source.map(MediaSource::content_key);
        let seat = quest.seen_from;
        let place = (seat.variant, seat.place);
        let completes = quest.sake.and_then(|own| own.completes);
        let followed = quest.subject.follower().map(|who| Followed {
            who,
            at: quest.at,
            when_hidden: quest.when_hidden,
            completes,
        });
        let input = SearchInput::of(place, &Sought::from(&quest.place), quest.called);
        let input = input.on_surface(quest.surface).leading(followed);
        let input = input.repeating(repeats);
        let work = self.controller.order(SEARCH, &input);
        self.await_search(number, work, Wish::Find(quest), None);
        if let Some(own) = self.searches.awaited.last_mut() {
            own.footage = footage;
        }
        true
    }

    /// Путь брошенного уже ищут: просили о нём вместе с самим броском. Дальше за поиском смотрят здесь.
    pub(super) fn await_path(
        &mut self,
        search: &SearchInput,
        work: Ticket,
        (seen_from, asked, uncut): (Seat, ChoiceTurn, Option<Uncut>),
    ) {
        let Ok(document) = self.controller.read_near(seen_from) else {
            return;
        };
        let read = search.read_in(&document, self.controller.knowledge());
        let Some((read, followed)) = read.and_then(|read| Some((read, read.followed?))) else {
            return;
        };
        let knowledge = self.controller.knowledge();
        let spots = document.pictures_shown(followed.at, knowledge);
        let host = spots
            .iter()
            .find(|spot| spot.source == read.sought.source && spot.clip != followed.who.clip());
        let quest = Quest {
            subject: TrackFor::Follower(followed.who),
            seen_from,
            at: followed.at,
            place: TrackPlace {
                clip: host.map_or(followed.who.clip(), |spot| spot.clip),
                source: read.sought.source,
                drawn_at: read.sought.drawn_at,
                outline: read.sought.outline,
                span: read.sought.span,
            },
            called: read.subject,
            surface: read.surface,
            sake: Some(Sake {
                completes: followed.completes,
                uncut,
            }),
            when_hidden: followed.when_hidden,
            asked,
        };
        let source = document.media_source(read.sought.source);
        let footage = source.map(MediaSource::content_key);
        let number = self.searches.next_number();
        self.await_search(number, work, Wish::Find(quest), None);
        if let Some(own) = self.searches.awaited.last_mut() {
            own.footage = footage;
        }
        self.show_searches();
    }

    /// Дальше за этой работой смотрят здесь. `path` — что показывать, пока ничего не нашли.
    fn await_search(&mut self, number: u64, work: Ticket, wish: Wish, path: Option<MotionPath>) {
        self.searches.awaited.push(Awaited {
            number,
            work,
            project: self.controller.project_turn(),
            wish,
            share: 0.0,
            path,
            footage: None,
        });
    }

    /// Пока искали, файл сменили или убрали место, где стоит ведомый. Человек предмета всё ещё ждёт. Обвели его в видео: оно на месте — рамка по-прежнему верна, и ищут заново сами.
    /// Поставили файл из другого места — то же ли в нём видео, узнаёт служба: переехало — ищет, другое — решает человек.
    fn search_again(&mut self, own: Awaited) {
        let Awaited {
            number,
            work,
            wish: Wish::Find(quest),
            footage,
            ..
        } = own
        else {
            return;
        };
        // Формат, в котором обводили, могли убрать: место берут из ближайшего.
        let Ok(document) = self.controller.read_near(quest.seen_from) else {
            return;
        };
        let uncut = quest.sake.and_then(|own| own.uncut);
        if uncut.is_some_and(|own| own.is_cut(&document)) {
            self.state.notify(WAS_CUT);
            return;
        }
        let source = document.media_source(quest.place.source);
        let Some(source) = source.filter(|_| quest.is_needed(&document)) else {
            return;
        };
        let is_other_file = footage != Some(source.content_key());
        let seen_from = quest.seen_from.at(document.place());
        let quest = Quest { seen_from, ..quest };
        match work.job() {
            // Прежний поиск так и не начался: сказать, то ли видео, некому.
            None if is_other_file => self.ask_about_video(number, quest),
            job => {
                let repeats = job.filter(|_| is_other_file);
                self.order_search(number, quest, repeats);
            }
        }
    }

    /// Видео теперь другое, и рамку обводили не на нём. Само окно искать её здесь не станет.
    fn ask_about_video(&mut self, number: u64, quest: Quest) {
        self.state.notify(OTHER_VIDEO);
        self.searches.unsure.push(Unsure {
            number,
            project: self.controller.project_turn(),
            quest,
        });
    }

    /// Человек посмотрел и просит искать на новом видео от той же рамки.
    pub(super) fn search_anyway(&mut self, number: u64) {
        let unsure = &mut self.searches.unsure;
        if let Some(place) = unsure.iter().position(|own| own.number == number) {
            let quest = unsure.remove(place).quest;
            self.order_search(number, quest, None);
            self.show_searches();
        }
    }

    /// Видео или брошенное убрали, открыли другой проект — спрашивать больше не о чем.
    fn forget_needless_questions(&mut self) {
        if self.searches.unsure.is_empty() {
            return;
        }
        let project = self.controller.project_turn();
        let mut unsure = std::mem::take(&mut self.searches.unsure);
        unsure.retain(|own| {
            let document = self.controller.read_near(own.quest.seen_from);
            own.project == project && document.is_ok_and(|document| own.quest.is_needed(&document))
        });
        self.searches.unsure = unsure;
    }

    /// Предмет в документе: его сразу видно на кадре.
    fn show_object_of(&mut self, quest: &Quest, told: Option<&Value>) {
        self.follow_others();
        let Some(found) = told.and_then(search::found) else {
            return;
        };
        let object = found.object;
        // Смотреть могли уйти в другую ветку, а найденное — сразу отменить.
        let is_here = quest.seen_from.variant == self.controller.variant()
            && self
                .controller
                .document()
                .tracked_objects()
                .get(object)
                .is_some();
        if is_here {
            self.answering(quest.asked, |app| {
                app.follow_change(&DocumentChange::ObjectTracked { object });
            });
        }
        if found.is_attached == Some(false) {
            self.state.notify(FOLLOWER_LEFT);
        }
    }

    /// Останавливает поиск или починку, если они ещё идут.
    pub(super) fn stop_search(&mut self, number: u64) {
        self.searches.unsure.retain(|own| own.number != number);
        let own = &mut self.searches.awaited;
        let Some(place) = own.iter().position(|own| own.number == number) else {
            self.show_searches();
            return;
        };
        let stopped = own.remove(place);
        self.controller.stop_work(&stopped.work);
        self.show_searches();
    }

    /// Брошенное отменили или убрали: искать для него больше нечего.
    fn stop_undone_drops(&mut self) {
        let seat = self.controller.seat();
        // Состав монтажа у всех видов и форматов один.
        let document = self.controller.document();
        let is_undone = |own: &&Awaited| {
            own.wish.quest().is_some_and(|quest| {
                quest.is_drop()
                    && seat.sees_montage_of(quest.seen_from)
                    && quest.has_lost_follower(document)
            })
        };
        let undone = self.searches.awaited.iter().filter(is_undone);
        let undone: Vec<u64> = undone.map(|own| own.number).collect();
        for number in undone {
            self.stop_search(number);
        }
    }
}

/// Починка пути, которую просит человек.
#[derive(Debug, Clone)]
pub(super) struct Mending {
    /// Рамка, поставленная рукой: момент монтажа и место на его кадре.
    moved: Option<(Time, Pose)>,
    object: ObjectId,
    /// Какой кусок ищут: по нему найденное вшивают в прежний путь. `None` — весь путь, по новому видео.
    repair: Option<TrackRepair>,
    variant: VariantId,
    name: String,
    /// Первая рамка предмета.
    outline: Outline,
    /// Клип, с которым её попросили, и тот, на котором предмет видно.
    asked_by: ClipId,
    host: ClipId,
}

/// Кто просит починить и где это видно.
#[derive(Debug, Clone, Copy)]
pub(super) struct AskedAt {
    pub(super) asked_by: ClipId,
    pub(super) host: ClipId,
}

impl EditorApp {
    /// Просит найти кусок пути заново. `false` — чинить нечего: предмета нет или рамка негодная.
    pub(super) fn mend(
        &mut self,
        variant: VariantId,
        spot: RepairSpot,
        AskedAt { asked_by, host }: AskedAt,
    ) -> bool {
        // Предмет один на все монтажи ветки: каким видом на него смотрят, неважно.
        let seat = Seat {
            variant,
            place: Place::MAIN,
        };
        let Ok(document) = self.controller.read_near(seat) else {
            return false;
        };
        let known = document.tracked_objects().get(spot.object);
        let Some((known, repair)) = known.zip(document.track_repair(&spot)) else {
            return false;
        };
        let wish = Wish::Mend(Mending {
            moved: self.state.track_tool.moved_anywhere(),
            object: spot.object,
            repair: Some(repair),
            variant,
            name: known.name().to_owned(),
            outline: *known.outline(),
            asked_by,
            host,
        });
        // Пока новых кадров нет, видно прежний путь.
        let path = known.path().clone();
        let work = self
            .controller
            .order(REPAIR, &RepairInput::of(variant, &spot));
        let number = self.searches.next_number();
        self.await_search(number, work, wish, Some(path));
        true
    }

    /// Просит найти весь путь предмета заново, по тому видео, которое в файле теперь.
    pub(super) fn track_whole(
        &mut self,
        known: &TrackedObject,
        AskedAt { asked_by, host }: AskedAt,
    ) {
        let variant = self.controller.variant();
        let wish = Wish::Mend(Mending {
            moved: self.state.track_tool.moved_anywhere(),
            object: known.id(),
            repair: None,
            variant,
            name: known.name().to_owned(),
            outline: *known.outline(),
            asked_by,
            host,
        });
        let path = known.path().clone();
        let input = TrackAgainInput::of(variant, known.id());
        let work = self.controller.order(TRACK_AGAIN, &input);
        let number = self.searches.next_number();
        self.await_search(number, work, wish, Some(path));
    }

    /// Пока чинили, сам кусок стал другим: его поправили рукой, отменили прежнюю правку или сменили файл. Рукой сделанное починка не трогает и сама за неё не берётся:
    /// решает человек, а рамка и кнопка остаются, где были. Предмета не стало — и говорить не о чем.
    fn leave_as_put(&mut self, mending: &Mending) {
        self.follow_others();
        let seat = Seat {
            variant: mending.variant,
            place: Place::MAIN,
        };
        let document = self.controller.read_near(seat);
        let object = mending.object;
        if document.is_ok_and(|document| document.tracked_objects().get(object).is_some()) {
            self.state.notify(CHANGED_MEANWHILE);
        }
    }

    /// Новый кусок уже в пути: рамка, которую ставили рукой, своё отслужила. Успели поставить другую, взяться за другой предмет или уйти в другую ветку — та рамка
    /// починке не принадлежит.
    fn show_mended(&mut self, mending: &Mending) {
        self.follow_others();
        let tool = &mut self.state.track_tool;
        let is_here = mending.variant == self.controller.variant()
            && tool.fixed_object() == Some(mending.object);
        if is_here && tool.moved_anywhere() == mending.moved {
            tool.forget_moved_box();
        }
    }
}

/// Отказала ли служба потому, что в файле уже не то видео.
fn is_other_video(refusal: &Refusal) -> bool {
    refusal.reason.as_deref() == Some(reasons::MEDIA_FILE_CHANGED)
}

impl Quest {
    /// Ищут ради того, что бросили на картинку, а не сам по себе предмет.
    const fn is_drop(&self) -> bool {
        self.sake.is_some()
    }

    /// Есть ли ещё, где искать и ради чего.
    fn is_needed(&self, document: &Project) -> bool {
        document.media_source(self.place.source).is_some()
            && !(self.is_drop() && self.has_lost_follower(document))
    }

    fn has_lost_follower(&self, document: &Project) -> bool {
        self.subject.follower().is_some_and(|follower| {
            let clip = document.clip(follower.clip());
            !clip.is_some_and(|clip| match follower {
                Follower::Clip(_) | Follower::LineEnd { .. } | Follower::Frame(_) => true,
                Follower::Mask { mask, .. } => clip.mask(mask).is_some(),
            })
        })
    }
}

#[cfg(test)]
#[path = "tracking_video_tests.rs"]
mod tests;
