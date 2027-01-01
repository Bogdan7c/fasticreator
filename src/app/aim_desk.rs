//! Бросок на картинку: найти, что под рукой, поставить брошенное и пустить его следом.
//!
//! Клип встаёт на таймлайн сразу. Возле цели его ставит служба [`tracking.attach`](crate::session::services::objects::aim::attach), а путь следом ищет
//! [`tracking.object.search`](crate::session::services::objects::search). Обе правки дописываются к броску, поэтому отменяется всё вместе. Просят обе сразу, и кадров окна им не
//! нужно: его можно и свернуть. Под рукой, пока мышь не отпустили, на кадр смотрит само окно, и если цель уже подсвечена, служба берёт её готовой.
use super::{EditorApp, object_desk::on_frame, surface_desk::surfaces_here};
use crate::model::simulation::ParticlePreset;
use crate::{
    editor::{DocumentChange, EditorCommand},
    engine::{face_finding::FaceFinding, to_media_time},
    library::CreativeEntry,
    model::{
        ids::ClipId,
        mask::{ClueSide, MaskVector},
        project::{LaidArea, LinkPolicy, PictureSpot, SourceEdit},
        time::Time,
    },
    session::{
        services::objects::{
            aim::{
                attach::{
                    ATTACH, Aimed, AttachInput, Attached, Dropped, Stance, Wished, spot_among,
                },
                beside::Stand,
                target::Target,
            },
            search::{SEARCH, Subject},
            uncut::Uncut,
        },
        works::{PriorEdit, Ticket},
    },
    state::{
        aim::{Aim, Cargo, FoundFace, Hand},
        client_view::Seat,
        last_choice::ChoiceTurn,
        object_search::{ObjectsHere, PickedObject, Pointing},
        surface_search::SurfacePhase,
    },
};
use kernel::{ProjectTurn, reasons};
use media_engine::{
    cutouts::{Clue, Hint, Side},
    faces::FaceOrder,
    facets::Study,
};
use protocol::{JobState, Refusal, Value};

const NOTHING_FLAT: &str = "No flat surface here, so it stays where you dropped it.";
/// Разрезанному клипу путь не доехал бы: он достался бы одной половине.
pub(super) const WAS_CUT: &str = "The clip was cut while its target was being tracked, so nothing follows it now. Select a part and use Track an object.";

/// Брошенное, которому ищут цель.
struct Pending {
    dropped: Dropped,
    hand: Hand,
    /// На каком кадре монтажа целились: плеер могли уже увести.
    moment: Time,
    /// Куда бросили: в какой ветке, монтаже, виде и формате. Рука целилась в этот кадр, что бы ни открыли с тех пор.
    seat: Seat,
    /// На каком ходу выбора бросили.
    asked: ChoiceTurn,
    /// Правка, которой брошенное встало: к ней допишут остальное.
    completes: Option<PriorEdit>,
    /// Каким был клип: разрежут — ждать больше нечего.
    uncut: Option<Uncut>,
    /// Что было под рукой, если это успели разглядеть.
    seen: Option<Target>,
    project: ProjectTurn,
    work: Ticket,
    /// Поиск пути. Его попросили вместе с первой работой, а начнётся он по её итогу.
    path: Ticket,
}

/// Что под рукой, по мнению окна.
enum UnderHand {
    Seen(Target),
    Nothing,
    /// Разглядеть не успели или нечем: пусть смотрит служба.
    Unknown,
}

pub(super) struct AimDesk {
    finder: Box<dyn FaceFinding>,
    pending: Vec<Pending>,
    /// Последний вопрос о предмете.
    asked: Option<(Pointing, Hint)>,
    /// Проверено ли в этот заход, какие сети лежат на диске.
    knows_networks: bool,
}

impl AimDesk {
    pub(super) fn new(finder: Box<dyn FaceFinding>) -> Self {
        Self {
            finder,
            pending: Vec::new(),
            asked: None,
            knows_networks: false,
        }
    }

    /// Другой проект: прежние работы ядро остановило само.
    pub(super) fn forget_project(&mut self) {
        self.pending.clear();
    }

    /// Всему ли брошенному уже нашли место.
    #[cfg(test)]
    pub(super) const fn is_settled(&self) -> bool {
        self.pending.is_empty()
    }
}

