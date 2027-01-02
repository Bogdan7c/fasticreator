//! Силуэты того, у чего нет собственного края: картинки с прозрачностью, графики и вырезанного человека.
//!
//! Клип один рисуется крошечным кадром, и по нему обводят контур. Сам кадр процессору не нужен: видеокарта отдаёт ему
//! по байту на точку — какая её доля занята. Размер этого ответа всегда один, каким бы большим ни был материал, а нужен
//! он один на неподвижный предмет и тридцать в секунду — на тот, чья форма меняется.
use super::failure::WorkError;
use crate::{
    effect_permits::EffectPermits,
    model::{ids::MediaId, mask::MaskVector, time::Time},
    plan::{Bare, Purpose, World},
    shelves::Shelves,
    timeline::silhouette_timeline,
    timeline::to_media_time,
};
use media_engine::{
    Gpu,
    cutouts::{CoverageReader, outline_of_coverage},
    render::{FrameRenderer, RenderPace},
    stacks::{Absent, Lack, StackPrint, Survey},
    timeline::{PixelSize, Timeline},
};
use std::{
    collections::{BTreeSet, HashSet, VecDeque},
    hash::{DefaultHasher, Hash as _, Hasher as _},
    sync::Arc,
};

/// Шагов расчёта на один кадр силуэта: тридцать кадров в секунду, какой бы ни была частота монтажа.
pub(super) const STEPS_PER_FRAME: i64 = 2;
/// Длинная сторона кадра, по которому обводят контур. Поле расстояний тела вдвое грубее.
const LONG_SIDE: u32 = 256;
/// Столько плёнок помнят: правка соседнего клипа не заставляет обводить человека заново.
const REMEMBERED: usize = 16;

/// Замкнутые линии в точках самого клипа, от его середины.
pub(super) type Rings = Vec<Vec<[f32; 2]>>;

/// Чем рисовать силуэты: те же файлы и готовые маски, из которых собран монтаж.
#[derive(Clone)]
pub struct Stock {
    pub offline: HashSet<MediaId>,
    pub shelves: Shelves,
    pub permits: EffectPermits,
    pub purpose: Purpose,
}

/// Голый клип, готовый к съёмке силуэта.
#[derive(Clone)]
pub(crate) struct Look {
    timeline: Arc<Timeline>,
    /// Одинаковые отпечатки — одинаковые силуэты.
    prints: Vec<StackPrint>,
    /// Как точки кадра переводятся в точки клипа.
    zoom: f32,
    middle: MaskVector,
}

impl std::fmt::Debug for Look {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.debug_tuple("Look").field(&self.prints).finish()
    }
}

impl Look {
    /// Размер картинки, на которой снимают силуэт.
    fn output(&self) -> PixelSize {
        let PixelSize { width, height } = self.timeline.canvas;
        let share = f64::from(LONG_SIDE) / f64::from(width.max(height));
        let small = |side: u32| ((f64::from(side) * share).round() as u32).max(2);
        PixelSize {
            width: small(width),
            height: small(height),
        }
    }

    /// Сколько точек кадра в одной точке силуэта, вширь и ввысь.
    fn scale(&self) -> [f32; 2] {
        let (canvas, output) = (self.timeline.canvas, self.output());
        [
            canvas.width as f32 / output.width as f32,
            canvas.height as f32 / output.height as f32,
        ]
    }

    fn dot(&self) -> f32 {
        let [wide, high] = self.scale();
        wide.max(high) / self.zoom
    }
}

impl PartialEq for Look {
    fn eq(&self, other: &Self) -> bool {
        self.prints == other.prints && self.zoom == other.zoom && self.middle == other.middle
    }
}

/// Станет ли силуэт другим, когда это появится. Шум и детали меняют картинку внутри края, а ждать их расчёту незачем: их делают и не сразу, и не всегда.
const fn changes_outline(lack: Lack) -> bool {
    match lack {
        Lack::ObjectMask | Lack::Cover | Lack::SteadyPath | Lack::Physics => true,
        Lack::ImprovedCopy | Lack::SmoothFrame => false,
    }
}

