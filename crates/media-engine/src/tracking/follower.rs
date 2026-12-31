//! Ведёт предмет от кадра к кадру: помнит его вид, судит, он ли это, и ищет снова после потери.
use super::{
    Trust,
    eye::{Area, Eye, Found, GRID, Memory, Pyramid, Reach},
    guide::{Confidence, Guide, Opinion, Shape},
    motion::{Motion, Pair, Whose, agree},
    surface::{Flat, Surface},
};
use crate::error::{EngineError, Result};
use gpu::Texture;
use projection::Quad;

/// Меньше приметных точек вести предмет не на чем.
const LEAST_PLACES: usize = 12;
/// Узор, похожий меньше этого, — уже другое место.
const SAME_PATTERN: f32 = 0.75;
/// Доля точек, которые обязаны сойтись в первом кадре после запоминания.
const LEAST_SHARE: f64 = 0.15;
/// Какая часть обычного числа точек нужна, чтобы не сомневаться и чтобы вообще признать предмет.
const SURE: f64 = 0.5;
const DOUBTFUL: f64 = 0.25;
/// Предмет закрыт, если узнаётся меньшая часть его точек. Когда узнаются почти все, но едут уже не
/// вместе, предмет на виду: он повернулся к камере другой стороной.
const IN_VIEW: f64 = 0.8;
/// Точек стало меньше этой части обычного: вид предмета изменился, запоминаем его заново.
const WORN: f64 = 0.65;
/// Предмет делится на столько участков по каждой стороне, чтобы отличить перекрытие от смены вида.
const PATCHES: usize = 4;
/// Участок уцелел, если на нём узнаётся хотя бы такая часть обычного числа точек, и пропал, если
/// не больше такой.
const INTACT: f64 = 0.8;
const GONE: f64 = 0.25;
/// Предмет закрыт, когда уцелела такая доля участков, а почти все потери собрались на пропавших.
/// Смаз, свет и поворот портят всё понемногу, и участки не пропадают целиком.
const INTACT_PATCHES: f64 = 0.2;
const LOST_TOGETHER: f64 = 0.5;
/// Уцелевшие точки закрытого предмета едут вместе. Если врозь — он повернулся.
const TOGETHER: f64 = 0.8;
/// Закрытый предмет запоминаем заново, только когда от прежнего вида не осталось почти ничего, и
/// верим лишь тем же самым точкам: рядом с ними может быть уже тот, кто закрывает.
const NEARLY_LOST: f64 = 0.4;
const SAME_CELLS: f64 = 0.3;
/// Меньше точек участок ничего не говорит.
const LEAST_IN_PATCH: usize = 4;
/// При таком изменении размера и поворота прежний вид уже плохо похож на нынешний.
const RESCALED: f64 = 1.25;
const TURNED_DEGREES: f64 = 12.0;
/// За один кадр предмет не вырастает и не сжимается сильнее.
const LARGEST_GROWTH: f64 = 1.35;
/// Столько кадров после уверенного ответа предмет не мог вырасти или уменьшиться сильнее.
const SAME_SIZE_FRAMES: u32 = 15;
/// Новой точке верим, если согласная точка не дальше стольких клеток от неё. Больше нельзя: в
/// образец входит фон и то, что предмет закрывает.
const NEAR_CELLS: f64 = 1.5;
/// Как быстро гаснет ожидаемая скорость, пока предмета не видно.
const COASTING: f64 = 0.92;

/// Вид предмета и место в пути, когда его запомнили.
struct Look {
    memory: Memory,
    /// Движение от первого кадра до запоминания.
    motion: Motion,
    /// То же вместе с наклоном к камере.
    flat: Flat,
    /// Какие точки точно лежат на предмете.
    trusted: Vec<bool>,
    /// Какая доля точек сходится, когда предмет виден целиком: остальные стоят на фоне.
    usual_share: Option<f64>,
}

