//! Цепочка эффектов над одной картинкой. Копит шаги и рисует их как можно меньшим числом
//! проходов.
use super::{Input, Parameters, Program, Reads, program::Clock, shader::EffectShader};
use crate::effect_cost::EffectCost;
use crate::time::MediaTime;
use crate::{
    error::{EngineError, Result},
    render::{
        colour::{Picture, Space},
        colour_path::{ColourStep, Conversion, Development, SourceColour, note_steps},
        machine::Standing,
        passes::{Passes, TRANSPARENT, canvas},
    },
    timeline::PixelSize,
};
use color::Tone;
use effect_catalog::Effect;
use gpu::{Draw, Graph, Image, Load, Sampler};
use std::sync::Arc;

/// Сколько картинок читает один проход. Любой драйвер обязан принять 16; запас оставлен
/// тому, что добавит сам рендер.
const MAX_TEXTURES: usize = 12;

/// Эффекту, который не переход, идти некуда: он уже на месте.
const ARRIVED: f32 = 1.0;

/// Дополнительная картинка эффекта.
#[derive(Clone, Copy, Debug)]
enum Extra {
    Colour(Picture),
    /// Таблица или маска: числа в ней — не цвет.
    Data(Image),
}

impl Extra {
    const fn image(self) -> Image {
        match self {
            Self::Colour(picture) => picture.image,
            Self::Data(image) => image,
        }
    }

    const fn kind(self) -> Input {
        match self {
            Self::Colour(picture) => Input::Colour(picture.space),
            Self::Data(_) => Input::Data,
        }
    }
}

/// Один эффект с готовыми значениями ручек.
pub(in crate::render) struct Step {
    /// Подпись для профайлера.
    pub(super) label: &'static str,
    /// Чья это работа: номер правки документа. `None` — шаг самого рисовальщика.
    origin: Option<u64>,
    pub(super) shader: EffectShader,
    /// Картинки главной функции, кроме той, над которой работает цепочка.
    extras: Vec<Extra>,
    pub(super) parameters: Parameters,
    /// Размер картинки, которую шаг рисует. `None` — размер всей цепочки.
    size: Option<PixelSize>,
    cost: EffectCost,
    /// Время эффекта в секундах. `None` — шейдер о нём не спрашивает.
    time: Option<f32>,
    /// Память инструмента, если проход её читает.
    standing: Option<Arc<Standing>>,
    /// Как проявлен кадр файла, если шаг его проявляет.
    developed: Option<(SourceColour, Development)>,
}

impl Step {
    pub(in crate::render) fn new(
        label: &'static str,
        shader: impl Into<EffectShader>,
        parameters: Parameters,
    ) -> Self {
        Self {
            label,
            origin: None,
            shader: shader.into(),
            extras: Vec::new(),
            parameters,
            size: None,
            cost: EffectCost::BUILT_IN,
            time: None,
            standing: None,
            developed: None,
        }
    }

    /// Шаг проявляет кадр файла, и прочитан он вот так.
    pub(in crate::render) const fn developing(
        mut self,
        source: SourceColour,
        development: Development,
    ) -> Self {
        self.developed = Some((source, development));
        self
    }

    pub(in crate::render) const fn developed(&self) -> Option<(SourceColour, Development)> {
        self.developed
    }

    /// Цена эффекта, которому принадлежит шаг: дорогой проход рисуется частями.
    pub(in crate::render) const fn costing(mut self, cost: EffectCost) -> Self {
        self.cost = cost;
        self
    }

    /// Шаг рисует на холсте другого размера. Следующий шаг без своего размера вернёт прежний.
    pub(in crate::render) const fn sized(mut self, size: PixelSize) -> Self {
        self.size = Some(size);
        self
    }

    /// Картинки, числа которых эффект разбирает сам: таблица, маска, плоскости декодера.
    pub(in crate::render) fn with_data(mut self, images: impl IntoIterator<Item = Image>) -> Self {
        self.extras.extend(images.into_iter().map(Extra::Data));
        self
    }

    /// Цветная картинка: эффект получит цвет той же точки в том виде, в каком просит.
    pub(in crate::render) fn with_picture(mut self, picture: Picture) -> Self {
        self.extras.push(Extra::Colour(picture));
        self
    }

    /// Проход читает память инструмента, поэтому рисуется отдельно от соседей.
    pub(in crate::render) fn recalling(mut self, standing: Arc<Standing>) -> Self {
        self.standing = Some(standing);
        self
    }

