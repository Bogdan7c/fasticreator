//! Где в кадре проекта предмет, за которым едут клип и его маски.
//!
//! Предмет принадлежит файлу, а не клипу. Поэтому титр спрашивает не «где клип, к которому меня
//! прикрепили», а «какой клип сейчас показывает этот предмет»: ролик можно разрезать, вырезать из
//! него паузы и переставить куски — титр останется при предмете.
use super::{Clip, ClipMotion, Project, Track};
use crate::model::{
    belonging::{Hitch, Stance},
    clip_style::ClipStyle,
    creative::EffectStack,
    ids::{ClipId, MediaId, ObjectId},
    knowledge::{Knowledge, Seen, SeenBodies},
    mask::{Mask, MaskAnchor, MaskLook, MaskPlane, MaskStack, MaskVector},
    media::MediaKind,
    motion::{self, Actor, PosedLook, Shift, Subject},
    settings::{FrameSize, ProjectSettings},
    shape::{EndShifts, LineEnd},
    steadiness::SteadyPicture,
    time::{TICKS_PER_SECOND, Time, TimeRange},
    tracking::{
        Absence, Carry, Corners, Follow, Pose, Sight, SurfaceSight, TrackedObject, Trust,
        WhenHidden, flattened, projected,
    },
};
use projection::Projection;
use std::sync::Arc;

/// Клип с предметом, до которого дальше этого, на привязанное не влияет.
const NEARBY: Time = Time::from_ticks(TICKS_PER_SECOND);
/// За сколько привязанное гаснет перед тем, как предмет скроется, и загорается после. Это время
/// монтажа: замедленный клип не должен растягивать исчезновение.
const FADE: Time = Time::from_ticks(TICKS_PER_SECOND / 5);

/// Поверхность предмета во всех кадрах, где его искали.
#[derive(Debug, Clone, PartialEq)]
pub struct WatchedSurface {
    pub source: MediaId,
    pub frames: Vec<WatchedFrame>,
}

/// Где поверхность в одном кадре файла, в долях ширины его картинки.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WatchedFrame {
    pub from: Time,
    pub corners: Corners,
    /// Поверхность видна, и наклон подтверждён.
    pub is_sure: bool,
}

/// Клип, который показывает предмет.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Stage {
    /// Без эффектов и масок: месту предмета они безразличны.
    pub(super) clip: Clip,
    /// Клип с предметом и сам может за чем-нибудь ехать.
    pub(super) sights: ClipSights,
}

essence::essence! {
    struct Stage { clip, sights }
}

/// Другой клип вместе со всем, от чего зависит его место. Разрезанный — кусками по порядку времени.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct PiecesView {
    pieces: Vec<Stage>,
}

essence::essence! {
    struct PiecesView { pieces }
}

impl PiecesView {
    /// Кусок, который виден в момент `at`, а за краями клипа — ближайший.
    pub(super) fn piece_at(&self, at: Time) -> Option<&Stage> {
        let away = |stage: &&Stage| {
            let before = stage.clip.start().ticks() - at.ticks();
            before.max(at.ticks() - stage.clip.end().ticks() + 1).max(0)
        };
        self.pieces.iter().min_by_key(away)
    }
}

/// Концы линии, уехавшие за своими предметами.
#[derive(Debug, Clone, PartialEq)]
pub struct HeldEnds {
    pub shifts: EndShifts,
    /// Насколько видно линию: предмет одного из концов мог скрыться.
    pub presence: f32,
}

/// Все клипы рядом с привязанным, где предмет виден. Ближний слой стоит раньше.
#[derive(Debug, Clone, PartialEq)]
struct ObjectView {
    object: Arc<TrackedObject>,
    /// Ширина картинки файла в кадре проекта, пока клип не тронут.
    picture_width: f32,
    stages: Vec<Stage>,
    /// Предмет показывает сам владелец масок. Тогда за краями клипа, в переходе, предмет виден.
    is_own: bool,
}

essence::essence! {
    struct ObjectView { object, picture_width, stages, is_own }
}

