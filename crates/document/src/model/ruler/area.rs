//! Какой прямоугольник у клипа видно, пока его ручки не тронуты.
//!
//! У титра это буквы, у фигуры — она сама, у файла — его картинка, у составного клипа — весь кадр, а у графики — её детали.
use super::{
    copies::{CopiesMoment, copies_look},
    edges::drawn_edge,
    fit::shape_area,
    guide::SeenShape,
    letters::letters_area,
    waves::waves_at,
};
use crate::model::physics::{ComesFrom, PhysicsKnob};
use crate::model::{
    clip_style::CropInsets,
    copies::Copies,
    ids::{ClipId, CompoundId},
    knowledge::Knowledge,
    mask::MaskVector,
    motion::MotionPlace,
    project::{Clip, ClipContent, ClipSights, LaidArea, Project, SequenceId, Track},
    shape::Shape,
    time::Time,
};
use measure::copies::{Arrangement, CopiesLook};
use std::borrow::Cow;

/// `None` — у клипа нет картинки: это звук или пустой титр.
pub fn untouched_area(
    document: &Project,
    clip: &Clip,
    at: Time,
    knowledge: &Knowledge,
) -> Option<LaidArea> {
    Scene::open(document, knowledge).untouched(clip, at)
}

/// Рамка, которую клип займёт, когда его положат на поверхность. Графика в первый миг ещё не выросла и не выехала, а место ей нужно по тому, какой она
/// станет: меряют её посередине клипа.
pub fn laid_area(
    document: &Project,
    clip: ClipId,
    at: Time,
    knowledge: &Knowledge,
) -> Option<LaidArea> {
    let clip = document.clip(clip)?;
    let at = match clip.compound() {
        Some(_) => Time::from_ticks(clip.start().ticks() + clip.duration().ticks() / 2),
        None => at,
    };
    untouched_area(document, clip, at, knowledge)
}

/// Рамка графики: вокруг её деталей, какими их показывает эта копия.
pub fn graphic_area(
    document: &Project,
    clip: &Clip,
    at: Time,
    knowledge: &Knowledge,
) -> Option<LaidArea> {
    untouched_area(document, clip, at, knowledge)
}

/// Прямоугольник вокруг всего, что видно у этих клипов, в кадре проекта.
pub fn area_on_frame(
    document: &Project,
    clips: &[ClipId],
    at: Time,
    knowledge: &Knowledge,
) -> Option<LaidArea> {
    let scene = Scene::open(document, knowledge);
    // У группы своей картинки нет: меряют то, что внутри.
    let clips = document.with_members(clips);
    let clips = clips.iter().filter_map(|id| document.clip(*id));
    LaidArea::around(scene.seen_points(clips, at, Measure::Frames))
}

/// Прямоугольник вокруг того, что нарисовано внутри составного клипа, в кадре открытого монтажа. Рамка
/// такого клипа — целый кадр, а нарисована в нём бывает одна карточка. `None` — это не составной клип, или
/// рисовать в нём нечего.
pub fn content_on_frame(
    document: &Project,
    clip: &Clip,
    at: Time,
    knowledge: &Knowledge,
) -> Option<LaidArea> {
    let scene = Scene::open(document, knowledge);
    let points = scene.graphic_points(clip, clip.compound()?, at, Measure::Frames);
    let style = clip.shown_style_at(at, &scene.sights_of(clip));
    LaidArea::around(points.into_iter().map(|point| style.on_frame(point)))
}

/// Рамка титра или фигуры, пока ручки клипа не тронуты: им не нужен проект. `None` — размер клипа
/// другого вида зависит от того, что вокруг него.
pub fn drawn_area(clip: &Clip, at: Time, sights: &ClipSights) -> Option<LaidArea> {
    match clip.content() {
        ClipContent::Text { .. } => letters_area(clip, at, sights.frame()),
        ClipContent::Shape(_) => shape_area(clip, at, sights),
        ClipContent::Media(_)
        | ClipContent::Compound(_)
        | ClipContent::Simulation(_)
        | ClipContent::Matter
        | ClipContent::Adjustment
        | ClipContent::Group { .. }
        | ClipContent::Instrument(_)
        | ClipContent::Force => None,
    }
}