    pub(in crate::render) const fn label(&self) -> &'static str {
        self.label
    }

    pub(in crate::render) const fn origin(&self) -> Option<u64> {
        self.origin
    }

    pub(super) fn recalls(&self) -> Option<&Arc<Effect>> {
        self.standing.as_ref().map(|standing| standing.effect())
    }

    pub(super) fn inputs(&self) -> Vec<Input> {
        self.extras.iter().map(|extra| extra.kind()).collect()
    }
}

/// Часть цепочки, которая рисуется одним проходом.
#[derive(Clone, Copy)]
pub(in crate::render) struct Section<'a> {
    /// Вид цвета картинки, с которой она начинается. `None` — картинку даёт первый шаг.
    pub(super) start: Option<Space>,
    /// Без шагов проход только переводит цвет.
    pub(super) steps: &'a [Step],
    /// В каком виде отдать цвет. `None` — в каком он останется после последнего шага.
    pub(super) end: Option<Space>,
}

pub(in crate::render) struct Chain {
    /// Уже нарисованная картинка. `None` — её рисует первый из `steps`.
    picture: Option<Picture>,
    /// Размер этой картинки: посреди цепочки она бывает уменьшенной.
    picture_size: PixelSize,
    size: PixelSize,
    tone: Tone,
    /// Сколько секунд уже идёт клип.
    time: f64,
    /// На сколько секунд следующие шаги опережают клип.
    head_start: f64,
    /// Доля пройденного пути, если цепочка — переход.
    progress: f32,
    /// Правка, которой принадлежат следующие шаги.
    origin: Option<u64>,
    /// Шаги, которые ещё не нарисованы и поместятся в один проход.
    steps: Vec<Step>,
    /// Эффекты, которые применить не удалось: картинка без них лучше чёрного экрана.
    failures: Vec<EngineError>,
}

impl Chain {
    /// Цепочка над готовой картинкой.
    pub(in crate::render) fn over(picture: Picture, size: PixelSize) -> Self {
        Self {
            tone: picture.tone,
            time: 0.0,
            head_start: 0.0,
            progress: ARRIVED,
            picture: Some(picture),
            picture_size: size,
            size,
            origin: None,
            steps: Vec::new(),
            failures: Vec::new(),
        }
    }

    /// Цепочка, которую начинает сам источник: `first` получает картинку из своих текстур, а
    /// `tone` говорит, как его свет показывают на экране.
    pub(in crate::render) fn from_source(first: Step, size: PixelSize, tone: Tone) -> Self {
        Self {
            tone,
            time: 0.0,
            head_start: 0.0,
            progress: ARRIVED,
            picture: None,
            picture_size: size,
            size,
            origin: None,
            steps: vec![first],
            failures: Vec::new(),
        }
    }

    /// Как свет картинки показывают на экране.
    pub(in crate::render) const fn tone(&self) -> Tone {
        self.tone
    }

    pub(in crate::render) const fn size(&self) -> PixelSize {
        self.size
    }

    /// Сколько секунд идёт клип: по этому времени живут эффекты, которые движутся сами.
    pub(in crate::render) const fn set_time(&mut self, seconds: f64) {
        self.time = seconds;
    }

    pub(in crate::render) const fn set_progress(&mut self, progress: f32) {
        self.progress = progress;
    }

    /// Дальше цепочка работает над другой картинкой. Всё, что нарисовано до этого, остаётся у
    /// того, кто забрал его через `settle`.
    pub(in crate::render) fn start_over(&mut self, graph: &Graph, picture: Picture) {
        self.steps.clear();
        let size = graph.size(picture.image);
        self.picture_size = PixelSize {
            width: size.width,
            height: size.height,
        };
        self.picture = Some(picture);
    }

    /// Следующие шаги принадлежат эффекту, который к началу клипа шёл уже `head_start`: у клипа
    /// отрезали начало, а движение эффекта прыгать не должно.
    pub(in crate::render) fn run_ahead(&mut self, head_start: MediaTime) {
        self.head_start = head_start.as_secs_f64();
    }

    /// Следующие шаги делает эта правка документа.
    pub(in crate::render) const fn belong_to(&mut self, effect: Option<u64>) {
        self.origin = effect;
    }

    /// Размер картинки, которую получит следующий шаг.
    pub(in crate::render) fn reached_size(&self) -> PixelSize {
        let last = self.steps.last();
        last.map_or(self.picture_size, |step| self.size_of(step))
    }

    pub(in crate::render) fn fail(&mut self, error: EngineError) {
        self.failures.push(error);
    }