/// Предметы, за которыми едут один клип и его маски. Считается один раз на правку документа, а
/// спрашивают на каждый кадр.
#[derive(Debug, Clone, PartialEq)]
pub struct ClipSights {
    carrier: Option<Arc<ObjectView>>,
    masks: Vec<Arc<ObjectView>>,
    /// Клип, которому этот принадлежит.
    parent: Option<Arc<PiecesView>>,
    /// Клип, за которым этот стоит в ряду.
    pub(super) neighbour: Option<Arc<PiecesView>>,
    /// Титры, которые фигура облегает.
    pub(super) wrapped: Vec<Arc<PiecesView>>,
    /// Фигура, по которой стоят копии клипа.
    pub(super) guide: Option<Arc<PiecesView>>,
    /// Клип, с которого летят частицы этого.
    pub(super) source: Option<Arc<PiecesView>>,
    /// За чем едут концы линии: начало и конец.
    ends: [Option<Arc<ObjectView>>; 2],
    /// Клипы, за которые держатся концы верёвки или пружины.
    grips: [Option<Arc<PiecesView>>; 2],
    /// Куда стабилизация сдвигает картинку самого клипа.
    steady: Seen<SteadyPicture>,
    /// Кадр проекта: движения клипа меряются его долями.
    frame: FrameSize,
    /// Куда упал сам клип. `None` — он не падает.
    pub(super) bodies: Option<SeenBodies>,
}

essence::essence! {
    struct ClipSights {
        carrier, masks, parent, neighbour, wrapped, guide, source, ends, grips, steady, frame,
    }
    apart {
        bodies: "это уже ответ расчёта",
    }
}

/// Клип, которого нет: ни предметов, ни стабилизации.
impl Default for ClipSights {
    fn default() -> Self {
        Self {
            carrier: None,
            masks: Vec::new(),
            parent: None,
            neighbour: None,
            wrapped: Vec::new(),
            guide: None,
            source: None,
            ends: [None, None],
            grips: [None, None],
            steady: Seen::default(),
            frame: ProjectSettings::default().frame_size(),
            bodies: None,
        }
    }
}

impl ClipSights {
    /// Кадр проекта, в котором стоит клип.
    pub const fn frame(&self) -> FrameSize {
        self.frame
    }

    /// Клипы, по которым этот находит своё место.
    pub(super) fn stages_around(&self) -> impl Iterator<Item = &Stage> {
        let objects = self.masks.iter().chain(&self.carrier);
        let objects = objects.chain(self.ends.iter().flatten());
        let pieces = [&self.parent, &self.neighbour, &self.guide, &self.source];
        let pieces = pieces.into_iter().flatten().chain(&self.wrapped);
        let pieces = pieces.chain(self.grips.iter().flatten());
        objects
            .flat_map(|view| &view.stages)
            .chain(pieces.flat_map(|view| &view.pieces))
    }
}

impl Stage {
    /// Сколько тиков монтажа от момента `at` до ближайшего кадра, где предмета не видно. Ноль —
    /// его не видно уже сейчас, `None` — виден всегда.
    fn ticks_to_absence(
        &self,
        mut absences: impl Iterator<Item = Absence>,
        at: Time,
    ) -> Option<i64> {
        let source = self.clip.frame_moment_at(at);
        if self.clip.motion() == ClipMotion::Hold {
            // Стоп-кадр: предмет на нём либо есть всё время, либо его нет.
            let is_absent = absences.any(|absence| {
                absence.from <= source && absence.until.is_none_or(|until| source < until)
            });
            return is_absent.then_some(0);
        }
        // Скорость клипа и ход назад уже учтены в пересчёте на время монтажа.
        let away_from = |moment: Time| {
            let shown_at = self.clip.timeline_time_of(moment);
            shown_at.ticks().saturating_sub(at.ticks()).saturating_abs()
        };
        let distances = absences.map(|absence| match absence.until {
            _ if source < absence.from => away_from(absence.from),
            Some(until) if source >= until => away_from(until),
            Some(_) | None => 0,
        });
        distances.min()
    }
}

/// Насколько видно привязанное, когда до исчезновения предмета осталось столько тиков монтажа.
/// Гаснет оно заранее, чтобы к исчезновению предмета уже ничего не висело.
fn presence_beyond(ticks: i64) -> f32 {
    (ticks as f32 / FADE.ticks() as f32).clamp(0.0, 1.0)
}

