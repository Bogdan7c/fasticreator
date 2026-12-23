//! Нейросеть рядом с обычным трекером. Она узнаёт предмет целиком, поэтому видит, что его закрыли
//! или что трекер уверенно уехал не туда. Но кадр она смотрит уменьшенным и считает долго:
//! точное движение остаётся за трекером, а сеть спрашивают время от времени.
use super::{eye::Area, motion::Motion};
use crate::error::{EngineError, Result};
use gpu::{Gpu, Texture};
use neural::{
    Neural, NeuralError, Urgency,
    follow::{Lookout, Prompt, Silhouette},
};
use std::{num::NonZeroU32, path::PathBuf, time::Duration};

/// Как часто искать закрытый предмет, если свой шаг не задан: на каждом пятом кадре.
const HIDDEN_STEP: NonZeroU32 = NonZeroU32::new(5).unwrap();
/// Трекер на верном месте, если в его рамку попадает хотя бы такая часть предмета от той, что
/// была в ней вначале. Доля, а не середина: у выглянувшего предмета видна только его часть.
const SAME_PLACE: f64 = 0.6;
/// Настолько площадь может отличаться от прошлой, чтобы считать, что предмет виден целиком, а не
/// открывается или прячется.
const STEADY_AREA: f64 = 1.1;
/// Дольше исправная видеокарта один кадр не считает, даже если занята другими заданиями.
const PATIENCE: Duration = Duration::from_secs(60);

/// Когда спрашивать сеть. На первом кадре её спрашивают всегда.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LookPace {
    /// На каждом таком по счёту кадре и всегда, когда трекер сомневается. Единица — на каждом.
    Every(NonZeroU32),
    /// Только когда трекер сомневается.
    WhenInDoubt,
}

/// Какой сетью узнавать предмет и как часто.
#[derive(Clone, Debug, PartialEq)]
pub struct Recognition {
    /// Папка с файлами модели.
    pub model: PathBuf,
    pub pace: LookPace,
}

/// Что сеть увидела в кадре.
pub(super) enum Sight {
    Seen(Silhouette),
    Hidden,
    /// Вместо ответа мусор, и память о предмете испорчена вместе с ним.
    Garbled,
}

/// Тот, кто узнаёт предмет. Кадры показывают по порядку.
pub(super) trait Scout {
    fn look(&mut self, picture: &Texture, prompt: Prompt) -> Result<Sight>;
}

impl Scout for Lookout {
    fn look(&mut self, picture: &Texture, prompt: Prompt) -> Result<Sight> {
        // Человек ждёт путь, а каждый взгляд короткий: распознавание речи впрок его пропускает.
        let ticket = Self::look(self, Urgency::Interactive, picture, prompt)?;
        let look = ticket.wait(PATIENCE).unwrap_or(Err(NeuralError::Stopped))?;
        if !look.silhouette.is_sound() {
            eprintln!(
                "Слежение: память сети испорчена, предмет покажем ей заново: {:?}",
                look.verdict
            );
            return Ok(Sight::Garbled);
        }
        Ok(if look.verdict.is_seen {
            Sight::Seen(look.silhouette)
        } else {
            Sight::Hidden
        })
    }
}

/// Заводит того, кто узнаёт предмет: у каждого направления память своя.
pub(super) type HireScout<'a> = &'a dyn Fn() -> Result<Option<(Box<dyn Scout>, LookPace)>>;

pub(super) fn hire(
    gpu: &Gpu,
    neural: &Neural,
    recognition: Option<&Recognition>,
) -> Result<Option<(Box<dyn Scout>, LookPace)>> {
    let Some(Recognition { model, pace }) = recognition else {
        return Ok(None);
    };
    let lookout =
        Lookout::open(gpu.clone(), neural.clone(), model.clone()).map_err(EngineError::from)?;
    Ok(Some((Box::new(lookout), *pace)))
}

/// Очертания предмета в пикселях кадра.
pub(super) struct Shape {
    silhouette: Silhouette,
    size: [f64; 2],
    pub(super) center: [f64; 2],
    /// Площадь в пикселях.
    area: f64,
}

impl Shape {
    /// `None` — ни одной точки.
    fn new(silhouette: Silhouette, size: [f64; 2]) -> Option<Self> {
        let extent = silhouette.extent()?;
        Some(Self {
            silhouette,
            size,
            center: [0, 1].map(|axis| extent.center[axis] * size[axis]),
            area: extent.area * size[0] * size[1],
        })
    }

    pub(super) fn contains(&self, point: [f64; 2]) -> bool {
        self.silhouette
            .contains([0, 1].map(|axis| point[axis] / self.size[axis]))
    }

    /// Какая часть предмета лежит в области.
    fn share_inside(&self, area: &Area) -> f64 {
        self.silhouette
            .share_where(|share| area.contains([0, 1].map(|axis| share[axis] * self.size[axis])))
    }
}

/// Насколько уверен в кадре обычный трекер.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Confidence {
    Sure,
    Doubtful,
    Lost,
}

/// Что сказала сеть.
pub(super) enum Opinion {
    /// Её не спрашивали.
    Silent,
    Hidden,
    Seen(Shape),
}