impl EditorApp {
    /// Занят ли кадр рукой с плиткой: тогда маски и слежение его не трогают.
    pub(super) const fn is_aiming(&self) -> bool {
        self.state.aim.hand().is_some()
    }

    /// Раз в кадр: ищет цели под рукой, ставит брошенное и следит, как его устраивают.
    pub(super) fn follow_aim(&mut self) {
        let settings = &self.workspace.settings().tracking;
        self.state.aim.prefers_surfaces = settings.prefers_surfaces;
        if let Some(hand) = self.state.aim.take_released() {
            match hand.cargo {
                Cargo::Effect(entry) => self.drop_effect(entry, hand),
                Cargo::Text(_) | Cargo::Picture(_) => self.drop_clip(hand),
            }
        }
        self.follow_drops();
        // Под едущим плеером картинка всё время новая.
        let hand = self.state.aim.hand();
        let hand = hand.filter(|_| !self.state.player.is_playing());
        let spot = hand.and_then(|hand| self.spot_under(&hand));
        let (Some(hand), Some(spot)) = (hand, spot) else {
            self.aim.finder.look(None);
            self.aim.asked = None;
            self.aim.knows_networks = false;
            if self.state.aim.hand().is_none() {
                self.state.aim.rest();
            } else {
                self.state.aim.forget_found();
            }
            return;
        };
        if !self.aim.knows_networks {
            // Модель могли скачать или положить в папку с прошлого раза. Каждый кадр смотреть на диск незачем.
            self.tracking_network.ask_to_look();
            self.look_for_object_networks();
            self.aim.knows_networks = true;
        }
        self.look_for_faces(&spot);
        match hand.aim {
            Aim::Things => self.look_for_object(&spot, hand.at),
            Aim::Surface => self.look_for_surface(&spot, hand.at),
            Aim::Nothing => {}
        }
    }

    /// Картинка, на которой ищут цель, пока плитку несут.
    fn spot_under(&self, hand: &Hand) -> Option<PictureSpot> {
        let document = self.controller.document();
        let knowledge = self.controller.knowledge();
        let under = (self.shown_moment(), hand.at);
        if matches!(hand.cargo, Cargo::Effect(_)) {
            // Эффект меняет тот самый клип, что под рукой, даже если искать на нём нечего.
            let clip = document.picture_under(under.0, hand.at, knowledge)?;
            let is_moving = document.is_trackable(document.clip(clip)?);
            let spot = document.own_picture(clip, under.0, knowledge);
            return spot.filter(|_| is_moving);
        }
        spot_among(document, under, knowledge, None)
    }

    fn look_for_faces(&mut self, spot: &PictureSpot) {
        let source = self.controller.document().media_source(spot.source);
        let order = source.and_then(|source| {
            Some(FaceOrder {
                file: source.asset_path()?.into(),
                profile: source.color().profile(),
                at: to_media_time(spot.moment),
                least_sure: self.workspace.settings().tracking.least_sure_face(),
            })
        });
        self.aim.finder.look(order);
        let view = self.aim.finder.view();
        let aim = &mut self.state.aim;
        aim.faces_phase = phase_of(&view.study);
        let faces = view.faces.iter().map(|face| {
            let on_picture = spot.corners_of(face.corner, face.size);
            FoundFace {
                on_frame: spot.on_frame(on_picture),
                on_picture,
            }
        });
        aim.faces = faces.collect();
    }

    fn look_for_object(&mut self, spot: &PictureSpot, at: MaskVector) {
        let hand = Pointing {
            at,
            side: ClueSide::Object,
        };
        self.state.aim.objects.hover(hand);
        let Some(order) = self.scene_order(spot) else {
            self.state.aim.objects.phase = SurfacePhase::Off;
            return;
        };
        let clue = |at| Clue {
            at,
            side: Side::Object,
        };
        let hint = spot
            .share_at(at)
            .and_then(|at| Hint::new(None, &[clue(at)]));
        if let Some(hint) = hint {
            self.aim.asked = Some((hand, hint));
        }
        let view = self.objects.study(order, hint);
        let search = &mut self.state.aim.objects;
        search.phase = phase_of(&view.study);
        if hint.is_none() {
            // Рука мимо картинки: спрашивать не о чем.
            search.answer(Some(ObjectsHere {
                asked: hand,
                found: Vec::new(),
                likely: 0,
            }));
            return;
        }
        let (Some(answer), Some((asked, hint))) = (view.under, self.aim.asked) else {
            return;
        };
        // Пока ответа о новой точке нет, видна прежняя подсветка: так она не мигает.
        if answer.hint != hint || search.has_answer_about(asked) {
            return;
        }
        let what_is_wall = self.workspace.settings().tracking.aiming().background;
        let (things, likely) = what_is_wall.things_of(&answer);
        let found = things.into_iter().map(|own| on_frame(own, spot));
        search.answer(Some(ObjectsHere {
            asked,
            found: found.collect(),
            likely,
        }));
    }