impl ObjectView {
    /// Предмет в кадре проекта в момент монтажа `at`. `None` — рядом его никто не показывает.
    fn sight_at(&self, at: Time, smoothing: f32, hidden: WhenHidden) -> Option<Sight> {
        let away = |stage: &Stage| {
            let (start, end) = (stage.clip.start(), stage.clip.end());
            let before = start.ticks() - at.ticks();
            before.max(at.ticks() - end.ticks() + 1).max(0)
        };
        let stage = self.stages.iter().min_by_key(|stage| away(stage))?;
        let source = stage.clip.frame_moment_at(at);
        let path = self.object.path();
        let picture = stage.clip.picture_at(at, &stage.sights, self.picture_width);
        // Сначала каждый кадр выправляется, потом путь сглаживается. Наоборот нельзя: сглаженный
        // путь тряски уже не знает, и поправка стабилизации сама трясла бы привязанное.
        let pose = path.shown_as(source, smoothing, hidden, |point| {
            picture.steadied_pose(point.from, &point.pose)
        });
        let corners = path.shown_as(source, smoothing, hidden, |point| {
            let surface = point.surface;
            surface.map(|corner| picture.steadied(point.from, corner))
        });
        let picture = picture.on_steadied();
        let mut sight = Sight {
            pose: picture.pose_to_frame(&pose),
            surface: SurfaceSight {
                outline: self.object.outline().corners(),
                fitted: self.object.surface().at(source),
                main: self.object.surface().main().map(|key| key.corners),
                shown: picture.corners_to_frame(corners),
            },
            presence: 1.0,
            moment: path.frame_from(source),
        };
        if hidden == WhenHidden::Fade {
            let left = stage.ticks_to_absence(path.absences(), at);
            sight.presence = left.map_or(1.0, presence_beyond);
            if !self.is_own && away(stage) > 0 {
                // Клип с предметом кончился: подпись под чужой картинкой ни к чему.
                let left = FADE.ticks() - away(stage);
                sight.presence = sight.presence.min(presence_beyond(left));
            }
        }
        Some(sight)
    }
}

/// Картинка файла на экране: перевод её долей в кадр проекта и обратно.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct ShownPicture {
    /// Ширина картинки в кадре проекта, пока клип не тронут.
    width: f32,
    plane: MaskPlane,
    /// Клип и сам может лежать на чьей-то поверхности.
    laid: Projection,
    /// Стабилизация и момент файла: до всего остального кадр ещё и выправлен.
    steady: Option<(SteadyPicture, Time)>,
}

impl ShownPicture {
    /// То же, но отсчёт на самой выправленной картинке, а не на снятой.
    fn on_steadied(self) -> Self {
        Self {
            steady: None,
            ..self
        }
    }

    /// Точка картинки, снятой в момент файла `moment`, на выправленной. В ширинах картинки.
    fn steadied(&self, moment: Time, point: MaskVector) -> MaskVector {
        self.steady
            .as_ref()
            .map_or(point, |(steady, _)| steady.path().place(moment, point))
    }

    /// То же для положения предмета целиком.
    fn steadied_pose(&self, moment: Time, pose: &Pose) -> Pose {
        let (growth, angle) = self
            .steady
            .as_ref()
            .map_or((1.0, 0.0), |(steady, _)| steady.path().turn(moment));
        Pose {
            place: self.steadied(moment, pose.place),
            scale: pose.scale * growth,
            rotation: pose.rotation + angle,
        }
    }

    /// Момент файла, который сейчас на экране. Без стабилизации он ни на что не влияет.
    fn moment(&self) -> Time {
        self.steady.as_ref().map_or(Time::ZERO, |(_, at)| *at)
    }

    /// И обратно.
    fn filmed(&self, point: MaskVector) -> MaskVector {
        self.steady
            .as_ref()
            .map_or(point, |(steady, at)| steady.path().origin(*at, point))
    }

    /// Во сколько раз выправленный кадр крупнее снятого и на сколько повёрнут.
    fn turn(&self) -> (f32, f32) {
        self.steady
            .as_ref()
            .map_or((1.0, 0.0), |(steady, at)| steady.path().turn(*at))
    }

    pub(super) fn pose_to_frame(&self, pose: &Pose) -> Pose {
        let steadied = self.steadied_pose(self.moment(), pose);
        let shown = self.plane.pose_to_frame(&Pose {
            place: steadied.place.times(self.width),
            ..steadied
        });
        carried(&self.laid, shown)
    }

    /// Положение из кадра проекта — в отсчёте самого клипа: в нём стоят приклеенные к клипу маски.
    pub(super) fn pose_on_clip(&self, pose: &Pose) -> Pose {
        let flat = self.laid.back().map_or(*pose, |back| carried(&back, *pose));
        self.plane.pose_on(&flat)
    }

    pub(super) fn pose_to_picture(&self, pose: &Pose) -> Pose {
        let own = self.pose_on_clip(pose);
        let (growth, angle) = self.turn();
        Pose {
            place: self.filmed(own.place.times(1.0 / self.width)),
            scale: own.scale / growth,
            rotation: own.rotation - angle,
        }
    }

    pub(super) fn corners_to_frame(&self, corners: Corners) -> Corners {
        corners.map(|corner| {
            let steadied = self.steadied(self.moment(), corner);
            let shown = self.plane.to_frame(steadied.times(self.width));
            projected(&self.laid, shown).unwrap_or(shown)
        })
    }