/// Место силы на картинке: круг, в котором она действует, а у ветра и тяжести — место для стрелки.
fn force_area(clip: &Clip, at: Time) -> LaidArea {
    /// Сторона квадрата, в котором стоит стрелка, в точках кадра.
    const ARROW: f32 = 160.0;
    let physics = clip.physics();
    let round = physics.filter(|own| own.force().is_some_and(|force| !force.is_everywhere()));
    let side = round.map_or(ARROW, |own| {
        2.0 * own.number_at(PhysicsKnob::Reach, clip.local_time(at))
    });
    LaidArea {
        center: MaskVector::ZERO,
        size: MaskVector::new(side, side),
    }
}

/// Место источника вещества: само оно разливается по всему кадру, и рамкой его не обвести.
fn source_area(clip: &Clip, at: Time) -> LaidArea {
    /// Меньше рамку не схватить мышью, в точках кадра.
    const LEAST: f32 = 60.0;
    let physics = clip.physics();
    let sides = physics.map(|own| match own.comes_from() {
        ComesFrom::Box => own.vector_at(PhysicsKnob::BoxSides, Time::ZERO),
        _ => {
            let width = own.number_at(PhysicsKnob::JetWidth, clip.local_time(at));
            MaskVector::new(width, width)
        }
    });
    let sides = sides.unwrap_or(MaskVector::ZERO);
    LaidArea {
        center: MaskVector::ZERO,
        size: MaskVector::new(sides.x.max(LEAST), sides.y.max(LEAST)),
    }
}

/// Точки, между которыми лежит всё нарисованное у клипа, от его середины. Рамка
/// ([`visible_area`]) бывает просторнее: лучи повёрнутой звезды до её углов не достают.
pub fn drawn_points(
    document: &Project,
    clip: &Clip,
    at: Time,
    knowledge: &Knowledge,
) -> Vec<MaskVector> {
    Scene::open(document, knowledge).drawn_points(clip, at)
}

/// Прямоугольник, в котором клип лежит в кадре всё своё время: повёрнутая звезда то выше, то шире.
pub fn place_on_frame(
    document: &Project,
    tracks: &[Track],
    clip: &Clip,
    knowledge: &Knowledge,
) -> Option<LaidArea> {
    /// Во сколько моментов смотрят на клип.
    const LOOKS: i64 = 8;
    let scene = Scene {
        document,
        tracks,
        knowledge,
    };
    let length = clip.duration().ticks() - 1;
    let points = (0..=LOOKS).flat_map(|look| {
        let at = Time::from_ticks(clip.start().ticks() + length * look / LOOKS);
        scene.seen_points([clip].into_iter(), at, Measure::Drawn)
    });
    LaidArea::around(points)
}

/// Чем меряют клип.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Measure {
    /// Рамкой: за неё клип держат рукой.
    Frames,
    /// Тем, что действительно нарисовано.
    Drawn,
}

/// Монтаж, в котором меряют клип: открытый или вложенный.
#[derive(Clone, Copy)]
struct Scene<'a> {
    document: &'a Project,
    tracks: &'a [Track],
    knowledge: &'a Knowledge,
}

impl<'a> Scene<'a> {
    fn open(document: &'a Project, knowledge: &'a Knowledge) -> Self {
        Self {
            document,
            tracks: document.tracks(),
            knowledge,
        }
    }

    fn sights_of(self, clip: &Clip) -> ClipSights {
        self.document
            .sights_among(self.tracks, clip, self.knowledge)
    }

    fn untouched(self, clip: &Clip, at: Time) -> Option<LaidArea> {
        // Предметы ищут по всему монтажу, а нужны они только линии с привязанным концом
        // и плашке, которая облегает текст.
        let depends =
            |shape: &Shape| shape.ties().iter().any(Option::is_some) || !shape.wraps().is_empty();
        let sights = if clip.shape().is_some_and(depends) {
            self.sights_of(clip)
        } else {
            ClipSights::default()
        };
        self.area_among(clip, at, &sights)
    }

