//! Проба незнакомого эффекта: рисует его на маленькой картинке и меряет, сколько стоит точка.
//!
//! Пробу проводит отдельный процесс, поэтому сбой видеокарты редактор с монтажом не уносит.
//! Картинка растёт постепенно: следующий размер берётся, только если по прежнему замеру он
//! уложится в короткое время.
use super::{
    colour::Picture,
    fusion::RenderPace,
    machine::{MachineStore, StepCost},
    passes::{EMPTY_SLOTS, PassRequest, Passes, Shader, TRANSPARENT},
    sample::{Sample, still},
};
use crate::{effect_cost::EffectCost, error::EngineError, timeline::PixelSize};
use effect_catalog::{Effect, Settings};
use gpu::{CanvasPool, Format, Gpu, GpuFault, Graph, Load, Purpose, ShaderOrigin, TimingFeed};
use property::{Id, Knob, KnobKind, KnobValue};
use std::{sync::Arc, time::Duration};

/// Стороны пробных картинок по порядку. На маленькой видно, не слишком ли дорога точка, а на
/// большой время самого запуска прохода уже не искажает её цену.
const SIDES: [u32; 4] = [16, 64, 256, 512];
/// Дольше одна проба длиться не должна.
const LONGEST_DRAW: Duration = Duration::from_millis(200);
/// Проба повторяется: спящая видеокарта рисует первый кадр медленнее, а программный Vulkan на нём
/// ещё и собирает шейдер. Долгой пробе хватает двух раз.
const REPEATS: usize = 4;
const LONG_REPEATS: usize = 2;
const SHORT_DRAW: Duration = Duration::from_millis(20);
/// Столько ждём одну отправку. Больше драйвер ей всё равно не даёт.
const PATIENCE: Duration = Duration::from_secs(10);
/// Сколько наборов значений пробуем: у списка бывают десятки вариантов.
const MAX_VARIANTS: usize = 32;
/// На середине перехода нарастающие ручки дают самую тяжёлую работу.
const HALFWAY: f32 = 0.5;
/// Проход, который забирает результат: к цене эффекта он не относится.
const COPY: &str = "Trial result";
/// Кадр, под который заводят память инструмента: она не зависит от того, на какой картинке его пробуют.
const FRAME: [f64; 2] = [1920.0, 1080.0];

/// Почему проба не дала цены.
#[derive(Debug, thiserror::Error)]
pub enum TrialFailure {
    /// Виноват код эффекта: он не собрался или не сошёлся с описанием. Повтор ничего не изменит.
    #[error("ошибка в {file}: {reason}")]
    Unfit {
        file: String,
        /// Строка файла, считая с единицы.
        line: Option<u32>,
        reason: String,
    },
    /// Видеокарта не закончила работу: потеряна, не ответила вовремя или не дала памяти.
    #[error(transparent)]
    Disrupted(#[from] EngineError),
}

impl From<gpu::GpuError> for TrialFailure {
    fn from(error: gpu::GpuError) -> Self {
        Self::Disrupted(error.into())
    }
}

type Result<T> = std::result::Result<T, TrialFailure>;

/// Ошибку шейдера исправляет автор, остальное — дело видеокарты.
fn unfit(failure: EngineError) -> TrialFailure {
    match failure {
        EngineError::Shader { file, fault } => TrialFailure::Unfit {
            file,
            line: fault.line,
            reason: fault.summary,
        },
        other => TrialFailure::Disrupted(other),
    }
}

/// Рисует эффект с обычными и с самыми тяжёлыми значениями ручек. После ошибки показывать его
/// нельзя.
///
/// Видеокарта на всех одна, и чужая работа удлинила бы проходы пробы: во время неё другой работы быть не должно.
pub fn try_out(gpu: &Gpu, effect: &Arc<Effect>) -> Result<EffectCost> {
    let mut bench = TrialBench {
        gpu,
        feed: gpu.watch_timings(TimingFeed::USUAL_DEPTH),
        passes: Passes::new(gpu.clone(), ShaderOrigin::Embedded, RenderPace::Offline),
        machines: MachineStore::default(),
        steps: StepCost::default(),
        canvases: CanvasPool::default(),
    };
    let factory = Settings::new(Arc::clone(effect));
    bench.count(&factory)?;
    let moment = bench.steps.moment;
    let usual = bench.point_cost(&factory)?;
    let mut worst = usual;
    for settings in heavy_variants(&factory) {
        bench.count(&settings)?;
        worst = worst.max(bench.point_cost(&settings)?);
    }
    Ok(EffectCost::new(usual, worst).counting(bench.steps.items, moment))
}

/// Крайние значения чисел, а на них — каждый пункт каждого списка: он может включать свой проход.
fn heavy_variants(factory: &Settings) -> impl Iterator<Item = Settings> {
    let extreme = |most: bool| {
        let knobs = factory.effect().knobs().iter();
        knobs.fold(factory.clone(), |settings, knob| {
            let Some(value) = extreme_value(knob, most) else {
                return settings;
            };
            settings.with_value(knob.id(), &value).unwrap_or(settings)
        })
    };
    let [least, most] = [false, true].map(extreme);
    let knobs = factory.effect().knobs().iter();
    let options: Vec<(Id, KnobValue)> = knobs
        .flat_map(|knob| {
            let options = match knob.kind() {
                KnobKind::Choice(choice) => choice.options(),
                _ => &[],
            };
            let values = options.iter().map(|option| KnobValue::Choice(option.id));
            values.map(|value| (knob.id(), value))
        })
        .collect();
    let chosen = most.clone();
    let chosen = options
        .into_iter()
        .filter_map(move |(id, value)| chosen.with_value(id, &value));
    [most, least].into_iter().chain(chosen).take(MAX_VARIANTS)
}

/// `None`: у такой ручки нет крайних значений, влияющих на работу.
fn extreme_value(knob: &Knob, most: bool) -> Option<KnobValue> {
    match knob.kind() {
        KnobKind::Number(number) => {
            let limits = number.limits();
            let edge = if most { limits.most } else { limits.least };
            Some(edge.into())
        }
        // Включённый переключатель добавляет работу, выключенный — убирает.
        KnobKind::Flag { .. } => Some(KnobValue::Flag(most)),
        _ => None,
    }
}

struct TrialBench<'a> {
    gpu: &'a Gpu,
    feed: TimingFeed,
    passes: Passes,
    machines: MachineStore,
    /// Самая высокая цена шагов из измеренных.
    steps: StepCost,
    canvases: CanvasPool,
}