    pub(super) fn corners_to_picture(&self, corners: Corners) -> Option<Corners> {
        let back = self.laid.back()?;
        let mut is_whole = true;
        let own = corners.map(|corner| {
            let flat = projected(&back, corner);
            is_whole &= flat.is_some();
            let shown = self.plane.place_on(flat.unwrap_or(corner));
            self.filmed(shown.times(1.0 / self.width))
        });
        is_whole.then_some(own)
    }
}

/// Положение после перевода плоскости: наклон в нём не помещается, остаётся ближайшее плоское.
fn carried(by: &Projection, pose: Pose) -> Pose {
    flattened(by, pose.place).map_or(pose, |near| Pose {
        place: near.place,
        scale: pose.scale * near.scale,
        rotation: pose.rotation + near.rotation,
    })
}

impl Clip {
    /// Картинка файла этого клипа на экране. `width` — её ширина, пока клип не тронут.
    pub(super) fn picture_at(&self, at: Time, sights: &ClipSights, width: f32) -> ShownPicture {
        let look = self.shown_style_at(at, sights);
        ShownPicture {
            width,
            plane: MaskPlane::new(MaskAnchor::Clip, &look),
            laid: self.laid_at(at, sights),
            steady: sights
                .steady
                .get()
                .map(|steady| (steady.clone(), self.frame_moment_at(at))),
        }
    }

    /// Куда родитель увёл клип в момент `at`, без появления и ухода самого родителя. `None` — клип сам
    /// по себе или едет за предметом: место у него одно.
    pub(super) fn hitch_at(&self, at: Time, sights: &ClipSights) -> Option<Hitch> {
        self.hitch_by(sights, at, |parent, sights| {
            let style = parent.shown_style_at(at, sights);
            (Stance::of_style(&style), style.opacity / 100.0)
        })
    }