    fn look_for_surface(&mut self, spot: &PictureSpot, at: MaskVector) {
        self.state.aim.surfaces.hover(at);
        let place = spot.on_picture(at);
        let (Some(order), Some(place)) = (self.facet_order(spot), place) else {
            let search = &mut self.state.aim.surfaces;
            search.phase = SurfacePhase::Off;
            search.answer(None);
            return;
        };
        let place = [f64::from(place.x), f64::from(place.y)];
        let view = self.surfaces.study(order, place);
        let search = &mut self.state.aim.surfaces;
        search.phase = phase_of(&view.study);
        if let Some((_, facets)) = view.under.filter(|(asked, _)| *asked == place) {
            search.answer(Some(surfaces_here(spot, at, &facets)));
        }
    }

    /// Ставит титр или клип на таймлайн и на картинку.
    fn drop_clip(&mut self, hand: Hand) {
        let moment = self.shown_moment();
        let has_picture = !self
            .controller
            .document()
            .pictures_shown(moment, self.controller.knowledge())
            .is_empty();
        let placed = match hand.cargo {
            // Эффект ложится на готовый клип: им занят `drop_effect`.
            Cargo::Effect(_) => return,
            Cargo::Text(entry) => self.create_text(entry, self.edit_point()),
            Cargo::Picture(material) => {
                let is_empty = self.controller.document().content_duration() == Time::ZERO;
                let command = EditorCommand::PlaceSource {
                    material,
                    // Первый материал монтажа — это сам монтаж, а не картинка поверх него.
                    edit: if is_empty {
                        SourceEdit::Append
                    } else {
                        SourceEdit::Connect
                    },
                    at: self.edit_point(),
                    links: LinkPolicy::of(self.state.timeline.linked_tracks),
                };
                let done = self.carry_out(command);
                done.map_or_else(Vec::new, |done| done.change().placed_clips())
            }
        };
        let placed = self.controller.document().sole_subject(&placed);
        let Some(clip) = placed.map(|clip| clip.id()) else {
            return;
        };
        if !has_picture && matches!(hand.cargo, Cargo::Picture(_)) {
            return;
        }
        if let Cargo::Text(CreativeEntry::Particles(preset)) = hand.cargo
            && !ParticlePreset::find(preset).is_some_and(ParticlePreset::is_aimed)
        {
            // Снег идёт по всему кадру, где бы его ни отпустили.
            return;
        }
        let share = self.workspace.settings().tracking.dropped_size();
        self.stand(clip, moment, |area| Stand {
            middle: hand.at,
            scale: if matches!(hand.cargo, Cargo::Picture(_)) {
                share
            } else {
                1.0
            },
            area,
        });
        self.attach(Dropped::Clip(clip), hand, moment);
    }

    /// Ставит только что брошенный клип под руку, дописывая последнюю правку.
    fn stand(&mut self, clip: ClipId, at: Time, stand: impl FnOnce(LaidArea) -> Stand) {
        let document = self.controller.document();
        let style = document.clip(clip).map(|it| it.style().clone());
        let (Some(area), Some(style)) = (self.laid_area(clip, at), style) else {
            return;
        };
        let edits = Stand::of(&style, area, stand).edits_since(&style);
        let command = EditorCommand::EditClipStyle { clip, edits };
        let (since, seat) = (self.controller.revision(), self.controller.seat());
        self.complete_command(since, seat, command);
    }