    /// Ничего не изменилось: цепочка — это всё ещё исходная картинка `original`.
    pub(in crate::render) fn is_still(&self, original: Picture) -> bool {
        self.steps.is_empty() && self.picture == Some(original)
    }

    /// Дорисовывает накопленное и отдаёт картинку: с ней потом сравнят или смешают результат.
    /// Цвет остаётся в том виде, в каком его оставил последний эффект: лишний перевод не нужен.
    pub(in crate::render) fn settle(
        &mut self,
        passes: &mut Passes,
        graph: &mut Graph,
    ) -> Result<Picture> {
        self.draw(passes, graph, None)?;
        self.drawn()
    }

    /// То же, но цвет нужен именно вида `space`.
    pub(in crate::render) fn settle_as(
        &mut self,
        passes: &mut Passes,
        graph: &mut Graph,
        space: Space,
    ) -> Result<Picture> {
        self.draw(passes, graph, Some((space, Conversion::MixNeeds)))?;
        self.drawn()
    }

    fn drawn(&self) -> Result<Picture> {
        // Без источника `draw` уже вернул бы его ошибку.
        self.picture
            .ok_or_else(|| EngineError::Gpu("у цепочки эффектов нет источника".into()))
    }

    /// Добавляет эффект. Рисует накопленное, только если ему нужна готовая картинка.
    pub(in crate::render) fn push(
        &mut self,
        passes: &mut Passes,
        graph: &mut Graph,
        mut step: Step,
    ) -> Result<()> {
        let signature = match passes.signature(&step) {
            Ok(signature) => signature,
            Err(error) => {
                self.fail(error.into());
                return Ok(());
            }
        };
        // Картинку, которую шейдер читает сам, перевести по дороге нельзя: она нужна готовой.
        for (extra, wanted) in step.extras.iter_mut().zip(signature.inputs()) {
            if let (Extra::Colour(picture), Input::Picture(space)) = (extra, wanted) {
                *picture = converted(passes, graph, *picture, *space)?;
            }
        }
        step.origin = step.origin.or(self.origin);
        step.time = signature
            .moves
            .then_some((self.time + self.head_start) as f32);
        // Часы у прохода одни на всех.
        let clocks = self.steps.iter().filter_map(|old| old.time);
        let disagrees = step
            .time
            .is_some_and(|time| clocks.into_iter().any(|other| other != time));
        // Одна картинка — сама цепочка.
        let taken: usize = 1 + self.steps.iter().map(|old| old.extras.len()).sum::<usize>();
        if signature.reads == Reads::Area {
            // Картинка сразу готовится в нужном виде: переводить каждую выборку вышло бы дороже.
            let wanted = signature.takes;
            self.draw(passes, graph, wanted.map(|it| (it, Conversion::StepNeeds)))?;
        } else if disagrees
            || step.standing.is_some()
            || self.steps.iter().any(|old| old.standing.is_some())
            || taken + step.extras.len() > MAX_TEXTURES
            || self
                .steps
                .first()
                .is_some_and(|first| self.size_of(first) != self.size_of(&step))
        {
            self.draw(passes, graph, None)?;
        }
        self.steps.push(step);
        Ok(())
    }

    /// Дорисовывает остаток и отдаёт картинку, готовую лечь на холст, а с ней — ошибки эффектов,
    /// которые не получились.
    pub(in crate::render) fn finish(
        mut self,
        passes: &mut Passes,
        graph: &mut Graph,
    ) -> Result<(Image, Vec<EngineError>)> {
        let shrunk = |step: &Step| self.size_of(step) != self.size;
        if self.steps.first().is_some_and(shrunk) {
            // Растягивать надо свет: растянутый сигнал экрана искажает плавные края.
            self.draw(passes, graph, None)?;
        }
        let canvas = Some((Space::Screen, Conversion::CanvasNeeds));
        self.draw(passes, graph, canvas)?;
        if self.picture_size != self.size {
            self.convert(passes, graph, Space::Screen)?;
        }
        Ok((self.drawn()?.image, self.failures))
    }