impl Stock {
    /// Собирает съёмку для всех, кому она нужна. `None` у клипа — форму ему пока дать нечему. Чего для этого не хватило, записано в самом мире.
    pub(super) fn dress(&self, world: &mut World) {
        world.purpose = self.purpose;
        world.absent = self.unsteady_in(world).collect();
        for member in &mut world.members {
            let look = member.bare.as_ref().map(|bare| self.look_of(bare));
            member.look = match look {
                Some(Ok(look)) => look,
                // Предмет ещё вырезают: монтаж соберут заново, когда маска будет готова.
                Some(Err(absent)) => {
                    world.absent.extend(absent);
                    None
                }
                None => None,
            };
        }
    }

    /// Кто стоит там, куда его привёл ещё не посчитанный путь камеры.
    fn unsteady_in(&self, world: &World) -> impl Iterator<Item = Absent> {
        let waiting: HashSet<MediaId> = {
            let orders = self.shelves.steadied.waiting();
            orders.map(|order| order.source).collect()
        };
        let clips = match waiting.is_empty() {
            true => Vec::new(),
            false => world.everyone(),
        };
        clips.into_iter().filter_map(move |clip| {
            let is_unsteady = clip
                .films_of_place()
                .any(|source| waiting.contains(&source));
            is_unsteady.then(|| Absent {
                clip: clip.id().value(),
                lack: Lack::SteadyPath,
            })
        })
    }

    /// Отказ — чего ещё нет на диске.
    fn look_of(&self, bare: &Bare) -> Result<Option<Look>, BTreeSet<Absent>> {
        let timeline = silhouette_timeline(&bare.plan, &self.offline, &self.shelves, &self.permits);
        let Some(timeline) = timeline else {
            return Ok(None);
        };
        let survey = Survey::of(&timeline);
        let mut absent = survey.absent();
        absent.retain(|own| changes_outline(own.lack));
        if !absent.is_empty() {
            return Err(absent);
        }
        Ok(Some(Look {
            timeline: Arc::new(timeline),
            prints: survey.prints().collect(),
            zoom: bare.zoom,
            middle: bare.middle,
        }))
    }
}

/// Приметы всех картинок, по которым узнают форму предметов: заменили файл или маску — число другое. Годится, только пока программа работает.
pub(super) fn print_of_pictures(world: &World) -> u64 {
    let mut hasher = DefaultHasher::new();
    for look in world.members.iter().filter_map(|own| own.look.as_ref()) {
        look.prints.hash(&mut hasher);
    }
    hasher.finish()
}

/// Какие кадры силуэта нужны: от `first`, подряд. Номера — общие для всего мира.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Shots {
    pub(super) first: i64,
    pub(super) count: usize,
}

/// Готовая плёнка.
pub(super) struct Film {
    pub(super) shots: Shots,
    /// Сколько точек самого клипа в одной точке силуэта: мельче край не виден.
    pub(super) dot: f32,
    /// `None` — на этом кадре предмета не видно.
    pub(super) frames: Vec<Option<Rings>>,
}

impl Film {
    pub(super) fn frame(&self, number: i64) -> Option<&Rings> {
        let place = usize::try_from(number - self.shots.first).ok()?;
        self.frames.get(place)?.as_ref()
    }
}

/// Съёмка силуэтов и память о последних. Живёт в потоке расчёта.
#[derive(Default)]
pub(super) struct Studio {
    known: VecDeque<(Look, Vec<Time>, Shots, Arc<Film>)>,
    tools: Option<(FrameRenderer, CoverageReader)>,
}

/// Плёнка, которую ещё снимают.
pub(super) struct Shooting {
    look: Look,
    /// Моменты кадров по порядку.
    moments: Vec<Time>,
    shots: Shots,
    frames: Vec<Option<Rings>>,
}