impl Look {
    /// Закрыта ли часть предмета. `numbers` — номера узнанных точек, `found` — ответы о всех. Часть
    /// за краем кадра не в счёт: чужого узора там нет.
    fn is_covered(&self, numbers: &[usize], found: &[Found]) -> bool {
        let Some(usual) = self.usual_share else {
            return false;
        };
        let patch = |number: usize| {
            let side = GRID / PATCHES;
            number / GRID / side * PATCHES + number % GRID / side
        };
        let mut known = [0_usize; PATCHES * PATCHES];
        let mut seen = known;
        for (number, (is_trusted, found)) in self.trusted.iter().zip(found).enumerate() {
            known[patch(number)] += usize::from(*is_trusted && found.is_inside);
        }
        numbers.iter().for_each(|number| seen[patch(*number)] += 1);
        let (mut patches, mut intact) = (0_usize, 0_usize);
        let (mut lost, mut lost_together) = (0.0, 0.0);
        for (known, seen) in known.into_iter().zip(seen) {
            if known < LEAST_IN_PATCH {
                continue;
            }
            // Сколько точек этого участка видно, когда его ничто не закрывает.
            let whole = known as f64 * usual;
            let share = seen as f64 / whole;
            let missing = (whole - seen as f64).max(0.0);
            patches += 1;
            intact += usize::from(share >= INTACT);
            lost += missing;
            lost_together += if share <= GONE { missing } else { 0.0 };
        }
        intact as f64 >= patches as f64 * INTACT_PATCHES
            && lost_together > 0.0
            && lost_together >= lost * LOST_TOGETHER
    }

    /// Узнанные точки, их номера и сколько точек искали.
    fn recognized(&self, found: &[Found]) -> (Vec<Pair>, Vec<usize>, usize) {
        let mut pairs = Vec::new();
        let mut numbers = Vec::new();
        let mut looked_for = 0_usize;
        let places = self.memory.places.iter().zip(found).zip(&self.trusted);
        for (number, ((place, found), is_trusted)) in places.enumerate() {
            let Some(before) = place.filter(|_| *is_trusted) else {
                continue;
            };
            looked_for += 1;
            if found.is_inside && found.likeness >= SAME_PATTERN {
                numbers.push(number);
                pairs.push(Pair {
                    before,
                    after: found.at,
                });
            }
        }
        (pairs, numbers, looked_for)
    }
}

/// Что вышло из сравнения кадра с одним видом.
struct Match {
    /// Движение от первого кадра.
    motion: Motion,
    /// Сошедшиеся точки относительно обычного числа.
    strength: f64,
    share: f64,
    /// Узнанные точки, пусть даже едущие врозь.
    recognized: f64,
    /// Часть предмета узнаётся как обычно: если точек стало меньше, остальное закрыто.
    is_covered: bool,
    /// Где сошедшиеся точки стоят в новом кадре.
    agreed: Vec<[f64; 2]>,
    /// Все узнанные точки: по ним считается наклон.
    pairs: Vec<Pair>,
    /// На сколько пикселей согласная точка вправе промахнуться.
    tolerance: f64,
}

impl Match {
    /// Перед нами точно сам предмет: можно вести дальше и запоминать его новый вид.
    fn is_in_view(&self) -> bool {
        self.strength >= SURE || self.recognized >= IN_VIEW
    }
}

/// Положение предмета в кадре.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Position {
    pub(super) motion: Motion,
    pub(super) surface: Quad,
    pub(super) is_surface_sure: bool,
    pub(super) trust: Trust,
}

pub(super) struct Follower<'a> {
    eye: Eye,
    /// Рамка в первом кадре.
    home: Area,
    first: Look,
    /// Более свежий вид, если первый устарел.
    recent: Option<Look>,
    /// Последнее известное движение от первого кадра.
    motion: Motion,
    surface: Surface,
    /// Сдвиг середины предмета за кадр.
    speed: [f64; 2],
    /// Сколько кадров назад предмет в последний раз видели уверенно.
    since_sure: u32,
    /// Нейросеть, если её просили и она узнала предмет.
    guide: Option<Guide<'a>>,
}