    /// Просит устроить брошенное: поставить возле цели и повести за ней. Оно уже стоит, и это последняя правка окна.
    pub(super) fn attach(&mut self, dropped: Dropped, hand: Hand, moment: Time) {
        let Some(to) = wished(&dropped, hand.aim) else {
            return;
        };
        let seat = self.controller.seat();
        let document = self.controller.document();
        let under = (moment, hand.at);
        let spot = dropped.spot_under(document, under, self.controller.knowledge());
        let uncut = Uncut::of(document, dropped.clip());
        let seen = spot.map_or(UnderHand::Nothing, |spot| self.under_hand(&spot, &hand, to));
        let seen = match seen {
            UnderHand::Seen(target) => Some(target),
            UnderHand::Unknown => None,
            UnderHand::Nothing => {
                self.tell_nothing_here(to);
                return;
            }
        };
        let completes = self.controller.own_edit(self.controller.revision());
        let asked = self.turn_of_request();
        let request = Aimed {
            dropped,
            at: moment,
            point: hand.at,
            to,
            seen,
            stance: Some(stance_of(hand.cargo)),
            completes,
        };
        let (work, path) = self.ask_to_attach(seat, &request);
        self.aim.pending.push(Pending {
            dropped,
            hand,
            moment,
            seat,
            asked,
            completes,
            uncut,
            seen,
            project: self.controller.project_turn(),
            work,
            path,
        });
    }

    /// Обе просьбы сразу: вторая начнётся по итогу первой, даже если окно к тому мигу свернут.
    fn ask_to_attach(&self, seat: Seat, request: &Aimed) -> (Ticket, Ticket) {
        let input = AttachInput::of((seat.variant, seat.place), request);
        let work = self.controller.order(ATTACH, &input);
        let next = |told: &Value| Attached::of(told)?.search;
        let path = self.controller.order_with_result_of(&work, SEARCH, next);
        (work, path)
    }

    /// Что из подсвеченного берёт рука. Выбор колесом при ней: предмет берут тот, что светился.
    fn under_hand(&mut self, spot: &PictureSpot, hand: &Hand, to: Wished) -> UnderHand {
        let asked = self.turn_of_request();
        let aim = &mut self.state.aim;
        let seen = |target: Option<Target>| target.map_or(UnderHand::Nothing, UnderHand::Seen);
        if to == Wished::Surface {
            aim.surfaces.pick(hand.at);
            return aim
                .surfaces
                .take_picked()
                .map_or(UnderHand::Unknown, |surface| {
                    seen(surface.map(|surface| Target {
                        subject: Subject::Surface,
                        on_picture: surface.on_picture,
                        reading: None,
                    }))
                });
        }
        if aim.faces_phase != SurfacePhase::Ready {
            return UnderHand::Unknown;
        }
        if let Some(face) = aim.face_at(hand.at) {
            return UnderHand::Seen(Target {
                subject: Subject::Face,
                on_picture: face.on_picture,
                reading: None,
            });
        }
        if to == Wished::Face {
            return UnderHand::Nothing;
        }
        let pointing = Pointing {
            at: hand.at,
            side: ClueSide::Object,
        };
        aim.objects.pick(pointing, asked);
        let shown = aim.objects.current().cloned();
        match (aim.objects.take_picked(), shown) {
            (None, _) => UnderHand::Unknown,
            (Some(PickedObject::Point(..)), Some(object)) => {
                let outline = object.outline.iter().flatten().copied();
                seen(Target::outlined(spot, outline, object.reading))
            }
            _ => UnderHand::Nothing,
        }
    }

    /// Смотрит, как устраивают брошенное. Правит документ служба, а окно показывает вышедшее и ждёт путь.
    fn follow_drops(&mut self) {
        for own in std::mem::take(&mut self.aim.pending) {
            if own.project != self.controller.project_turn() {
                continue;
            }
            match self.controller.work_state(&own.work) {
                JobState::Done { result } => self.show_attached(own, result.as_ref()),
                JobState::Failed { refusal } => self.tell_unattached(&own, &refusal),
                JobState::Outdated => self.attach_again(own),
                JobState::Cancelled => {}
                _ => self.aim.pending.push(own),
            }
        }
    }

    /// Пока искали, картинку под точкой подвинули или брошенное убрали. Оно на месте — ищут заново.
    fn attach_again(&mut self, own: Pending) {
        self.follow_others();
        let Ok(document) = self.controller.read_from(own.seat) else {
            // Ветку, вид или формат, в который бросили, убрали: кадра, где искать, больше нет.
            return;
        };
        if !own.dropped.is_here(&document) {
            return;
        }
        if own.uncut.is_some_and(|uncut| uncut.is_cut(&document)) {
            self.state.notify(WAS_CUT);
            return;
        }
        let request = Aimed {
            dropped: own.dropped,
            at: own.moment,
            point: own.hand.at,
            to: wished(&own.dropped, own.hand.aim).unwrap_or_default(),
            seen: own.seen,
            stance: Some(stance_of(own.hand.cargo)),
            completes: own.completes,
        };
        let (work, path) = self.ask_to_attach(own.seat, &request);
        self.aim.pending.push(Pending { work, path, ..own });
    }