impl Shooting {
    pub(super) fn new(look: Look, shots: Shots, moments: Vec<Time>) -> Self {
        Self {
            look,
            moments,
            shots,
            frames: Vec::new(),
        }
    }
}

impl Studio {
    /// Плёнка, снятая раньше.
    pub(super) fn known(&mut self, wanted: &Shooting) -> Option<Arc<Film>> {
        let same = self.known.iter().position(|(look, moments, shots, _)| {
            *look == wanted.look && *shots == wanted.shots && *moments == wanted.moments
        })?;
        let entry = self.known.remove(same)?;
        let film = entry.3.clone();
        self.known.push_back(entry);
        Some(film)
    }

    /// Снимает ещё один кадр. Плёнка — когда снят последний. Не снялся — расчёта не будет: без этого предмета все упали бы иначе, а
    /// молчать об этом нельзя. Предмет, которого на кадре не видно, — не сбой: он просто никого не задевает.
    pub(super) fn shoot(
        &mut self,
        gpu: &Gpu,
        work: &mut Shooting,
    ) -> Result<Option<Arc<Film>>, WorkError> {
        if let Some(at) = work.moments.get(work.frames.len()) {
            let rings = self
                .tools(gpu)
                .and_then(|tools| rings_at(tools, &work.look, *at));
            work.frames.push(rings.map_err(WorkError::Silhouette)?);
        }
        if work.frames.len() < work.moments.len() {
            return Ok(None);
        }
        let film = Arc::new(Film {
            shots: work.shots,
            dot: work.look.dot(),
            frames: std::mem::take(&mut work.frames),
        });
        if self.known.len() >= REMEMBERED {
            self.known.pop_front();
        }
        let moments = std::mem::take(&mut work.moments);
        self.known
            .push_back((work.look.clone(), moments, work.shots, film.clone()));
        Ok(Some(film))
    }

    fn tools(&mut self, gpu: &Gpu) -> Result<&mut (FrameRenderer, CoverageReader), String> {
        if self.tools.is_none() {
            let reader = CoverageReader::new(gpu).map_err(|error| error.to_string())?;
            let renderer = FrameRenderer::new(gpu.clone(), RenderPace::Offline);
            self.tools = Some((renderer, reader));
        }
        self.tools
            .as_mut()
            .ok_or_else(|| "нечем рисовать".to_owned())
    }

    /// Отпускает открытые файлы и видеопамять: до следующей правки они не понадобятся.
    pub(super) fn rest(&mut self) {
        self.tools = None;
    }
}

fn rings_at(
    (renderer, reader): &mut (FrameRenderer, CoverageReader),
    look: &Look,
    at: Time,
) -> Result<Option<Rings>, String> {
    let (PixelSize { width, height }, output) = (look.timeline.canvas, look.output());
    let frame = renderer
        .render(&look.timeline, to_media_time(at), output)
        .map_err(|error| error.to_string())?;
    if let Some(issue) = frame.issues.first() {
        return Err(format!("{issue:?}"));
    }
    // Пока мир собирали, маска была на месте. Пропала посреди съёмки — дальше предмет остался бы без неё.
    let mut lacking = frame.lacking.iter();
    if let Some(lack) = lacking.find(|own| changes_outline(**own)) {
        return Err(format!("{lack:?}"));
    }
    let coverage = reader.read(&frame).map_err(|error| error.to_string())?;
    let scale = look.scale();
    let own = |[x, y]: [f32; 2]| {
        [
            (x * scale[0] - width as f32 / 2.0) / look.zoom + look.middle.x,
            (y * scale[1] - height as f32 / 2.0) / look.zoom + look.middle.y,
        ]
    };
    let rings = outline_of_coverage(&coverage).into_iter();
    let rings: Rings = rings
        .map(|ring| ring.into_iter().map(own).collect())
        .collect();
    Ok((!rings.is_empty()).then_some(rings))
}
