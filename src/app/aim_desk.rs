//! Бросок на картинку: найти, что под рукой, поставить брошенное и пустить его следом.
//!
//! Клип встаёт на таймлайн сразу, а цель под ним могли ещё не разглядеть: тогда бросок ждёт ответа. Место, путь и
//! привязка дописываются к той же правке, поэтому отменяется всё вместе.
use super::{
    EditorApp,
    object_desk::on_frame,
    surface_desk::surfaces_here,
    tracking_desk::{NO_FILE, NewObject, Purpose, order_in},
};
use crate::model::simulation::ParticlePreset;
use crate::{
    editor::{CommandOutcome, DocumentRevision, EditorCommand},
    engine::{face_finding::FaceFinding, to_media_time},
    library::CreativeEntry,
    model::{
        clip_style::ClipStyle,
        ids::{ClipId, EffectId},
        mask::{ClueSide, MaskVector},
        project::{Follower, LaidArea, LinkPolicy, PictureSpot, Project, SourceEdit, TrackFor},
        settings::FrameSize,
        time::Time,
        tracking::{Corners, Outline, WhenHidden},
    },
    state::{
        aim::{Aim, Cargo, FoundFace, Hand},
        client_view::Seat,
        last_choice::ChoiceTurn,
        object_search::{ObjectsHere, PickedObject, Pointing},
        surface_search::SurfacePhase,
    },
    workspace::{DropPlace, TrackingSettings},
};
use media_engine::{
    cutouts::{Clue, Hint, Side},
    faces::FaceOrder,
    facets::Study,
};

const NOTHING_FLAT: &str = "No flat surface here, so it stays where you dropped it.";
/// Сеть обводит лицо от бровей до подбородка, а титр не должен лечь на лоб и волосы. Доля высоты рамки.
const FOREHEAD: f32 = 0.35;

/// Чем кончилось дописывание прежней правки.
pub(super) struct Completed {
    /// `None` — отказ, и причина уже на экране.
    pub outcome: Option<CommandOutcome>,
    /// Версия, до которой дописанная правка остаётся последней.
    pub since: DocumentRevision,
}

/// Что встало в монтаж после броска.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Dropped {
    Clip(ClipId),
    /// Эффект на клипе, который уже был.
    Effect {
        clip: ClipId,
        effect: EffectId,
    },
}

/// Брошенное, цель которого ещё ищут.
#[derive(Clone)]
pub(super) struct Pending {
    pub(super) dropped: Dropped,
    pub(super) hand: Hand,
    /// На каком кадре монтажа целились: плеер могли уже увести.
    pub(super) moment: Time,
    /// Ревизия, до которой бросок — последняя правка.
    pub(super) since: DocumentRevision,
    /// Куда бросили: в какой ветке, монтаже, виде и формате. Рука целилась в этот кадр, что бы ни открыли с тех пор.
    pub(super) seat: Seat,
    /// На каком ходу выбора бросили.
    pub(super) asked: ChoiceTurn,
}

/// Предмет, путь которого пора искать.
pub(super) struct Quarry {
    pub(super) follower: Follower,
    pub(super) name: &'static str,
    pub(super) outline: Outline,
    /// Углы поверхности на картинке, если кладут на неё.
    pub(super) surface: Option<Corners>,
    pub(super) when_hidden: WhenHidden,
}

pub(super) struct AimDesk {
    finder: Box<dyn FaceFinding>,
    pub(super) pending: Option<Pending>,
    /// Последний вопрос о предмете.
    asked: Option<(Pointing, Hint)>,
    /// Проверено ли в этот заход, какие сети лежат на диске.
    knows_networks: bool,
}

impl AimDesk {
    pub(super) fn new(finder: Box<dyn FaceFinding>) -> Self {
        Self {
            finder,
            pending: None,
            asked: None,
            knows_networks: false,
        }
    }

    pub(super) fn forget_project(&mut self) {
        self.pending = None;
    }
}

/// За чем поедет брошенное.
struct Goal {
    name: &'static str,
    outline: Outline,
    /// Углы поверхности на картинке, если кладут на неё.
    surface: Option<Corners>,
    /// Где цель на кадре проекта и как встать рядом. На поверхность клип ложится сам.
    beside: Option<Beside>,
}