    /// Как стоял `parent`, когда к нему привязали этот клип или того, кому он принадлежит. `None` —
    /// клип с этим родителем не едет.
    pub(super) fn home_on<'a>(
        &'a self,
        parent: ClipId,
        at: Time,
        sights: &'a ClipSights,
    ) -> Option<&'a Stance> {
        if self.follow.is_some() {
            return None;
        }
        let own = self.belonging()?;
        if own.pieces.contains(&parent) {
            return Some(&own.home);
        }
        let above = sights.parent.as_ref()?.piece_at(at)?;
        above.clip.home_on(parent, at, &above.sights)
    }

    /// То же вместе с появлением и уходом родителя: так его рисует движок.
    fn posed_hitch_at(&self, at: Time, sights: &ClipSights) -> Option<Hitch> {
        self.hitch_by(sights, at, |parent, sights| {
            let look = parent.posed_look_at(at, sights);
            (Stance::of_look(&look), look.opacity)
        })
    }

    /// Тот, кому клип принадлежит. `None` — он сам по себе или едет за предметом.
    pub(super) fn parent_at<'a>(&self, at: Time, sights: &'a ClipSights) -> Option<&'a Stage> {
        if self.follow.is_some() {
            return None;
        }
        self.belonging()?;
        sights.parent.as_ref()?.piece_at(at)
    }

    fn hitch_by(
        &self,
        sights: &ClipSights,
        at: Time,
        stance: impl Fn(&Self, &ClipSights) -> (Stance, f32),
    ) -> Option<Hitch> {
        if self.follow.is_some() {
            return None;
        }
        let home = self.belonging()?.home;
        let parent = sights.parent.as_ref()?.piece_at(at)?;
        let (now, opacity) = stance(&parent.clip, &parent.sights);
        // Полупрозрачная плашка букв на себе не гасит, а группа гаснет вся.
        let presence = match (parent.clip.is_group(), parent.clip.enabled()) {
            (true, true) => opacity,
            (true, false) => 0.0,
            (false, _) => 1.0,
        };
        Some(Hitch::new(home, now, presence))
    }

    /// Предмет, за которым едет клип.
    pub fn follow(&self) -> Option<&Follow> {
        self.follow.as_ref()
    }

    /// Что привязка делает с клипом в момент `at`. `None` — клип стоит сам по себе.
    pub fn carry_at(&self, at: Time, sights: &ClipSights) -> Option<Carry> {
        let follow = self.follow.as_ref()?;
        let view = sights.carrier.as_ref()?;
        let sight = view.sight_at(at, follow.smoothing, follow.when_hidden)?;
        Some(follow.carry(&sight))
    }

    /// Что предмет делает с концом линии в момент `at`. `None` — конец стоит сам.
    pub fn end_carry_at(&self, end: LineEnd, at: Time, sights: &ClipSights) -> Option<Carry> {
        let follow = self.shape()?.tie(end)?;
        let view = sights.ends[end as usize].as_ref()?;
        let sight = view.sight_at(at, follow.smoothing, follow.when_hidden)?;
        Some(follow.carry(&sight))
    }

    /// Куда в точках клипа уехали концы линии. Предмет ходит по экрану, а концы заданы в самом
    /// клипе, поэтому его увеличение и поворот вычитаются.
    pub fn held_ends_at(&self, at: Time, sights: &ClipSights) -> HeldEnds {
        let mut held = HeldEnds {
            shifts: EndShifts::default(),
            presence: 1.0,
        };
        let Some(shape) = self.shape() else {
            return held;
        };
        for end in LineEnd::BOTH {
            let Some(carry) = self.end_carry_at(end, at, sights) else {
                continue;
            };
            let style = self.shown_style_at(at, sights);
            let own = shape.end_at(end, self.local_time(at));
            let shown = carry.show_place(style.on_frame(own));
            let place = style.untouched(shown);
            // Клип, сжатый в точку, места в себе не различает.
            if place.is_finite() {
                held.shifts.ends[end as usize] = place.minus(own);
            }
            held.presence = held.presence.min(carry.presence());
        }
        if self.tether().is_some() {
            let style = self.shown_style_at(at, sights);
            for end in LineEnd::BOTH {
                let shown = self.gripped_at(end as usize, at, sights);
                let place = shown.map(|shown| style.untouched(shown));
                if let Some(place) = place.filter(|place| place.is_finite()) {
                    let own = shape.end_at(end, self.local_time(at));
                    held.shifts.ends[end as usize] = place.minus(own);
                }
            }
            let ends = LineEnd::BOTH.map(|end| {
                let own = shape.end_at(end, self.local_time(at));
                own.plus(held.shifts.ends[end as usize])
            });
            held.shifts.course = self.limp_course(at, &style, ends, sights);
        }
        held
    }

    /// Где в кадре то, за что держится конец верёвки или пружины. `None` — он держится не за клип.
    fn gripped_at(&self, end: usize, at: Time, sights: &ClipSights) -> Option<MaskVector> {
        let grip = self.physics()?.grips()[end].as_ref()?;
        // Физика знает место точнее: клип мог распасться на буквы, и держатся за одну из них.
        let ends = sights.ask_bodies(self.id(), at, |bodies| bodies.ends_at(self.id(), at));
        if let Some(place) = ends.and_then(|ends| ends[end]) {
            return Some(place);
        }
        let held = sights.grips[end].as_ref()?.piece_at(at)?;
        let look = held.clip.posed_look_at(at, &held.sights);
        Some(look.on_frame(grip.spot))
    }

    /// Где в клипе должен стоять конец линии, чтобы в момент `at` его видели в кадре в `shown`.
    pub fn end_for_shown(
        &self,
        end: LineEnd,
        shown: MaskVector,
        at: Time,
        sights: &ClipSights,
    ) -> MaskVector {
        let carry = self.end_carry_at(end, at, sights);
        let place = carry.map_or(shown, |carry| carry.place_for_shown(shown));
        self.shown_style_at(at, sights).untouched(place)
    }

    /// Вид клипа на экране: ручки, ключи и движение предмета вместе. Наклон поверхности, если клип
    /// на ней лежит, добавляет [`Self::laid_at`].
    ///
    /// Движение, которое идёт всё время, сюда входит: рамка и маски едут вместе с картинкой. А
    /// появление и уход — нет: рамка стоит там, где клип будет стоять.
    pub fn shown_style_at(&self, at: Time, sights: &ClipSights) -> ClipStyle {
        self.show_knobs(self.evaluated_style_at(at), at, sights)
    }

    /// Каким в момент `at` на экране стал бы клип с ручками `own`.
    pub fn show_knobs(&self, own: ClipStyle, at: Time, sights: &ClipSights) -> ClipStyle {
        let own = self.lined_up(own, at, sights);
        let own = self.steady_shift_at(at, sights).apply(own);
        self.ridden(own, at, sights)
    }

    /// Что с клипом делают предмет и группа, которые его везут: сам он стоит нетронутым.
    pub(super) fn ride_at(&self, at: Time, sights: &ClipSights) -> ClipStyle {
        self.ridden(ClipStyle::default(), at, sights)
    }

    fn ridden(&self, own: ClipStyle, at: Time, sights: &ClipSights) -> ClipStyle {
        let own = match self.carry_at(at, sights) {
            Some(carry) => carry.show_style(&own),
            None => own,
        };
        match self.hitch_at(at, sights) {
            Some(hitch) => hitch.show_style(&own),
            None => own,
        }
    }

    /// Ставят ли клип на экране одни его ручки: ни предмета, ни движения сейчас нет.
    pub fn stands_by_knobs(&self, at: Time, sights: &ClipSights) -> bool {
        self.beside().is_none()
            && self.carry_at(at, sights).is_none()
            && self.hitch_at(at, sights).is_none()
            && self.steady_shift_at(at, sights).is_none()
    }

    /// Обратно к [`Self::shown_style_at`]: какие ручки поставят клип на экране так, как в `shown`.
    pub fn knobs_for_shown(&self, shown: &ClipStyle, at: Time, sights: &ClipSights) -> ClipStyle {
        let shown = self
            .hitch_at(at, sights)
            .map_or_else(|| shown.clone(), |hitch| hitch.knobs_for_style(shown));
        let own = self
            .carry_at(at, sights)
            .map_or_else(|| shown.clone(), |carry| carry.knobs_for_style(&shown));
        let own = self.steady_shift_at(at, sights).undo(own);
        self.out_of_line(own, at, sights)
    }

    /// Куда клип отклонили движения без начала и конца. Титр двигается внутри своей рамки.
    fn steady_shift_at(&self, at: Time, sights: &ClipSights) -> Shift {
        let subject = self.motion_subject();
        let subject = subject.filter(|subject| subject.is_picture());
        let pose = subject.map_or(motion::Pose::REST, |subject| {
            let local = self.local_time(at);
            self.motions().steady_pose_at(
                local,
                self.duration(),
                Actor::new(subject, sights.frame).among(self.crowd()),
            )
        });
        Shift::new(pose, sights.frame)
    }

    /// Вид клипа вместе со всеми движениями и с тем, куда его увела физика.
    pub fn posed_look_at(&self, at: Time, sights: &ClipSights) -> PosedLook {
        self.fallen(self.led_look_at(at, sights), at, sights)
    }

    /// То же, но упавший клип стоит там, где его отпустили: дальше его везёт видеокарта.
    pub(super) fn led_look_at(&self, at: Time, sights: &ClipSights) -> PosedLook {
        let subject = self.motion_subject();
        // Титр двигается внутри своей картинки, по частям.
        let subject = subject.filter(|subject| *subject != Subject::Letters);
        let pose = subject.map_or(motion::Pose::REST, |subject| {
            let local = self.local_time(at);
            self.motions().pose_at(
                local,
                self.duration(),
                Actor::new(subject, sights.frame).among(self.crowd()),
            )
        });
        // Дальше отпускания клип ведёт физика: ни ключи, ни тот, за кем он ехал, его больше не двигают.
        let led = self.led_until(at);
        let own = Shift::new(pose, sights.frame).place(self.lined_up(
            self.evaluated_style_at(led),
            led,
            sights,
        ));
        let own = ClipStyle {
            opacity: self.evaluated_style_at(at).opacity,
            ..own
        };
        let shown = self
            .carry_at(led, sights)
            .map_or_else(|| own.clone(), |carry| carry.show_style(&own));
        let look = PosedLook::new(shown, pose);
        match self.posed_hitch_at(led, sights) {
            Some(hitch) => hitch.show_look(look),
            None => look,
        }
    }

    /// Как клип, уже поставленный своими ручками, ложится на поверхность предмета. Без привязки к
    /// поверхности кадр остаётся как есть.
    pub fn laid_at(&self, at: Time, sights: &ClipSights) -> Projection {
        if let Some(carry) = self.carry_at(at, sights) {
            return carry.laid();
        }
        // Плашка лежит на стене — и всё, что ей принадлежит, лежит там же.
        let parent = self.belonging().and(sights.parent.as_ref());
        parent
            .and_then(|parent| parent.piece_at(at))
            .map_or(Projection::STILL, |parent| {
                parent.clip.laid_at(at, &parent.sights)
            })
    }

    /// Поверхность, на которой клип лежит, во всех кадрах файла: по ней узнают, что проходит перед
    /// ней. `None` — клип об этом не просил.
    pub fn surface_to_watch(&self, sights: &ClipSights) -> Option<WatchedSurface> {
        self.follow.filter(|follow| follow.watches_surface())?;
        let object = &sights.carrier.as_ref()?.object;
        let outline = object.outline().corners();
        let points = object.path().points().iter();
        let frames = points.map(|point| {
            let sight = SurfaceSight {
                outline,
                fitted: object.surface().at(point.from),
                main: None,
                shown: point.surface,
            };
            WatchedFrame {
                from: point.from,
                corners: sight.corners().unwrap_or(point.surface),
                is_sure: point.trust == Trust::Sure && point.is_surface_sure,
            }
        });
        Some(WatchedSurface {
            source: object.source(),
            frames: frames.collect(),
        })
    }

    /// Что привязка делает с маской в момент `at`.
    pub fn mask_carry_at(&self, mask: &Mask, at: Time, sights: &ClipSights) -> Option<Carry> {
        let follow = mask.follow()?;
        let mut views = sights.masks.iter();
        let view = views.find(|view| view.object.id() == follow.object)?;
        let mut sight = view.sight_at(at, follow.smoothing, follow.when_hidden)?;
        // Маска на кадре стоит на самом экране, а маска на клипе — на его картинке вместе с
        // наклоном, если клип лежит на чьей-то поверхности.
        if mask.settings().anchor == MaskAnchor::Clip {
            // Маска рисуется на уже выправленной картинке: возвращать её к снятой нельзя.
            let picture = self.picture_at(at, sights, 1.0).on_steadied();
            sight.pose = picture.pose_to_picture(&sight.pose);
            let corners = picture.corners_to_picture(sight.surface.shown);
            sight.surface.shown = corners.unwrap_or(sight.surface.shown);
        }
        Some(follow.carry(&sight))
    }

    /// Вид маски в момент монтажа `at` вместе с движением предмета.
    pub fn shown_mask_at(&self, mask: &Mask, at: Time, sights: &ClipSights) -> MaskLook {
        let own = mask.look_at(self.local_time(at));
        match self.mask_carry_at(mask, at, sights) {
            Some(carry) => carry.show_mask(own),
            None => own,
        }
    }
}