    /// `wanted` — в каком виде и зачем нужен результат; `None` — всё равно.
    fn draw(
        &mut self,
        passes: &mut Passes,
        graph: &mut Graph,
        wanted: Option<(Space, Conversion)>,
    ) -> Result<()> {
        let end = wanted.map(|(space, _)| space);
        let steps = std::mem::take(&mut self.steps);
        let whole = Section {
            start: self.space(),
            steps: &steps,
            end,
        };
        if steps.len() > 1
            && let Some(program) = passes.fused(whole)
        {
            note_steps(passes, self.space(), &steps, wanted);
            self.run(graph, &program, &steps);
            return Ok(());
        }
        for (index, step) in steps.iter().enumerate() {
            let alone = Section {
                start: self.space(),
                steps: std::slice::from_ref(step),
                // Перевод достаётся последнему: остальные передают цвет друг другу как есть.
                end: end.filter(|_| index + 1 == steps.len()),
            };
            match passes.single(alone) {
                Ok(program) => {
                    let wanted = wanted.filter(|_| alone.end.is_some());
                    note_steps(passes, alone.start, alone.steps, wanted);
                    self.run(graph, &program, alone.steps);
                }
                // Не проявился сам источник: показывать нечего.
                Err(error) if self.picture.is_none() => return Err(error.into()),
                Err(error) => {
                    passes.note(|| ColourStep::Failed {
                        label: step.label.to_owned(),
                        effect: step.origin,
                    });
                    self.fail(error.into());
                }
            }
        }
        // Последний эффект не получился, или рисовать было нечего.
        match (self.space(), end) {
            (Some(space), Some(end)) if space != end => {
                note_steps(passes, Some(space), &[], wanted);
                self.convert(passes, graph, end)
            }
            _ => Ok(()),
        }
    }

    /// Проход без эффектов: переводит цвет в `wanted` и возвращает картинке размер цепочки.
    fn convert(&mut self, passes: &mut Passes, graph: &mut Graph, wanted: Space) -> Result<()> {
        let conversion = Section {
            start: self.space(),
            steps: &[],
            end: Some(wanted),
        };
        let program = passes.single(conversion)?;
        self.run(graph, &program, conversion.steps);
        Ok(())
    }

    fn size_of(&self, step: &Step) -> PixelSize {
        step.size.unwrap_or(self.size)
    }

    fn space(&self) -> Option<Space> {
        self.picture.map(|picture| picture.space)
    }

    /// Рисует шаги одним проходом; результат становится картинкой цепочки.
    fn run(&mut self, graph: &mut Graph, program: &Program, steps: &[Step]) {
        // У всех шагов прохода размер один: за этим следит `push`.
        let size = steps.first().map_or(self.size, |step| self.size_of(step));
        let target = canvas(graph, size);
        let labels: Vec<_> = steps.iter().map(|step| step.label).collect();
        let label = if labels.is_empty() {
            "Color conversion".to_owned()
        } else {
            labels.join(" + ")
        };
        let texel = [size.width, size.height].map(|side| 1.0 / side.max(1) as f32);
        let extras = steps.iter().flat_map(|step| &step.extras);
        // Цена отнесена к точке полной картинки, даже если сам проход рисует уменьшенную.
        let time = steps.iter().find_map(|step| step.time).unwrap_or(0.0);
        let costs = steps.iter().map(|step| step.cost);
        let cost = costs.fold(EffectCost::BUILT_IN, EffectCost::with);
        graph.draw(Draw {
            label,
            pipeline: program.pipeline.clone(),
            target,
            load: Load::Clear(TRANSPARENT),
            inputs: self
                .picture
                .map(|picture| picture.image)
                .into_iter()
                .chain(extras.map(|extra| extra.image()))
                .collect(),
            sampler: Sampler::LINEAR,
            parameters: program.pack(
                texel,
                self.tone,
                Clock {
                    time,
                    progress: self.progress,
                },
                steps.iter().map(|step| &step.parameters),
            ),
            vertices: 3,
            copies: Draw::ONCE,
            buffers: steps
                .first()
                .and_then(|step| step.standing.as_ref())
                .zip(program.slots.as_ref())
                .map(|(standing, slots)| standing.with_moment(slots))
                .unwrap_or_default(),
            bands: cost.bands(self.size),
        });
        self.picture = Some(Picture {
            image: target,
            space: program.space,
            tone: self.tone,
        });
        self.picture_size = size;
    }
}

/// Та же картинка в виде `wanted`.
pub(in crate::render) fn converted(
    passes: &mut Passes,
    graph: &mut Graph,
    picture: Picture,
    wanted: Space,
) -> Result<Picture> {
    if picture.space == wanted {
        return Ok(picture);
    }
    let size = graph.size(picture.image);
    let size = PixelSize {
        width: size.width,
        height: size.height,
    };
    Chain::over(picture, size).settle_as(passes, graph, wanted)
}
