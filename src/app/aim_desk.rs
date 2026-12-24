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
use crate::{
    editor::{DocumentRevision, EditorAction, EditorCommand},
    engine::{face_finding::FaceFinding, to_media_time},
    model::{
        clip_style::ClipStyle,
        ids::ClipId,
        mask::{ClueSide, MaskVector},
        project::{Follower, LaidArea, LinkPolicy, PictureSpot, SourceEdit, TrackFor},
        settings::FrameSize,
        time::Time,
        tracking::{Corners, Outline},
    },
    state::{
        aim::{Aim, Cargo, FoundFace, Hand},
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

/// Брошенное, цель которого ещё ищут.
#[derive(Clone)]
struct Pending {
    clip: ClipId,
    cargo: Cargo,
    hand: Hand,
    /// На каком кадре монтажа целились: плеер могли уже увести.
    moment: Time,
    /// Ревизия, до которой бросок — последняя правка.
    since: DocumentRevision,
}

pub(super) struct AimDesk {
    finder: Box<dyn FaceFinding>,
    pending: Option<Pending>,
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
        if let Some((cargo, hand)) = self.state.aim.take_released() {
            self.drop_cargo(cargo, hand);
        }
        let document = self.controller.document();
        // Бросок отменили раньше, чем нашли цель.
        let is_alive = |pending: &Pending| document.clip(pending.clip).is_some();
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
        let spot = wish.and_then(|(moment, hand)| self.spot_under(moment, hand.at));
        let (Some((_, hand)), Some(spot)) = (wish, spot) else {
            self.aim.pending = None;
            self.aim.finder.look(None);
            self.aim.asked = None;
            self.aim.knows_networks = false;
            if self.state.aim.hand().is_none() {
                self.state.aim.rest();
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
        {
            self.settle(&pending, &spot);
        }
    }

    /// Картинка под рукой, а мимо всех — верхняя: лица на ней видно и издалека.
    fn spot_under(&self, moment: Time, at: MaskVector) -> Option<PictureSpot> {
        let mut spots = self.controller.document().pictures_shown(moment);
        // Только что брошенное лежит выше всех, но целились не в него.
        let own = self.aim.pending.as_ref().map(|pending| pending.clip);
        spots.retain(|spot| Some(spot.clip) != own);
        let under = spots.iter().position(|spot| spot.on_picture(at).is_some());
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

    /// Ставит брошенное на таймлайн и на картинку.
    fn drop_cargo(&mut self, cargo: Cargo, hand: Hand) {
        let moment = self.shown_moment();
        let has_picture = !self.controller.document().pictures_shown(moment).is_empty();
        let before = self.controller.revision();
        match cargo {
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
                self.apply_actions(vec![EditorAction::Command(command)]);
            }
        }
        let since = self.controller.revision();
        let document = self.controller.document();
        let placed = document.sole_subject(self.state.selection().clips());
        let Some(clip) = placed.map(|clip| clip.id()).filter(|_| since != before) else {
            return;
        };
        if !has_picture && matches!(cargo, Cargo::Picture(_)) {
            return;
        }
        let share = self.workspace.settings().tracking.dropped_size();
        let since = self.stand(clip, since, moment, |area| Stand {
            middle: hand.at,
            scale: match cargo {
                Cargo::Text(_) => 1.0,
                Cargo::Picture(_) => share,
            },
            area,
        });
        if hand.aim == Aim::Nothing {
            return;
        }
        let aim = &mut self.state.aim;
        aim.objects.pick(Pointing {
            at: hand.at,
            side: ClueSide::Object,
        });
        aim.surfaces.pick(hand.at);
        self.aim.pending = Some(Pending {
            clip,
            cargo,
            hand,
            moment,
            since,
        });
    }

    /// Ставит клип на кадр, дописывая последнюю правку. Отдаёт ревизию, до которой она последняя.
    fn stand(
        &mut self,
        clip: ClipId,
        since: DocumentRevision,
        at: Time,
        place: impl FnOnce(LaidArea) -> Stand,
    ) -> DocumentRevision {
        let style = self
            .controller
            .document()
            .clip(clip)
            .map(|it| it.style().clone());
        let (Some(area), Some(style)) = (self.laid_area(clip, at), style) else {
            return since;
        };
        let style = place(area).worn_by(style);
        let command = EditorCommand::SetClipStyle { clip, style };
        self.complete(since, command)
    }

    /// Дописывает правку `since`. Отдаёт ревизию, до которой она теперь последняя.
    fn complete(&mut self, since: DocumentRevision, command: EditorCommand) -> DocumentRevision {
        let was_last = self.controller.revision() == since;
        self.apply_actions(vec![EditorAction::Complete { since, command }]);
        // Если между ними была чужая правка, эта уже сама по себе и чужую за собой не тянет.
        if was_last {
            self.controller.revision()
        } else {
            since
        }
    }

    /// Решает судьбу брошенного, когда о его месте всё известно.
    fn settle(&mut self, pending: &Pending, spot: &PictureSpot) {
        let goal = match pending.hand.aim {
            Aim::Nothing => Some(None),
            Aim::Surface => self.surface_goal(spot),
            Aim::Things => self.thing_goal(spot, pending.hand.at),
        };
        // Ответа ещё нет.
        let Some(goal) = goal else { return };
        self.aim.pending = None;
        if let Some(goal) = goal {
            self.follow_goal(pending, spot, goal);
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
    fn follow_goal(&mut self, pending: &Pending, spot: &PictureSpot, goal: Goal) {
        let mut since = pending.since;
        if let Some(beside) = goal.beside {
            let frame = self.controller.document().settings().frame_size();
            since = self.stand(pending.clip, since, pending.moment, |area| {
                match pending.cargo {
                    Cargo::Text(_) => title_beside(beside, area, pending.hand.at, frame),
                    Cargo::Picture(_) => picture_over(beside, area, pending.hand.at),
                }
            });
        }
        let document = self.controller.document();
        let subject = TrackFor::Follower(Follower::Clip(pending.clip));
        let recognition = self
            .tracking_network
            .recognition(&self.workspace.settings().tracking);
        let place = document.place_on(subject, spot, goal.outline);
        let order = place.and_then(|place| Some((place, order_in(document, &place, recognition)?)));
        let Some((place, order)) = order else {
            self.state.notify(NO_FILE);
            return;
        };
        let object = NewObject {
            subject,
            sequence: document.open_sequence(),
            at: pending.moment,
            place,
            name: self.free_name(document, goal.name),
            surface: goal.surface,
            completes: Some(since),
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

/// Где и каким встанет клип, нетронутая картинка которого занимает `area`.
struct Stand {
    middle: MaskVector,
    /// Во сколько раз он станет больше.
    scale: f32,
    area: LaidArea,
}

impl Stand {
    fn worn_by(&self, style: ClipStyle) -> ClipStyle {
        let corner = self.middle.minus(self.area.center.times(self.scale));
        ClipStyle {
            pos_x: corner.x,
            pos_y: corner.y,
            scale: self.scale * 100.0,
            scale_y: self.scale * 100.0,
            ..style
        }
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
mod tests;