    fn show_attached(&mut self, own: Pending, told: Option<&Value>) {
        self.follow_others();
        let Some(attached) = told.and_then(Attached::of) else {
            return;
        };
        if let (Subject::Object, Some(mask)) = (attached.found, attached.mask()) {
            let clip = own.dropped.clip();
            // Смотреть могли уйти в другую ветку, а поставленное — сразу отменить.
            let is_here = self.controller.seat().sees_montage_of(own.seat)
                && self.controller.document().clip(clip).is_some();
            if is_here {
                // Предмет обычно поправляют, и ручки его маски открыты сразу. Овал на лице поправлять нечего: выбранным остаётся сам эффект.
                self.answering(own.asked, |app| {
                    app.follow_change(&DocumentChange::MaskAdded { clip, mask });
                });
            }
        }
        let Some(search) = &attached.search else {
            return;
        };
        let document = self.controller.read_near(own.seat);
        let is_cut = document.is_ok_and(|document| {
            let uncut = own.uncut;
            uncut.is_some_and(|uncut| uncut.is_cut(&document))
        });
        if is_cut {
            // Разрезать успели между двумя работами, и поиск целого клипа уже не застал.
            self.controller.stop_work(&own.path);
            self.state.notify(WAS_CUT);
            return;
        }
        self.await_path(search, own.path, (own.seat, own.asked, own.uncut));
    }

    /// Устроить не вышло, и брошенное осталось там, где его отпустили.
    fn tell_unattached(&mut self, own: &Pending, refusal: &Refusal) {
        let to = wished(&own.dropped, own.hand.aim).unwrap_or_default();
        let reason = refusal.reason.as_deref();
        let is_plain = [
            reasons::TRACKING_NOTHING_HERE,
            reasons::TRACKING_SURFACES_ABSENT,
            reasons::MASKS_MODEL_ABSENT,
        ];
        if reason.is_some_and(|reason| is_plain.contains(&reason)) {
            // Чего не хватало, подсказка говорила, ещё пока плитку несли.
            self.tell_nothing_here(to);
        } else {
            self.state.notify(self.controller.refusal_text(refusal));
        }
    }

    /// Мимо лица и предмета бросают и нарочно, а поверхность просят отдельно.
    fn tell_nothing_here(&mut self, to: Wished) {
        if to == Wished::Surface {
            self.state.notify(NOTHING_FLAT);
        }
    }
}

/// Чего хотел человек. `None` — брошенное просто встаёт на место.
fn wished(dropped: &Dropped, aim: Aim) -> Option<Wished> {
    match (aim, dropped) {
        (Aim::Nothing, _) => None,
        (Aim::Things, _) => Some(Wished::Thing),
        (Aim::Surface, Dropped::Clip(_)) => Some(Wished::Surface),
        // Эффект на поверхность не кладут.
        (Aim::Surface, Dropped::Effect { .. }) => Some(Wished::Face),
    }
}

/// Фигура остаётся там, куда её бросили: ею обводят и закрывают. Титр у лица встаёт рядом, картинка — поверх.
fn stance_of(cargo: Cargo) -> Stance {
    match cargo {
        Cargo::Text(
            CreativeEntry::Shape(_) | CreativeEntry::Particles(_) | CreativeEntry::World(_),
        ) => Stance::Stays,
        Cargo::Text(_) | Cargo::Effect(_) => Stance::Beside,
        Cargo::Picture(_) => Stance::Over,
    }
}

fn phase_of(study: &Study) -> SurfacePhase {
    match study {
        Study::Idle => SurfacePhase::Off,
        Study::Looking { share } => SurfacePhase::Looking { share: *share },
        Study::Ready => SurfacePhase::Ready,
        // Почему — движок уже записал.
        Study::Failed(_) => SurfacePhase::Failed,
    }
}

#[cfg(test)]
#[path = "aim_desk_tests.rs"]
pub(super) mod tests;