#[derive(Clone, Copy)]
struct Beside {
    target: Bounds,
    place: DropPlace,
    /// Просвет до титра в долях его высоты.
    gap: f32,
    /// Во сколько раз клип больше лица, которое закрывает. `None` — цель не лицо, закрывать её не надо.
    cover: Option<f32>,
}

/// Прямоугольник в пикселях проекта от середины кадра.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Bounds {
    first: MaskVector,
    last: MaskVector,
}

impl Bounds {
    /// `None` — точек нет.
    fn around(points: impl IntoIterator<Item = MaskVector>) -> Option<Self> {
        points.into_iter().fold(None, |known, at| {
            let known = known.unwrap_or(Self {
                first: at,
                last: at,
            });
            Some(Self {
                first: MaskVector::new(known.first.x.min(at.x), known.first.y.min(at.y)),
                last: MaskVector::new(known.last.x.max(at.x), known.last.y.max(at.y)),
            })
        })
    }

    fn middle(self) -> MaskVector {
        self.first.plus(self.last).times(0.5)
    }

    fn size(self) -> MaskVector {
        self.last.minus(self.first)
    }
}

impl EditorApp {
    /// Занят ли кадр броском: тогда маски и слежение его не трогают.
    pub(super) const fn is_aiming(&self) -> bool {
        self.aim.pending.is_some() || self.state.aim.hand().is_some()
    }

    /// Раз в кадр: ищет цели под рукой, ставит брошенное и пускает его следом.
    pub(super) fn follow_aim(&mut self) {
        let settings = &self.workspace.settings().tracking;
        self.state.aim.prefers_surfaces = settings.prefers_surfaces;
        if let Some(hand) = self.state.aim.take_released() {
            match hand.cargo {
                Cargo::Effect(entry) => self.drop_effect(entry, hand),
                Cargo::Text(_) | Cargo::Picture(_) => self.drop_clip(hand),
            }
        }
        let seat = self.aim.pending.as_ref().map(|pending| pending.seat);
        let document = match self
            .controller
            .read_from(seat.unwrap_or_else(|| self.controller.seat()))
        {
            Ok(document) => document,
            Err(_) => {
                // Ветку, вид или формат, в который бросили, убрали: кадра, где искать, больше нет.
                self.aim.pending = None;
                return;
            }
        };
        // Бросок отменили раньше, чем нашли цель.
        let is_alive = |pending: &Pending| match pending.dropped {
            Dropped::Clip(clip) => document.clip(clip).is_some(),
            Dropped::Effect { clip, effect } => document
                .clip(clip)
                .is_some_and(|clip| clip.effects().instance(effect).is_some()),
        };
        if !self.aim.pending.as_ref().is_none_or(is_alive) {
            self.aim.pending = None;
        }
        let wish = match (&self.aim.pending, self.state.aim.hand()) {
            (Some(pending), _) => Some((pending.moment, pending.hand)),
            // Под едущим плеером картинка всё время новая.
            (None, Some(hand)) if !self.state.player.is_playing() => {
                Some((self.shown_moment(), hand))
            }
            (None, _) => None,
        };
        let spot = wish.and_then(|(moment, hand)| self.spot_under(&document, moment, &hand));
        let (Some((_, hand)), Some(spot)) = (wish, spot) else {
            self.aim.pending = None;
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
            self.tracking_network.look_at_disk();
            self.look_for_object_networks();
            self.aim.knows_networks = true;
        }
        self.look_for_faces(&spot);
        match hand.aim {
            Aim::Things => self.look_for_object(&spot, hand.at),
            Aim::Surface => self.look_for_surface(&spot, hand.at),
            Aim::Nothing => {}
        }
        if let Some(pending) = self.aim.pending.clone()
            && !self.controller.gesture_active()
            // Из другого монтажа брошенного не видно: оно подождёт возвращения.
            && self.controller.seat().sees_montage_of(pending.seat)
        {
            match pending.dropped {
                Dropped::Clip(clip) => self.settle(clip, &pending, &spot),
                Dropped::Effect { clip, effect } => {
                    self.settle_effect(clip, effect, &pending, &spot);
                }
            }
        }
    }

