//! Ведёт предмет от кадра к кадру: помнит его вид, судит, он ли это, и ищет снова после потери.
use super::{
    Trust,
    eye::{Area, Eye, GRID, Memory, Pyramid},
    motion::{Motion, Pair, agree},
};
use crate::error::{EngineError, Result};
use gpu::Texture;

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
/// При таком изменении размера и поворота прежний вид уже плохо похож на нынешний.
const RESCALED: f64 = 1.25;
const TURNED_DEGREES: f64 = 12.0;
/// За один кадр предмет не вырастает и не сжимается сильнее.
const LARGEST_GROWTH: f64 = 1.35;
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
    /// Какие точки точно лежат на предмете.
    trusted: Vec<bool>,
    /// Какая доля точек сходится, когда предмет виден целиком: остальные стоят на фоне.
    usual_share: Option<f64>,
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
    /// Где эти точки стоят в новом кадре.
    agreed: Vec<[f64; 2]>,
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
    pub(super) trust: Trust,
}

pub(super) struct Follower {
    eye: Eye,
    /// Рамка в первом кадре.
    home: Area,
    first: Look,
    /// Более свежий вид, если первый устарел.
    recent: Option<Look>,
    /// Последнее известное движение от первого кадра.
    motion: Motion,
    /// Сдвиг середины предмета за кадр.
    speed: [f64; 2],
}

impl Follower {
    /// Запоминает предмет в первом кадре.
    pub(super) fn start(eye: Eye, picture: &Texture, home: Area) -> Result<Self> {
        let memory = eye.memorize(eye.look(picture)?, &home)?;
        let trusted: Vec<bool> = memory.places.iter().map(Option::is_some).collect();
        if count(&trusted) < LEAST_PLACES {
            return Err(EngineError::NothingToTrack);
        }
        Ok(Self {
            eye,
            home,
            first: Look {
                memory,
                motion: Motion::STILL,
                trusted,
                usual_share: None,
            },
            recent: None,
            motion: Motion::STILL,
            speed: [0.0; 2],
        })
    }

    /// Находит предмет в следующем кадре. Если не нашёл, отвечает, где он был бы по инерции.
    pub(super) fn step(&mut self, picture: &Texture) -> Result<Position> {
        let pyramid = self.eye.look(picture)?;
        let coasted = self.motion.then(&Motion::shift(self.speed));
        let Some((found, is_recent)) = self.search(&pyramid, [coasted, self.motion])? else {
            self.motion = coasted;
            self.speed = self.speed.map(|part| part * COASTING);
            return Ok(Position {
                motion: self.motion,
                trust: Trust::Hidden,
            });
        };
        let (was, now) = (self.center(&self.motion), self.center(&found.motion));
        self.motion = found.motion;
        // Место знаем точно, только когда точки едут вместе.
        let trust = if found.strength >= SURE {
            Trust::Sure
        } else {
            Trust::Doubtful
        };
        if found.is_in_view() {
            self.speed = [now[0] - was[0], now[1] - was[1]];
            let look = self.look_mut(is_recent);
            look.usual_share.get_or_insert(found.share);
            if self.is_worn(&found, is_recent) {
                self.remember_again(pyramid, &found)?;
            }
        }
        Ok(Position {
            motion: self.motion,
            trust,
        })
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
    fn search(&self, pyramid: &Pyramid, guesses: [Motion; 2]) -> Result<Option<(Match, bool)>> {
        let mut best: Option<(Match, bool)> = None;
        let looks = self.recent.iter().map(|look| (look, true));
        for (look, is_recent) in looks.chain([(&self.first, false)]) {
            for guess in guesses {
                let Some(found) = self.compare(look, pyramid, &guess)? else {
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
        let found = self.eye.find(&look.memory, pyramid, &expected, side)?;
        let mut pairs = Vec::new();
        let mut looked_for = 0_usize;
        for ((place, found), is_trusted) in look.memory.places.iter().zip(&found).zip(&look.trusted)
        {
            let Some(before) = place.filter(|_| *is_trusted) else {
                continue;
            };
            looked_for += 1;
            if found.is_inside && found.likeness >= SAME_PATTERN {
                pairs.push(Pair {
                    before,
                    after: found.at,
                });
            }
        }
        // На крупном предмете перспектива сильнее раздвигает точки.
        let tolerance = (1.0 + side * 0.006).min(5.0);
        let Some(agreement) = agree(&pairs, &expected, tolerance) else {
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
        let agreed = agreement.agreed.iter().map(|number| pairs[*number].after);
        Ok(Some(Match {
            motion,
            strength,
            share,
            recognized: pairs.len() as f64 / looked_for.max(1) as f64,
            agreed: agreed.collect(),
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
        found.strength < WORN
            || !(1.0 / RESCALED..=RESCALED).contains(&scale)
            || since.rotation_degrees().abs() > TURNED_DEGREES
    }

    /// Запоминает нынешний вид. Новым точкам верим только рядом с теми, что сошлись сейчас:
    /// иначе в память попало бы то, что закрывает предмет.
    fn remember_again(&mut self, pyramid: Pyramid, found: &Match) -> Result<()> {
        let area = self.home.moved(&found.motion);
        let memory = self.eye.memorize(pyramid, &area)?;
        let near = NEAR_CELLS * area.longest_side() / GRID as f64;
        let is_near = |place: &[f64; 2]| {
            let mut agreed = found.agreed.iter();
            agreed.any(|point| (point[0] - place[0]).hypot(point[1] - place[1]) <= near)
        };
        let trusted: Vec<bool> = memory
            .places
            .iter()
            .map(|place| place.as_ref().is_some_and(is_near))
            .collect();
        if count(&trusted) >= LEAST_PLACES {
            self.recent = Some(Look {
                memory,
                motion: found.motion,
                trusted,
                usual_share: None,
            });
        }
        Ok(())
    }
}

fn count(trusted: &[bool]) -> usize {
    trusted.iter().filter(|is_trusted| **is_trusted).count()
}