pub(super) struct Guide {
    scout: Box<dyn Scout>,
    pace: LookPace,
    size: [f64; 2],
    /// Предмет, каким сеть видела его в последний раз вместе с уверенным трекером. Всё пересчитано
    /// к первому кадру.
    home: HomeShape,
    /// Сколько кадров прошло после взгляда, считая нынешний.
    since: u32,
    /// Площадь при последнем взгляде. `None` — предмета тогда не было видно.
    last_area: Option<f64>,
    /// Память сети испорчена: пока предмет не покажут заново, её ответам верить нельзя.
    is_blind: bool,
}

struct HomeShape {
    center: [f64; 2],
    area: f64,
    /// Какая его часть попала в рамку, которую обвёл человек. Это число всегда из первого кадра.
    share_inside: f64,
}

impl Guide {
    /// Показывает сети предмет. `None` — в рамке она ничего не узнала, и помочь не сможет.
    pub(super) fn start(
        (mut scout, pace): (Box<dyn Scout>, LookPace),
        size: [f64; 2],
        picture: &Texture,
        area: &Area,
    ) -> Result<Option<(Self, Shape)>> {
        let Sight::Seen(silhouette) = scout.look(picture, Prompt::Box(area.bounds(size)))? else {
            return Ok(None);
        };
        let Some(shape) = Shape::new(silhouette, size) else {
            return Ok(None);
        };
        let share_inside = shape.share_inside(area);
        if share_inside <= 0.0 {
            return Ok(None);
        }
        let guide = Self {
            scout,
            pace,
            size,
            home: HomeShape {
                center: shape.center,
                area: shape.area,
                share_inside,
            },
            since: 0,
            last_area: Some(shape.area),
            is_blind: false,
        };
        Ok(Some((guide, shape)))
    }

    /// Спрашивает сеть, если пора. `area` — где предмет по мнению трекера.
    pub(super) fn ask(
        &mut self,
        picture: &Texture,
        tracker: Confidence,
        area: Option<&Area>,
    ) -> Result<Opinion> {
        self.since += 1;
        if self.is_blind {
            return self.show_again(picture, area.filter(|_| tracker == Confidence::Sure));
        }
        if !self.is_due(tracker) {
            return Ok(Opinion::Silent);
        }
        self.since = 0;
        Ok(match self.scout.look(picture, Prompt::Same)? {
            Sight::Seen(silhouette) => {
                Shape::new(silhouette, self.size).map_or(Opinion::Hidden, Opinion::Seen)
            }
            Sight::Hidden => Opinion::Hidden,
            Sight::Garbled => {
                self.is_blind = true;
                Opinion::Silent
            }
        })
    }

    /// Показывает предмет заново там, где в нём уверен трекер. До тех пор он ведёт предмет один.
    fn show_again(&mut self, picture: &Texture, sure: Option<&Area>) -> Result<Opinion> {
        let Some(area) = sure.filter(|_| self.since >= self.step().get()) else {
            return Ok(Opinion::Silent);
        };
        self.since = 0;
        let prompt = Prompt::Box(area.bounds(self.size));
        let Sight::Seen(silhouette) = self.scout.look(picture, prompt)? else {
            return Ok(Opinion::Silent);
        };
        self.is_blind = false;
        Ok(Shape::new(silhouette, self.size).map_or(Opinion::Silent, Opinion::Seen))
    }

    /// Через сколько кадров повторять взгляд, пока трекеру помочь некому.
    fn step(&self) -> NonZeroU32 {
        match self.pace {
            LookPace::Every(step) => step,
            LookPace::WhenInDoubt => HIDDEN_STEP,
        }
    }

    fn is_due(&self, tracker: Confidence) -> bool {
        let is_turn = self.since >= self.step().get();
        if self.last_area.is_none() {
            // Предмет закрыт. Если трекеру показалось, что он вернулся, проверяем сразу.
            return tracker != Confidence::Lost || is_turn;
        }
        let is_regular = matches!(self.pace, LookPace::Every(_));
        tracker != Confidence::Sure || (is_regular && is_turn)
    }

    /// Запоминает ответ. Отвечает, виден ли предмет целиком: его площадь второй взгляд подряд
    /// почти не меняется.
    pub(super) fn settle(&mut self, shape: Option<&Shape>) -> bool {
        let area = shape.map(|shape| shape.area);
        let is_steady = self
            .last_area
            .zip(area)
            .is_some_and(|(last, area)| (1.0 / STEADY_AREA..=STEADY_AREA).contains(&(area / last)));
        self.last_area = area;
        is_steady
    }

    /// Трекер уверен, и сеть с ним согласна: запоминаем, какой она видит этот предмет теперь.
    /// Очертания меняются вместе с поворотом предмета, и по первому кадру размер вышел бы неверным.
    pub(super) fn learn(&mut self, shape: &Shape, motion: &Motion) {
        let scale = motion.scale();
        if let Some(back) = motion.back().filter(|_| scale > 0.0) {
            self.home.center = back.apply(shape.center);
            self.home.area = shape.area / (scale * scale);
        }
    }

    /// Там ли рамка трекера, где сеть видит предмет.
    pub(super) fn agrees(&self, shape: &Shape, area: &Area) -> bool {
        shape.share_inside(area) >= SAME_PLACE * self.home.share_inside
    }

    /// Середина предмета, пересчитанная к первому кадру.
    pub(super) const fn home_center(&self) -> [f64; 2] {
        self.home.center
    }

    /// Во сколько раз предмет теперь больше, чем в первом кадре, если виден целиком.
    pub(super) fn growth(&self, shape: &Shape) -> f64 {
        (shape.area / self.home.area).sqrt()
    }
}