/// Среди чего ищут соседей клипа и что об этом посчитано.
#[derive(Clone, Copy)]
struct Around<'a> {
    tracks: &'a [Track],
    knowledge: &'a Knowledge,
}

impl Project {
    /// Предметы, за которыми едет клип открытого монтажа.
    pub fn sights_of(&self, clip: super::ClipId, knowledge: &Knowledge) -> ClipSights {
        self.clip(clip)
            .map(|clip| self.sights_among(self.tracks(), clip, knowledge))
            .unwrap_or_default()
    }

    /// Кадр монтажа с дорожками `tracks`. Открытый монтаж бывает показан в другом формате, а вложенные живут в
    /// кадре материала.
    pub fn frame_of(&self, tracks: &[Track]) -> FrameSize {
        if std::ptr::eq(tracks, self.tracks()) {
            self.settings().frame_size()
        } else {
            self.settings().material_frame()
        }
    }

    /// То же для клипа любого монтажа: `tracks` — дорожки, среди которых он стоит.
    pub fn sights_among(&self, tracks: &[Track], clip: &Clip, knowledge: &Knowledge) -> ClipSights {
        let around = Around { tracks, knowledge };
        self.sights_seen_by(around, clip, &mut Vec::new())
    }

    /// `ancestors` — клипы, которые ждут этого ответа. Два клипа, едущие друг за другом, иначе
    /// спрашивали бы без конца.
    fn sights_seen_by(
        &self,
        around: Around<'_>,
        clip: &Clip,
        ancestors: &mut Vec<ClipId>,
    ) -> ClipSights {
        let mut sights = ClipSights {
            steady: self.steady_picture(around.tracks, clip, around.knowledge),
            frame: self.frame_of(around.tracks),
            bodies: clip
                .asks_physics()
                .then(|| around.knowledge.seen_bodies(self)),
            ..ClipSights::default()
        };
        ancestors.push(clip.id());
        if let Some(follow) = clip.follow() {
            let view = self.view_of_others(around, clip, follow.object, ancestors);
            sights.carrier = view.map(Arc::new);
        }
        for end in LineEnd::BOTH {
            let tie = clip.shape().and_then(|shape| shape.tie(end));
            let view =
                tie.and_then(|follow| self.view_of_others(around, clip, follow.object, ancestors));
            sights.ends[end as usize] = view.map(Arc::new);
        }
        let grips = clip.physics().filter(|_| clip.tether().is_some());
        for (end, grip) in grips.into_iter().flat_map(|own| own.grips()).enumerate() {
            let pieces = grip.as_ref().map(|grip| grip.pieces.as_slice());
            sights.grips[end] =
                pieces.and_then(|pieces| self.view_of_pieces(around, pieces, ancestors));
        }
        if let Some(own) = clip.belonging() {
            sights.parent = self.view_of_pieces(around, &own.pieces, ancestors);
        }
        if let Some(beside) = clip.beside() {
            sights.neighbour = self.view_of_pieces(around, &beside.pieces, ancestors);
        }
        for pieces in clip.shape().into_iter().flat_map(|shape| shape.wraps()) {
            let view = self.view_of_pieces(around, pieces, ancestors);
            sights.wrapped.extend(view);
        }
        if let Some(copies) = clip.copies() {
            sights.guide = self.view_of_pieces(around, copies.guide(), ancestors);
        }
        if let Some(simulation) = clip.simulation() {
            sights.source = self.view_of_pieces(around, simulation.source(), ancestors);
        }
        let mut wanted: Vec<ObjectId> = Vec::new();
        for (_, mask) in clip.all_masks() {
            if let Some(follow) = mask.follow()
                && !wanted.contains(&follow.object)
            {
                wanted.push(follow.object);
            }
        }
        for object in wanted {
            let view = self.view_for_masks(around, clip, object, &sights, ancestors);
            sights.masks.extend(view.map(Arc::new));
        }
        ancestors.pop();
        sights
    }