    /// Картинка, на которой ищут цель.
    fn spot_under(&self, document: &Project, moment: Time, hand: &Hand) -> Option<PictureSpot> {
        let dropped = self.aim.pending.as_ref().map(|pending| pending.dropped);
        if matches!(hand.cargo, Cargo::Effect(_)) {
            // Эффект меняет тот самый клип, что под рукой, даже если искать на нём нечего.
            let clip = match dropped {
                Some(Dropped::Effect { clip, .. }) => Some(clip),
                _ => document.picture_under(moment, hand.at, self.controller.knowledge()),
            }?;
            let is_moving = document.is_trackable(document.clip(clip)?);
            return document
                .own_picture(clip, moment, self.controller.knowledge())
                .filter(|_| is_moving);
        }
        let mut spots = document.pictures_shown(moment, self.controller.knowledge());
        // Только что брошенное лежит выше всех, но целились не в него.
        spots.retain(|spot| Some(Dropped::Clip(spot.clip)) != dropped);
        // Мимо всех картинок — верхняя: лица на ней видно и издалека.
        let under = spots
            .iter()
            .position(|spot| spot.on_picture(hand.at).is_some());
        (!spots.is_empty()).then(|| spots.swap_remove(under.unwrap_or(0)))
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
        // Стена и небо тоже получают силуэт, но целятся не в них.
        let settings = &self.workspace.settings().tracking;
        let is_thing = |number: usize| {
            let silhouette = &answer.found[number].silhouette;
            let sides = silhouette.extent().zip(silhouette.bounds());
            sides.is_some_and(|(extent, sides)| !settings.is_background(extent.area, sides))
        };
        let things: Vec<usize> = (0..answer.found.len()).filter(|it| is_thing(*it)).collect();
        let likely = things.iter().rposition(|it| *it <= answer.likely);
        let found = things.iter().map(|it| on_frame(&answer.found[*it], spot));
        search.answer(Some(ObjectsHere {
            asked,
            found: found.collect(),
            likely: likely.unwrap_or(0),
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
        let since = self.controller.revision();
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
        let seat = self.controller.seat();
        let since = self.stand(clip, (since, seat), moment, |area| Stand {
            middle: hand.at,
            scale: if matches!(hand.cargo, Cargo::Picture(_)) {
                share
            } else {
                1.0
            },
            area,
        });
        if hand.aim == Aim::Nothing {
            return;
        }
        self.wait_for_target(Pending {
            dropped: Dropped::Clip(clip),
            hand,
            moment,
            since,
            seat,
            asked: self.turn_of_request(),
        });
    }

    /// Бросок ждёт, пока о его точке всё узнают.
    pub(super) fn wait_for_target(&mut self, pending: Pending) {
        let aim = &mut self.state.aim;
        let hand = Pointing {
            at: pending.hand.at,
            side: ClueSide::Object,
        };
        aim.objects.pick(hand, pending.asked);
        aim.surfaces.pick(pending.hand.at);
        self.aim.pending = Some(pending);
    }

    /// Ставит клип на кадр места `seat`, дописывая последнюю правку. Отдаёт ревизию, до которой она последняя.
    fn stand(
        &mut self,
        clip: ClipId,
        (since, seat): (DocumentRevision, Seat),
        at: Time,
        stand: impl FnOnce(LaidArea) -> Stand,
    ) -> DocumentRevision {
        let Ok(document) = self.controller.read_from(seat) else {
            return since;
        };
        let style = document.clip(clip).map(|it| it.style().clone());
        let area = self.laid_area_in(&document, clip, at);
        let (Some(area), Some(style)) = (area, style) else {
            return since;
        };
        // Шаблон приходит уже нужного размера, поэтому рост считают от того, какой клип есть.
        let own = style.scale / 100.0;
        let seen = LaidArea {
            center: area.center.times(own),
            size: area.size.times(own),
        };
        let edits = stand(seen).worn_by(style.clone()).edits_since(&style);
        let command = EditorCommand::EditClipStyle { clip, edits };
        self.complete(since, seat, command).since
    }

    /// Дописывает правку, сделанную в месте `seat` к версии `since`.
    pub(super) fn complete(
        &mut self,
        since: DocumentRevision,
        seat: Seat,
        command: EditorCommand,
    ) -> Completed {
        let was_last = self.controller.revision() == since;
        let outcome = self.complete_command(since, seat, command);
        // Если между ними была чужая правка, эта уже сама по себе и чужую за собой не тянет.
        let since = if was_last {
            self.controller.revision()
        } else {
            since
        };
        Completed { outcome, since }
    }

    /// Решает судьбу брошенного, когда о его месте всё известно.
    fn settle(&mut self, clip: ClipId, pending: &Pending, spot: &PictureSpot) {
        let goal = match pending.hand.aim {
            Aim::Nothing => Some(None),
            Aim::Surface => self.surface_goal(spot),
            Aim::Things => self.thing_goal(spot, pending.hand.at),
        };
        // Ответа ещё нет.
        let Some(goal) = goal else { return };
        self.aim.pending = None;
        if let Some(goal) = goal {
            self.follow_goal(clip, pending, spot, goal);
        } else if pending.hand.aim == Aim::Surface {
            self.state.notify(NOTHING_FLAT);
        }
    }

    /// Снаружи `None` — ответа ещё ждут, внутри — под рукой ничего нет.
    fn surface_goal(&mut self, spot: &PictureSpot) -> Option<Option<Goal>> {
        let search = &mut self.state.aim.surfaces;
        if matches!(search.phase, SurfacePhase::Off | SurfacePhase::Failed) {
            return Some(None);
        }
        let surface = search.take_picked()?;
        Some(surface.and_then(|surface| {
            Some(Goal {
                name: "Surface",
                outline: spot.outline_of(surface.on_picture)?,
                surface: Some(surface.on_picture),
                beside: None,
            })
        }))
    }

    fn thing_goal(&mut self, spot: &PictureSpot, at: MaskVector) -> Option<Option<Goal>> {
        let settings: &TrackingSettings = &self.workspace.settings().tracking;
        let (on_face, on_object) = (settings.title_on_face, settings.title_on_object);
        let (gap, cover) = (settings.gap(), settings.cover());
        let aim = &mut self.state.aim;
        if matches!(aim.faces_phase, SurfacePhase::Looking { .. }) {
            return None;
        }
        if let Some(face) = aim.face_at(at) {
            let mut target = Bounds::around(face.on_frame.0)?;
            target.first.y -= target.size().y * FOREHEAD;
            let outline = spot.outline_of(face.on_picture);
            return Some(outline.map(|outline| Goal {
                name: "Face",
                outline,
                surface: None,
                beside: Some(Beside {
                    target,
                    place: on_face,
                    gap,
                    cover: Some(cover),
                }),
            }));
        }
        let search = &mut aim.objects;
        if matches!(search.phase, SurfacePhase::Off | SurfacePhase::Failed) {
            return Some(None);
        }
        let shown = search.current().cloned();
        let picked = search.take_picked()?;
        let object = shown.filter(|_| matches!(picked, PickedObject::Point(..)));
        Some(object.and_then(|object| {
            let points = || object.outline.iter().flatten().copied();
            let shares = points().map(|point| spot.share_near(point));
            let shares = Bounds::around(shares.map(|[x, y]| MaskVector::new(x, y)))?;
            let (first, size) = (shares.first, shares.size());
            let on_picture = spot.corners_of([first.x, first.y], [size.x, size.y]);
            Some(Goal {
                name: "Object",
                outline: spot.outline_of(on_picture)?,
                surface: None,
                beside: Some(Beside {
                    target: Bounds::around(points())?,
                    place: on_object,
                    gap,
                    cover: None,
                }),
            })
        }))
    }

    /// Ставит брошенное рядом с целью и заказывает её путь.
    fn follow_goal(&mut self, clip: ClipId, pending: &Pending, spot: &PictureSpot, goal: Goal) {
        let mut since = pending.since;
        // Фигура остаётся там, куда её бросили: ею обводят и закрывают. Титр у лица встаёт рядом.
        let keeps_place = matches!(
            pending.hand.cargo,
            Cargo::Text(
                CreativeEntry::Shape(_) | CreativeEntry::Particles(_) | CreativeEntry::World(_)
            )
        );
        if let Some(beside) = goal.beside.filter(|_| !keeps_place) {
            let Ok(document) = self.controller.read_from(pending.seat) else {
                return;
            };
            let frame = document.settings().frame_size();
            since = self.stand(clip, (since, pending.seat), pending.moment, |area| {
                if matches!(pending.hand.cargo, Cargo::Picture(_)) {
                    picture_over(beside, area, pending.hand.at)
                } else {
                    title_beside(beside, area, pending.hand.at, frame)
                }
            });
        }
        let quarry = Quarry {
            follower: Follower::Clip(clip),
            name: goal.name,
            outline: goal.outline,
            surface: goal.surface,
            when_hidden: WhenHidden::default(),
        };
        self.chase(quarry, spot, pending, since);
    }

    /// Заказывает путь предмета, на который бросили `pending`. Найденное допишется к правке `since`.
    pub(super) fn chase(
        &mut self,
        quarry: Quarry,
        spot: &PictureSpot,
        pending: &Pending,
        since: DocumentRevision,
    ) {
        let Ok(document) = self.controller.read_from(pending.seat) else {
            return;
        };
        let subject = TrackFor::Follower(quarry.follower);
        let recognition = self
            .tracking_network
            .recognition(&self.workspace.settings().tracking);
        let place = document.place_on(subject, spot, quarry.outline);
        let order =
            place.and_then(|place| Some((place, order_in(&document, &place, recognition)?)));
        let Some((place, order)) = order else {
            self.state.notify(NO_FILE);
            return;
        };
        let object = NewObject {
            subject,
            seen_from: pending.seat,
            at: pending.moment,
            place,
            name: self.free_name(&document, quarry.name),
            surface: quarry.surface,
            completes: Some(since),
            when_hidden: quarry.when_hidden,
            asked: pending.asked,
        };
        self.tracking.start(order, Purpose::New(object));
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

/// Где и каким встанет клип, который своим нынешним размером занимает `area`.
struct Stand {
    middle: MaskVector,
    /// Во сколько раз он станет больше.
    scale: f32,
    area: LaidArea,
}

impl Stand {
    fn worn_by(&self, mut style: ClipStyle) -> ClipStyle {
        let own = style.scale / 100.0;
        style.grow(self.scale);
        // Точка вращения бывает не посередине клипа: куда встала середина, знает сам вид.
        let landed = style.on_frame(self.area.center.times(1.0 / own));
        let shift = self.middle.minus(landed);
        style.pos_x += shift.x;
        style.pos_y += shift.y;
        style
    }
}

/// Титр возле цели. Над ней не помещается — встаёт под ней, а совсем за край кадра не уходит.
fn title_beside(beside: Beside, area: LaidArea, dropped: MaskVector, frame: FrameSize) -> Stand {
    let Bounds { first, last } = beside.target;
    let half = area.size.times(0.5);
    let away = half.y + area.size.y * beside.gap;
    let edge = MaskVector::new(frame.width() as f32 / 2.0, frame.height() as f32 / 2.0);
    let middle = beside.target.middle().x;
    let above = MaskVector::new(middle, first.y - away);
    let below = MaskVector::new(middle, last.y + away);
    let fits = |at: MaskVector| at.y.abs() + half.y <= edge.y;
    let wanted = match beside.place {
        DropPlace::Dropped => dropped,
        DropPlace::Above if fits(above) || !fits(below) => above,
        DropPlace::Below if fits(below) || !fits(above) => below,
        DropPlace::Above => below,
        DropPlace::Below => above,
    };
    let kept = |at: f32, half: f32, edge: f32| {
        let room = (edge - half).max(0.0);
        at.clamp(-room, room)
    };
    let middle = match beside.place {
        DropPlace::Dropped => wanted,
        DropPlace::Above | DropPlace::Below => MaskVector::new(
            kept(wanted.x, half.x, edge.x),
            kept(wanted.y, half.y, edge.y),
        ),
    };
    Stand {
        middle,
        scale: 1.0,
        area,
    }
}

/// Картинка на лице закрывает его, а на предмете ложится там, где отпустили, и не больше самого предмета.
fn picture_over(beside: Beside, area: LaidArea, dropped: MaskVector) -> Stand {
    let target = beside.target.size();
    let ratios = [
        target.x / area.size.x.max(1.0),
        target.y / area.size.y.max(1.0),
    ];
    let (middle, scale) = match beside.cover {
        Some(cover) => (beside.target.middle(), ratios[0].max(ratios[1]) * cover),
        None => (dropped, ratios[0].min(ratios[1])),
    };
    Stand {
        middle,
        scale,
        area,
    }
}

#[cfg(test)]
#[path = "aim_desk_tests.rs"]
pub(super) mod tests;