    fn area_among(self, clip: &Clip, at: Time, sights: &ClipSights) -> Option<LaidArea> {
        let frame = self.document.frame_of(self.tracks);
        match clip.content() {
            ClipContent::Text { .. } => letters_area(clip, at, frame),
            ClipContent::Shape(_) => shape_area(clip, at, sights),
            ClipContent::Compound(compound) => {
                let graphic = self.document.is_graphic(*compound);
                let inside = graphic.then(|| self.graphic_area(clip, *compound, at));
                Some(inside.flatten().unwrap_or(self.whole_inside(*compound)))
            }
            ClipContent::Group { .. } => self.group_area(clip, at),
            // У снега нет края: рамкой ему служит весь кадр.
            ClipContent::Simulation(_) => Some(LaidArea {
                center: MaskVector::ZERO,
                size: MaskVector::new(frame.width() as f32, frame.height() as f32),
            }),
            ClipContent::Force => Some(force_area(clip, at)),
            ClipContent::Matter => Some(source_area(clip, at)),
            ClipContent::Instrument(_) => None,
            ClipContent::Media(_) | ClipContent::Adjustment => self.document.area_of_file(clip),
        }
    }

    /// Точки, между которыми лежит всё, что у клипа нарисовано, от его середины. У фигуры это её
    /// край с обводкой, у группы и графики — края их деталей, у остального — углы картинки.
    fn drawn_points(self, clip: &Clip, at: Time) -> Vec<MaskVector> {
        let Some(area) = cropped(self.document, clip, at, self.untouched(clip, at)) else {
            return Vec::new();
        };
        let is_whole = clip.evaluated_style_at(at).crop() == CropInsets::NONE;
        let points = match clip.content() {
            // Обрезанное кончается там, где его обрезали.
            _ if !is_whole => Vec::new(),
            ClipContent::Shape(_) => drawn_edge(clip, at, &self.sights_of(clip), area),
            ClipContent::Group { .. } => self.group_points(clip, at, Measure::Drawn),
            ClipContent::Compound(compound) if self.document.is_graphic(*compound) => {
                self.graphic_points(clip, *compound, at, Measure::Drawn)
            }
            _ => Vec::new(),
        };
        let points = if points.is_empty() {
            area.corners().to_vec()
        } else {
            points
        };
        repeated(clip, at, &self.sights_of(clip), points)
    }

    fn group_area(self, group: &Clip, at: Time) -> Option<LaidArea> {
        LaidArea::around(self.group_points(group, at, Measure::Frames))
    }

    /// Места всего, что ведёт группа, в точках самой группы: повёрнутая группа повёрнута вместе с
    /// рамкой.
    fn group_points(self, group: &Clip, at: Time, measure: Measure) -> Vec<MaskVector> {
        let shown = group.shown_style_at(at, &self.sights_of(group));
        let clips = self.tracks.iter().flat_map(|track| track.clips());
        let clips: Vec<&Clip> = clips.collect();
        let members = clips.iter().copied().filter(|clip| {
            let mut above = Some(*clip);
            // Кругов среди родителей не бывает, но счёт всё равно ограничен числом клипов.
            clips.iter().any(|_| {
                let own = above.and_then(Clip::belonging);
                let is_inside = own.is_some_and(|own| own.pieces.contains(&group.id()));
                let parent = own.and_then(|own| own.pieces.first());
                above = parent.and_then(|id| clips.iter().copied().find(|it| it.id() == *id));
                is_inside
            })
        });
        let points = self.seen_points(members, at, measure).into_iter();
        points.map(|point| shown.untouched(point)).collect()
    }

    /// Весь кадр содержимого, вписанный в кадр монтажа.
    fn whole_inside(self, compound: CompoundId) -> LaidArea {
        let frame = self.document.frame_inside(compound);
        let size = MaskVector::new(frame.width() as f32, frame.height() as f32);
        LaidArea {
            center: MaskVector::ZERO,
            size: size.times(self.document.growth_of(compound)),
        }
    }

    fn graphic_area(self, clip: &Clip, compound: CompoundId, at: Time) -> Option<LaidArea> {
        LaidArea::around(self.graphic_points(clip, compound, at, Measure::Frames))
    }