impl<'a> Follower<'a> {
    /// Запоминает предмет в первом кадре. `guided` — нейросеть и то, что она увидела в рамке.
    pub(super) fn start(
        eye: Eye,
        picture: &Texture,
        home: Area,
        guided: Option<(Guide<'a>, Shape)>,
    ) -> Result<Self> {
        let memory = eye.memorize(eye.look(picture)?, &home, Reach::Object)?;
        let (guide, shape) = guided.unzip();
        let mut trusted: Vec<bool> = memory.places.iter().map(Option::is_some).collect();
        if let Some(shape) = &shape {
            // В рамку попал и фон. Если на самом предмете точек хватает, остальные не нужны.
            let own = points_inside(&memory, shape);
            if count(&own) >= LEAST_PLACES {
                trusted = own;
            }
        }
        if count(&trusted) < LEAST_PLACES {
            return Err(EngineError::NothingToTrack);
        }
        Ok(Self {
            eye,
            home,
            first: Look {
                memory,
                motion: Motion::STILL,
                flat: Flat::first(),
                trusted,
                usual_share: None,
            },
            recent: None,
            motion: Motion::STILL,
            surface: Surface::new(home.corners()),
            speed: [0.0; 2],
            since_sure: 0,
            guide,
        })
    }

    /// Находит предмет в следующем кадре. Если не нашёл, отвечает, где он был бы по инерции.
    pub(super) fn step(&mut self, picture: &Texture) -> Result<Position> {
        let pyramid = self.eye.look(picture)?;
        self.surface.begin_frame();
        self.since_sure = self.since_sure.saturating_add(1);
        let coasted = self.motion.then(&Motion::shift(self.speed));
        let mut found = self.search(&pyramid, [coasted, self.motion], &|_| true)?;
        let mut shape = None;
        let mut is_whole = false;
        match self.ask(picture, found.as_ref())? {
            Opinion::Silent => {}
            Opinion::Hidden => found = None,
            Opinion::Seen(seen) => {
                let is_right = |motion: &Motion| self.is_at(&seen, motion);
                if !found
                    .as_ref()
                    .is_some_and(|(found, _)| is_right(&found.motion))
                {
                    // Трекер потерял предмет или уехал: ищем там, где его видит сеть.
                    found = self.search(&pyramid, self.guesses(&seen), &is_right)?;
                }
                let is_steady = self.settle(Some(&seen));
                if found.is_none() {
                    return self.rely_on(&seen, pyramid, &coasted, is_steady);
                }
                shape = Some(seen);
                is_whole = is_steady;
            }
        }
        let Some((found, is_recent)) = found else {
            self.move_to(coasted);
            self.speed = self.speed.map(|part| part * COASTING);
            return Ok(self.position(Trust::Hidden));
        };
        let (was, now) = (self.center(&self.motion), self.center(&found.motion));
        self.move_to(found.motion);
        self.tilt(&pyramid, &found, is_recent)?;
        // Место знаем точно, только когда точки едут вместе.
        let trust = if found.strength >= SURE {
            self.since_sure = 0;
            Trust::Sure
        } else {
            Trust::Doubtful
        };
        if let Some(shape) = shape.as_ref().filter(|_| is_whole && trust == Trust::Sure) {
            self.learn(shape, &found);
        }
        if found.is_in_view() {
            self.speed = [now[0] - was[0], now[1] - was[1]];
            let look = self.look_mut(is_recent);
            look.usual_share.get_or_insert(found.share);
            if self.is_worn(&found, is_recent) {
                self.remember_again(pyramid, &found, shape.as_ref())?;
            }
        }
        Ok(self.position(trust))
    }

    fn position(&self, trust: Trust) -> Position {
        Position {
            motion: self.motion,
            surface: self.surface.corners(),
            is_surface_sure: self.surface.is_sure(),
            trust,
        }
    }

    /// Предмет теперь здесь. Наклон, пока о нём ничего нового не известно, едет вместе с ним.
    fn move_to(&mut self, motion: Motion) {
        self.surface.carry(&self.motion, &motion);
        self.motion = motion;
    }

    /// Уточняет наклон предмета: сначала по точкам, которые уже нашлись, затем по виду из первого
    /// кадра. Второе не даёт погрешности копиться: сколько бы раз вид ни запоминали заново, углы
    /// сверяются с тем, что обвёл человек.
    fn tilt(&mut self, pyramid: &Pyramid, found: &Match, is_recent: bool) -> Result<()> {
        let mut flat = self.look_mut(is_recent).flat;
        self.surface
            .refine(&mut flat, &found.pairs, &found.motion, found.tolerance);
        self.look_mut(is_recent).flat = flat;
        let side = self.home.moved(&found.motion).shortest_side();
        let first = &mut self.first;
        let answer = self
            .eye
            .find(&first.memory, pyramid, self.surface.plane(), side)?;
        let (pairs, ..) = first.recognized(&answer);
        self.surface
            .hold(&mut first.flat, &pairs, &found.motion, found.tolerance);
        Ok(())
    }

    /// Спрашивает сеть, если она есть и пора.
    fn ask(&mut self, picture: &Texture, found: Option<&(Match, bool)>) -> Result<Opinion> {
        let Some(guide) = &mut self.guide else {
            return Ok(Opinion::Silent);
        };
        let confidence = match found {
            Some((found, _)) if found.strength >= SURE => Confidence::Sure,
            Some(_) => Confidence::Doubtful,
            None => Confidence::Lost,
        };
        let area = found.map(|(found, _)| self.home.moved(&found.motion));
        let opinion = guide.ask(picture, confidence, area.as_ref())?;
        if matches!(opinion, Opinion::Hidden) {
            guide.settle(None);
        }
        Ok(opinion)
    }

    fn settle(&mut self, shape: Option<&Shape>) -> bool {
        let guide = self.guide.as_mut();
        guide.is_some_and(|guide| guide.settle(shape))
    }

    /// Сеть и трекер видят один и тот же предмет целиком: запоминаем, какой он теперь для сети.
    fn learn(&mut self, shape: &Shape, found: &Match) {
        let area = self.home.moved(&found.motion);
        let size = self.eye.size();
        if let Some(guide) = &mut self.guide
            && !found.is_covered
            && area.is_within(size)
        {
            guide.learn(shape, &found.motion);
        }
    }

    /// Совпадает ли место после такого движения с тем, что видит сеть.
    fn is_at(&self, shape: &Shape, motion: &Motion) -> bool {
        let area = self.home.moved(motion);
        let guide = self.guide.as_ref();
        guide.is_none_or(|guide| guide.agrees(shape, &area))
    }

    /// Где искать предмет, который видит сеть: прежнего размера и такого, как у очертаний.
    /// Второе неверно, пока предмет виден не весь.
    fn guesses(&self, shape: &Shape) -> [Motion; 2] {
        let Some(guide) = &self.guide else {
            return [self.motion; 2];
        };
        let mut regrown = guide.growth(shape) / self.motion.scale().max(f64::EPSILON);
        let is_usual = (1.0 / LARGEST_GROWTH..=LARGEST_GROWTH).contains(&regrown);
        if self.since_sure <= SAME_SIZE_FRAMES && !is_usual {
            // Только что размер был точно известен: сеть узнала лишь часть предмета или лишнее.
            regrown = 1.0;
        }
        [1.0, regrown].map(|growth| {
            self.motion
                .carrying(guide.home_center(), shape.center, growth)
        })
    }

    /// Предмет видит только сеть: знакомых точек на нём не осталось. Место берём у неё, а новый вид
    /// запоминаем, когда предмет виден целиком: со следующего кадра его снова ведёт трекер.
    /// `coasted` — где предмет был бы по инерции.
    fn rely_on(
        &mut self,
        shape: &Shape,
        pyramid: Pyramid,
        coasted: &Motion,
        is_steady: bool,
    ) -> Result<Position> {
        if !is_steady && self.is_at(shape, coasted) {
            // Предмет уходит за край или за другой предмет. Середина видимого остатка — не его
            // середина, а инерция с остатком сходится.
            self.move_to(*coasted);
            return Ok(self.position(Trust::Doubtful));
        }
        let [same_size, regrown] = self.guesses(shape);
        self.move_to(if is_steady { regrown } else { same_size });
        self.surface.doubt();
        // Середина очертаний прыгает, пока предмет открывается: скорость по ней не посчитать.
        self.speed = [0.0; 2];
        if is_steady {
            let memory =
                self.eye
                    .memorize(pyramid, &self.home.moved(&self.motion), Reach::Object)?;
            let trusted = points_inside(&memory, shape);
            self.replace_look(memory, self.motion, trusted);
        }
        Ok(self.position(Trust::Doubtful))
    }

    fn center(&self, motion: &Motion) -> [f64; 2] {
        motion.apply(self.home.center)
    }

    fn look_mut(&mut self, is_recent: bool) -> &mut Look {
        match &mut self.recent {
            Some(recent) if is_recent => recent,
            _ => &mut self.first,
        }
    }

    /// Лучшее совпадение и то, со свежим ли видом оно. Уверенный ответ прекращает поиск.
    /// Движения, которые `is_possible` отвергает, не рассматриваются.
    fn search(
        &self,
        pyramid: &Pyramid,
        guesses: [Motion; 2],
        is_possible: &dyn Fn(&Motion) -> bool,
    ) -> Result<Option<(Match, bool)>> {
        let mut best: Option<(Match, bool)> = None;
        let looks = self.recent.iter().map(|look| (look, true));
        for (look, is_recent) in looks.chain([(&self.first, false)]) {
            for guess in guesses {
                let found = self.compare(look, pyramid, &guess)?;
                let Some(found) = found.filter(|found| is_possible(&found.motion)) else {
                    continue;
                };
                let is_found = found.is_in_view();
                if best
                    .as_ref()
                    .is_none_or(|(known, _)| known.strength < found.strength)
                {
                    best = Some((found, is_recent));
                }
                if is_found {
                    return Ok(best);
                }
            }
        }
        Ok(best)
    }

    /// Сравнивает кадр с одним видом. `None` — предмета здесь нет.
    fn compare(&self, look: &Look, pyramid: &Pyramid, guess: &Motion) -> Result<Option<Match>> {
        let Some(from_look) = look.motion.back() else {
            return Ok(None);
        };
        let expected = from_look.then(guess);
        let side = self.home.moved(guess).shortest_side();
        let found = self
            .eye
            .find(&look.memory, pyramid, &expected.projection(), side)?;
        let (pairs, numbers, looked_for) = look.recognized(&found);
        // На крупном предмете перспектива сильнее раздвигает точки.
        let tolerance = (1.0 + side * 0.006).min(5.0);
        let Some(agreement) = agree(&pairs, &expected, tolerance, Whose::Object) else {
            return Ok(None);
        };
        let motion = look.motion.then(&agreement.motion);
        let growth = motion.scale() / guess.scale().max(f64::EPSILON);
        let share = agreement.agreed.len() as f64 / looked_for.max(1) as f64;
        let strength = share / look.usual_share.unwrap_or(share);
        let is_plausible = (1.0 / LARGEST_GROWTH..=LARGEST_GROWTH).contains(&growth);
        let is_enough = look.usual_share.is_some() || share >= LEAST_SHARE;
        if !is_plausible || !is_enough || strength < DOUBTFUL {
            return Ok(None);
        }
        let together = agreement.agreed.len() as f64 / pairs.len().max(1) as f64;
        let agreed = agreement.agreed.iter().map(|number| pairs[*number].after);
        Ok(Some(Match {
            motion,
            strength,
            share,
            recognized: pairs.len() as f64 / looked_for.max(1) as f64,
            agreed: agreed.collect(),
            is_covered: together >= TOGETHER && look.is_covered(&numbers, &found),
            pairs,
            tolerance,
        }))
    }

    /// Пора ли запомнить вид заново. Без нужды этого не делаем: каждая замена копит погрешность.
    fn is_worn(&self, found: &Match, is_recent: bool) -> bool {
        let look = match &self.recent {
            Some(recent) if is_recent => recent,
            _ => &self.first,
        };
        let Some(since) = look.motion.back().map(|back| back.then(&found.motion)) else {
            return false;
        };
        let scale = since.scale();
        // Пока закрытый предмет узнаётся, его вид не трогаем: в память попал бы тот, кто закрывает.
        let worn = if found.is_covered { NEARLY_LOST } else { WORN };
        found.strength < worn
            || !(1.0 / RESCALED..=RESCALED).contains(&scale)
            || since.rotation_degrees().abs() > TURNED_DEGREES
    }

    /// Запоминает нынешний вид. Новым точкам верим только рядом с теми, что сошлись сейчас:
    /// иначе в память попало бы то, что закрывает предмет. Очертания от сети, если они есть,
    /// отсекают и фон.
    fn remember_again(
        &mut self,
        pyramid: Pyramid,
        found: &Match,
        shape: Option<&Shape>,
    ) -> Result<()> {
        let area = self.home.moved(&found.motion);
        let memory = self.eye.memorize(pyramid, &area, Reach::Object)?;
        let cells = if found.is_covered {
            SAME_CELLS
        } else {
            NEAR_CELLS
        };
        let near = cells * area.longest_side() / GRID as f64;
        let is_near = |place: &[f64; 2]| {
            let mut agreed = found.agreed.iter();
            agreed.any(|point| (point[0] - place[0]).hypot(point[1] - place[1]) <= near)
        };
        let mut trusted: Vec<bool> = memory
            .places
            .iter()
            .map(|place| place.as_ref().is_some_and(is_near))
            .collect();
        if let Some(shape) = shape {
            let own = points_inside(&memory, shape);
            trusted
                .iter_mut()
                .zip(own)
                .for_each(|(is_trusted, is_own)| *is_trusted &= is_own);
        }
        self.replace_look(memory, found.motion, trusted);
        Ok(())
    }

    /// Меняет свежий вид, если на новом есть за что держаться.
    fn replace_look(&mut self, memory: Memory, motion: Motion, trusted: Vec<bool>) {
        if count(&trusted) >= LEAST_PLACES {
            self.recent = Some(Look {
                memory,
                motion,
                flat: self.surface.flat(),
                trusted,
                usual_share: None,
            });
        }
    }
}

/// Какие из точек лежат на самом предмете.
fn points_inside(memory: &Memory, shape: &Shape) -> Vec<bool> {
    let places = memory.places.iter();
    places
        .map(|place| place.is_some_and(|place| shape.contains(place)))
        .collect()
}

fn count(trusted: &[bool]) -> usize {
    trusted.iter().filter(|is_trusted| **is_trusted).count()
}