    /// Куски одного клипа. Кусок, который сам ждёт этого ответа, закрывает и остальные: иначе титр
    /// мерил бы свою плашку по чужой её половине.
    fn view_of_pieces(
        &self,
        around: Around<'_>,
        pieces: &[ClipId],
        ancestors: &mut Vec<ClipId>,
    ) -> Option<Arc<PiecesView>> {
        if pieces.iter().any(|piece| ancestors.contains(piece)) {
            return None;
        }
        let clips = around.tracks.iter().flat_map(|track| track.clips());
        let mut stages: Vec<Stage> = Vec::new();
        for piece in clips.filter(|clip| pieces.contains(&clip.id())) {
            let sights = self.sights_seen_by(around, piece, ancestors);
            stages.push(Stage::new(piece, sights));
        }
        stages.sort_by_key(|stage| stage.clip.start().ticks());
        (!stages.is_empty()).then(|| Arc::new(PiecesView { pieces: stages }))
    }

    /// Предмет для маски. На клипе с файлом она знает только предметы этого файла: общая правка
    /// несёт маску и на клипы с другими файлами, а там её предмета нет.
    fn view_for_masks(
        &self,
        around: Around<'_>,
        clip: &Clip,
        object: ObjectId,
        own: &ClipSights,
        ancestors: &mut Vec<ClipId>,
    ) -> Option<ObjectView> {
        let Some(media) = clip.media_source() else {
            return self.view_of_others(around, clip, object, ancestors);
        };
        let known = self.objects.get(object)?;
        (known.source() == media).then_some(())?;
        Some(ObjectView {
            object: known.clone(),
            picture_width: self.picture_width(known)?,
            stages: vec![Stage::new(clip, own.clone())],
            is_own: true,
        })
    }