impl TrialBench<'_> {
    /// Меряет шаги расчёта, если они есть: рисовать из памяти можно только после них.
    fn count(&mut self, settings: &Settings) -> Result<()> {
        self.machines.clear();
        let Some(past) = still(settings) else {
            return Ok(());
        };
        let found = self
            .machines
            .rehearse(&mut self.passes, settings, &past, FRAME)
            .map_err(unfit)?;
        if let Some(found) = found {
            self.steps.items = self.steps.items.with(found.items);
            self.steps.moment = self.steps.moment.max(found.moment);
        }
        Ok(())
    }

    /// Цена точки в наносекундах по самой большой картинке, до которой дошла проба.
    fn point_cost(&mut self, settings: &Settings) -> Result<f64> {
        let mut cost = 0.0;
        for side in SIDES {
            let points = f64::from(side * side);
            if Duration::from_secs_f64(cost * points / 1e9) > LONGEST_DRAW {
                break;
            }
            let mut fastest = Duration::MAX;
            for number in 1..=REPEATS {
                fastest = fastest.min(self.draw(settings, side)?);
                if fastest > SHORT_DRAW && number >= LONG_REPEATS {
                    break;
                }
            }
            cost = fastest.as_secs_f64() * 1e9 / points;
        }
        Ok(cost)
    }

    /// Сколько видеокарта рисовала эффект на картинке `side` × `side`.
    fn draw(&mut self, settings: &Settings, side: u32) -> Result<Duration> {
        let size = PixelSize {
            width: side,
            height: side,
        };
        let upload = |points: &[u8]| {
            let stride = side as usize * 4;
            self.gpu
                .upload_texture(Purpose::Source, size.into(), Format::Rgba8, points, stride)
        };
        let mut card = test_card(side);
        let source = upload(&card)?;
        // Второй стороне перехода годится та же картинка задом наперёд.
        card.reverse();
        let other = upload(&card)?;
        let mut graph = Graph::default();
        let mut on_screen = |texture| Picture::on_screen(graph.external(texture));
        let sample = Sample {
            picture: on_screen(&source),
            incoming: Some(on_screen(&other)),
            progress: HALFWAY,
            size,
            sides: FRAME,
            pixels_per_unit: 1.0,
        };
        let what = (
            settings,
            EffectCost::BUILT_IN.counting(self.steps.items, 0.0),
        );
        let drawn = sample.with(what, &mut self.passes, &mut self.machines, &mut graph);
        let (result, failures) = drawn.map_err(unfit)?;
        if let Some(failure) = failures.into_iter().next() {
            return Err(unfit(failure));
        }
        let shown = self
            .gpu
            .create_texture(Purpose::Picture, size.into(), graph.format(result))?;
        let target = graph.external(&shown);
        // Без чтения результата граф пропустил бы сам эффект.
        let request = PassRequest {
            label: COPY,
            shader: Shader::Screen,
            target,
            load: Load::Clear(TRANSPARENT),
            first: result,
            second: None,
            slots: &EMPTY_SLOTS,
        };
        self.passes.add(&mut graph, request)?;
        let report = graph.run(self.gpu, &mut self.canvases, |_| {})?;
        self.gpu.wait(report.submission, PATIENCE)?;
        if let Some(reason) = self.gpu.lost() {
            return Err(EngineError::gpu(GpuFault::Lost, reason).into());
        }
        let mut timings = self.feed.take().timings.into_iter();
        // Без замера эффект показался бы бесплатным, и его рисовали бы одним куском.
        let timing = timings
            .find(|timing| timing.submission == report.submission)
            .ok_or_else(|| EngineError::Gpu("видеокарта не измерила время эффекта".into()))?;
        let spans = timing.spans.iter().filter(|span| span.label != COPY);
        let milliseconds: f64 = spans.map(|span| span.milliseconds).sum();
        Ok(Duration::from_secs_f64(milliseconds.max(0.0) / 1e3))
    }
}

/// Полосы, плавные переходы и яркие точки: эффекту есть над чем работать в каждом углу.
fn test_card(side: u32) -> Vec<u8> {
    let points = (0..side).flat_map(|y| (0..side).map(move |x| (x, y)));
    points
        .flat_map(|(x, y)| {
            let ramp = (x * 255 / side) as u8;
            let stripes = if (x / 4 + y / 4) % 2 == 0 { 255 } else { 20 };
            let spark = if (x * 7 + y * 13) % 31 == 0 {
                255
            } else {
                ramp
            };
            [ramp, stripes, spark, 255]
        })
        .collect()
}