    /// Места деталей графики. За кадром детали не видны, и точки туда не заходят.
    fn graphic_points(
        self,
        clip: &Clip,
        compound: CompoundId,
        at: Time,
        measure: Measure,
    ) -> Vec<MaskVector> {
        // Копия со своим текстом другой ширины, поэтому меряют её собственное содержимое.
        let own = self.document.content_of(clip, at);
        // Тела открытого монтажа к содержимому, которое копия переодела, не относятся.
        let own = own.map(|own| (own, self.knowledge.without_bodies()));
        // В чужом кадре мерят тоже отдельно: файлы внутри вписаны в него, а не в кадр монтажа.
        let own = own.or_else(|| match self.document.measured_for(compound) {
            Cow::Owned(framed) => Some((framed, self.knowledge.clone())),
            Cow::Borrowed(_) => None,
        });
        let inside = match &own {
            Some((own, knowledge)) => Scene::open(own, knowledge),
            None => {
                let Some(montage) = self.document.montage(SequenceId::Compound(compound)) else {
                    return Vec::new();
                };
                Self {
                    tracks: montage.tracks(),
                    ..self
                }
            }
        };
        let shown = inside.tracks.iter().filter(|track| track.visible());
        let clips = shown.flat_map(|track| track.clips());
        let clips = clips.filter(|clip| clip.enabled());
        let points = inside.seen_points(clips, clip.source_time_at(at), measure);
        let half = whole_frame(inside.document).size.times(0.5);
        let growth = self.document.growth_of(compound);
        let within = |point: MaskVector| {
            MaskVector::new(
                point.x.clamp(-half.x, half.x),
                point.y.clamp(-half.y, half.y),
            )
            .times(growth)
        };
        points.into_iter().map(within).collect()
    }

    /// Места картинок в кадре проекта. Клип, которого сейчас нет на экране, меряют в его ближайшем
    /// кадре: рамка не прыгает от того, что титр появляется позже плашки.
    fn seen_points<'c>(
        self,
        clips: impl Iterator<Item = &'c Clip>,
        at: Time,
        measure: Measure,
    ) -> Vec<MaskVector> {
        // Группа своей картинки не имеет: её клипы лежат в том же списке.
        let clips = clips.filter(|clip| clip.has_place() && !clip.is_group());
        clips
            .flat_map(|clip| {
                let last = Time::from_ticks(clip.end().ticks() - 1);
                let moment = at.clamp(clip.start(), last);
                let style = clip.shown_style_at(moment, &self.sights_of(clip));
                let on_frame = |points: Vec<MaskVector>| -> Vec<MaskVector> {
                    points.into_iter().map(|it| style.on_frame(it)).collect()
                };
                if measure == Measure::Drawn {
                    return on_frame(self.drawn_points(clip, moment));
                }
                let area = self.untouched(clip, moment);
                // Видно и саму линию, а не только путь, по которому она идёт.
                let area = area.map(|area| match clip.shape() {
                    Some(shape) => {
                        let reach = shape.line_reach_at(clip.local_time(moment));
                        let scale = MaskVector::new(style.scale_x(), style.scale_y());
                        area.grown(reach.at_scale(scale))
                    }
                    None => area,
                });
                let area = cropped(self.document, clip, moment, area);
                let corners = area.into_iter().flat_map(LaidArea::corners).collect();
                on_frame(repeated(clip, moment, &self.sights_of(clip), corners))
            })
            .collect()
    }
}

/// Весь кадр материала: столько места занимает составной клип.
fn whole_frame(document: &Project) -> LaidArea {
    let frame = document.settings().material_frame();
    LaidArea {
        center: MaskVector::ZERO,
        size: MaskVector::new(frame.width() as f32, frame.height() as f32),
    }
}

/// То же, но без обрезанного и вместе с копиями: углы и стороны того, что действительно видно.
pub fn visible_area(
    document: &Project,
    clip: &Clip,
    at: Time,
    knowledge: &Knowledge,
) -> Option<LaidArea> {
    let area = one_copy_area(document, clip, at, knowledge)?;
    if clip.copies().is_none() {
        return Some(area);
    }
    let sights = Scene::open(document, knowledge).sights_of(clip);
    LaidArea::around(repeated(clip, at, &sights, area.corners().to_vec()))
}

/// Место одной картинки клипа, сколько бы раз её ни повторили.
pub fn one_copy_area(
    document: &Project,
    clip: &Clip,
    at: Time,
    knowledge: &Knowledge,
) -> Option<LaidArea> {
    cropped(
        document,
        clip,
        at,
        untouched_area(document, clip, at, knowledge),
    )
}

/// Копии там, куда они придут: появление и уход рамку не двигают. `None` — клип один.
fn standing_wall(clip: &Clip, at: Time, sights: &ClipSights) -> Option<CopiesLook> {
    let mut look = copies_look(
        clip.copies()?,
        CopiesMoment {
            at: clip.local_time(at),
            length: clip.duration(),
            guide: SeenShape::for_copies(clip, at, sights).and_then(|seen| seen.guide()),
        },
    );
    let is_steady = |place| place == MotionPlace::During;
    look.waves = waves_at(clip, at, sights, look.count, is_steady);
    Some(look)
}