    /// Предмет на других клипах: сначала под этим, от ближнего к дальнему, затем над ним.
    fn view_of_others(
        &self,
        around: Around<'_>,
        clip: &Clip,
        object: ObjectId,
        ancestors: &mut Vec<ClipId>,
    ) -> Option<ObjectView> {
        let object = self.objects.get(object)?;
        let tracks = around.tracks;
        let own = tracks
            .iter()
            .position(|track| track.clip(clip.id()).is_some())?;
        // Верхняя дорожка в списке первая.
        let (above, below) = tracks.split_at(own);
        let near = nearby(clip.timeline());
        let shows = |other: &&Clip| {
            other.media_source() == Some(object.source())
                && other.stream() == MediaKind::Video
                && other.enabled()
                && other.start() < near.1
                && near.0 < other.end()
        };
        let mut stages = Vec::new();
        for track in below.iter().chain(above.iter().rev()) {
            for other in track.clips().iter().filter(shows) {
                if !ancestors.contains(&other.id()) {
                    let sights = self.sights_seen_by(around, other, ancestors);
                    stages.push(Stage::new(other, sights));
                }
            }
        }
        (!stages.is_empty()).then_some(ObjectView {
            object: object.clone(),
            picture_width: self.picture_width(object)?,
            stages,
            is_own: false,
        })
    }
}

impl Stage {
    fn new(clip: &Clip, sights: ClipSights) -> Self {
        let mut clip = clip.clone();
        clip.effects = EffectStack::default();
        clip.masks = MaskStack::default();
        clip.silhouette = MaskStack::default();
        Self {
            clip,
            sights: ClipSights {
                masks: Vec::new(),
                ..sights
            },
        }
    }
}

fn nearby(range: TimeRange) -> (Time, Time) {
    let near = NEARBY.ticks();
    (
        Time::from_ticks(range.start().ticks().saturating_sub(near)),
        Time::from_ticks(range.end().ticks().saturating_add(near)),
    )
}

#[cfg(test)]
#[path = "sights_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "surface_tests.rs"]
mod surface_tests;
