//! Поиски предметов глазами окна: что обвели, как идёт поиск и что показать, когда предмет нашёлся.
//!
//! Ищет служба [`tracking.object.search`](crate::session::services::objects::search). До конца поиска документ ничего не знает, а путь, который растёт на глазах, окно
//! берёт из её памяти.
use super::EditorApp;
use crate::{
    editor::{DocumentChange, DocumentRevision},
    engine::object_tracking::Sought,
    model::{
        project::{DrawnBox, Follower, Project, TrackFor, TrackPlace},
        time::Time,
        tracking::{Corners, MotionPath, WhenHidden},
    },
    session::{
        services::objects::search::{self, Followed, SEARCH, SearchInput, Subject},
        works::Ticket,
    },
    state::{client_view::Seat, last_choice::ChoiceTurn, track_tool::Search},
};
use kernel::ProjectTurn;
use protocol::{JobState, Value};

const NO_PICTURE: &str = "There is no video under the box. Draw it on the picture.";
pub(super) const NO_FILE: &str = "The file of this clip is missing.";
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
    /// Версия броска на картинку, частью которого станет найденное: отменятся они вместе. `None` — предмет ищут сам по себе.
    pub(super) dropped_at: Option<DocumentRevision>,
    /// Что делать привязанному, пока предмета не видно.
    pub(super) when_hidden: WhenHidden,
    /// На каком ходу выбора обвели.
    pub(super) asked: ChoiceTurn,
}

/// Поиск, которого ждёт человек.
struct Awaited {
    /// По этому номеру его отменяют из панелей.
    number: u64,
    work: Ticket,
    project: ProjectTurn,
    quest: Quest,
    share: f32,
    /// Найденное, каким его видели в последний раз. Служба забывает путь вместе с концом работы, а предмет окно увидит кадром позже.
    path: Option<MotionPath>,
}

#[derive(Default)]
pub(super) struct SearchDesk {
    awaited: Vec<Awaited>,
    last_number: u64,
    /// Какие находки уже прочитаны.
    seen: u64,
}

impl SearchDesk {
    /// Номер следующего поиска или починки.
    pub(super) const fn next_number(&mut self) -> u64 {
        self.last_number += 1;
        self.last_number
    }

    /// Другой проект: прежние поиски ядро остановило само.
    pub(super) fn forget_project(&mut self) {
        self.awaited.clear();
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
                JobState::Done { result } => self.show_object_of(&awaited.quest, result.as_ref()),
                JobState::Failed { refusal } => {
                    self.state.notify(self.controller.refusal_text(&refusal));
                }
                JobState::Outdated => self.search_again(awaited),
                // Остановил сам человек, отсюда или из общей полосы, либо убрали ветку: найденному лечь некуда.
                JobState::Cancelled => {}
                state => {
                    if let JobState::Running { progress } | JobState::Publishing { progress } =
                        state
                    {
                        awaited.share = progress.unwrap_or(awaited.share);
                    }
                    if has_news {
                        let paths = self.engine_ports.objects().paths();
                        let path = paths.path(&Sought::from(&awaited.quest.place));
                        awaited.path = path.or(awaited.path);
                    }
                    self.searches.awaited.push(awaited);
                }
            }
        }
        self.show_searches();
    }

    /// Что видят панели.
    fn show_searches(&mut self) {
        let document = self.controller.document();
        let mut names: Vec<String> = Vec::new();
        let mut searches = Vec::new();
        for awaited in &self.searches.awaited {
            let quest = &awaited.quest;
            // Имя предмет получит в конце. До тех пор показывают то, какое он получит, если всё останется как есть.
            let name = quest.called.free_name(|name| {
                let mut objects = document.tracked_objects().iter();
                objects.any(|object| object.name() == name) || names.iter().any(|own| own == name)
            });
            names.push(name.clone());
            searches.push(Search {
                number: awaited.number,
                subject: quest.subject,
                clip: quest.place.clip,
                name,
                outline: quest.place.outline,
                share: awaited.share,
                path: awaited.path.clone(),
                repairs: None,
                is_laying: quest.surface.is_some(),
            });
        }
        let shown = &mut self.state.track_tool.searches;
        // Починки ведёт их собственный стол.
        shown.retain(|search| search.repairs.is_some());
        shown.splice(0..0, searches);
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
            dropped_at: None,
            when_hidden: WhenHidden::default(),
            asked: self.turn_of_request(),
        });
    }

    /// Просит найти предмет. `false` — искать негде, и причина уже на экране.
    pub(super) fn search(&mut self, quest: Quest) -> bool {
        let number = self.searches.next_number();
        self.order_search(number, quest)
    }

    fn order_search(&mut self, number: u64, quest: Quest) -> bool {
        let Ok(document) = self.controller.read_near(quest.seen_from) else {
            return false;
        };
        let source = document.media_source(quest.place.source);
        if source.and_then(|source| source.asset_path()).is_none() {
            self.state.notify(NO_FILE);
            return false;
        }
        let seat = quest.seen_from;
        let place = (seat.variant, seat.place);
        let completes = quest.dropped_at;
        let completes = completes.and_then(|since| self.controller.own_edit(since));
        let followed = quest.subject.follower().map(|who| Followed {
            who,
            at: quest.at,
            when_hidden: quest.when_hidden,
            completes,
        });
        let input = SearchInput::of(place, &Sought::from(&quest.place), quest.called);
        let input = input.on_surface(quest.surface).leading(followed);
        self.searches.awaited.push(Awaited {
            number,
            work: self.controller.order(SEARCH, &input),
            project: self.controller.project_turn(),
            quest,
            share: 0.0,
            path: None,
        });
        true
    }

    /// Пока искали, файл сменили или убрали место, где стоит ведомый. Человек предмета всё ещё ждёт: ищут заново, в том, что есть теперь. Обвели его в файле, поэтому
    /// рамка по-прежнему верна.
    fn search_again(&mut self, awaited: Awaited) {
        let Awaited { number, quest, .. } = awaited;
        // Формат, в котором обводили, могли убрать: место берут из ближайшего.
        let Ok(document) = self.controller.read_near(quest.seen_from) else {
            return;
        };
        let is_needed = document.media_source(quest.place.source).is_some()
            && !(quest.is_drop() && quest.has_lost_follower(&document));
        if is_needed {
            let seen_from = quest.seen_from.at(document.place());
            self.order_search(number, Quest { seen_from, ..quest });
        }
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

    /// Останавливает поиск, если он ещё идёт. `false` — такого здесь нет.
    pub(super) fn stop_search(&mut self, number: u64) -> bool {
        let own = &mut self.searches.awaited;
        let Some(place) = own.iter().position(|own| own.number == number) else {
            return false;
        };
        let stopped = own.remove(place);
        self.controller.stop_work(&stopped.work);
        self.show_searches();
        true
    }

    /// Брошенное отменили или убрали: искать для него больше нечего.
    fn stop_undone_drops(&mut self) {
        let seat = self.controller.seat();
        // Состав монтажа у всех видов и форматов один.
        let document = self.controller.document();
        let is_undone = |own: &&Awaited| {
            own.quest.is_drop()
                && seat.sees_montage_of(own.quest.seen_from)
                && own.quest.has_lost_follower(document)
        };
        let undone = self.searches.awaited.iter().filter(is_undone);
        let undone: Vec<u64> = undone.map(|own| own.number).collect();
        for number in undone {
            self.stop_search(number);
        }
    }
}

impl Quest {
    /// Ищут ради того, что бросили на картинку, а не сам по себе предмет.
    const fn is_drop(&self) -> bool {
        self.dropped_at.is_some()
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