/// Где в стене точно есть копия: посередине, а у кольца и линии, пустых внутри, — на первой. `None` — копий нет
/// или картинки у клипа не видно.
pub fn heart_of_wall(
    document: &Project,
    clip: &Clip,
    at: Time,
    knowledge: &Knowledge,
) -> Option<MaskVector> {
    let look = standing_wall(clip, at, &Scene::open(document, knowledge).sights_of(clip))?;
    if let Arrangement::Circle { .. } | Arrangement::Along { .. } = look.arrangement {
        let middle = one_copy_area(document, clip, at, knowledge)?.center;
        let [x, y] = look.copy(0).place([middle.x, middle.y].map(f64::from));
        return Some(MaskVector::new(x as f32, y as f32));
    }
    Some(visible_area(document, clip, at, knowledge)?.center)
}

/// Точки картинки на каждой из крайних копий клипа; у клипа без копий — они же.
fn repeated(
    clip: &Clip,
    at: Time,
    sights: &ClipSights,
    points: Vec<MaskVector>,
) -> Vec<MaskVector> {
    let Some(look) = standing_wall(clip, at, sights) else {
        return points;
    };
    let outposts = look.outposts().into_iter();
    outposts
        .map(|index| look.copy(index))
        .flat_map(|copy| {
            let place = |point: &MaskVector| {
                let [x, y] = copy.place([point.x, point.y].map(f64::from));
                MaskVector::new(x as f32, y as f32)
            };
            points.iter().map(place).collect::<Vec<_>>()
        })
        .collect()
}

/// Место одной картинки, пока линию никуда не увели предметы: от него считают точку вращения, а она за
/// концом линии и вслед за копиями не ходит. У стены, которая стоит по чужой фигуре, это место фигуры: своего
/// места у картинки там нет.
pub fn resting_area(
    document: &Project,
    clip: &Clip,
    at: Time,
    knowledge: &Knowledge,
) -> Option<LaidArea> {
    let follows = |copies: &Copies| copies.arrange_at(clip.local_time(at)).needs_guide();
    if clip.copies().is_some_and(follows) {
        let sights = Scene::open(document, knowledge).sights_of(clip);
        let guided = SeenShape::for_copies(clip, at, &sights).and_then(|seen| seen.area());
        if guided.is_some() {
            return guided;
        }
    }
    let is_tied = |shape: &Shape| shape.ties().iter().any(Option::is_some);
    if !clip.shape().is_some_and(is_tied) {
        return one_copy_area(document, clip, at, knowledge);
    }
    let area = Scene::open(document, knowledge).area_among(clip, at, &ClipSights::default());
    cropped(document, clip, at, area)
}

fn cropped(
    document: &Project,
    clip: &Clip,
    at: Time,
    untouched: Option<LaidArea>,
) -> Option<LaidArea> {
    let area = match (untouched, clip.content()) {
        (Some(area), _) => area,
        // Файл ещё не разобран или пропал: пока мерой ему служит сам кадр.
        (None, ClipContent::Media(_)) => whole_frame(document),
        (None, _) => return None,
    };
    let crop = clip.evaluated_style_at(at).crop();
    let is_drawn = matches!(
        clip.content(),
        ClipContent::Text { .. }
            | ClipContent::Shape(_)
            | ClipContent::Group { .. }
            | ClipContent::Force
    );
    // Нарисованное бывает больше кадра: клип сдвинут, и покажется то, чего сейчас не видно.
    if is_drawn && crop == CropInsets::NONE {
        return Some(area);
    }
    let frame = document.settings().material_frame();
    // Обрезка отсчитывается от краёв кадра, а картинка бывает уже него.
    let kept = |center: f32, size: f32, frame: f32, (before, after): (f32, f32)| {
        let start = (center - size / 2.0).max(frame * (before - 0.5));
        let end = (center + size / 2.0).min(frame * (0.5 - after));
        (end > start).then_some(((start + end) / 2.0, end - start))
    };
    let across = (crop.left(), crop.right());
    let down = (crop.top(), crop.bottom());
    let (x, width) = kept(area.center.x, area.size.x, frame.width() as f32, across)?;
    let (y, height) = kept(area.center.y, area.size.y, frame.height() as f32, down)?;
    Some(LaidArea {
        center: MaskVector::new(x, y),
        size: MaskVector::new(width, height),
    })
}
