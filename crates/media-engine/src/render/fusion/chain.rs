//! Цепочка эффектов над одной картинкой. Копит шаги и рисует их как можно меньшим числом
//! проходов.
use super::{Parameters, Program, Reads};
use crate::{
    error::{EngineError, Result},
    render::passes::{Passes, TRANSPARENT, canvas},
    timeline::PixelSize,
};
use gpu::{Draw, EmbeddedShader, Graph, Image, Load, Sampler};

/// Сколько картинок читает один проход. Любой драйвер обязан принять 16; запас оставлен
/// тому, что добавит сам рендер.
const MAX_TEXTURES: usize = 12;

/// Один эффект с готовыми значениями ручек.
pub(in crate::render) struct Step {
    /// Подпись для профайлера.
    pub(super) label: &'static str,
    pub(super) shader: EmbeddedShader,
    /// Картинки главной функции, кроме той, над которой работает цепочка.
    pub(super) textures: Vec<Image>,
    pub(super) parameters: Parameters,
    /// Сколько картинок принимает главная функция вместе с картинкой цепочки.
    pub(super) arguments: usize,
}

impl Step {
    pub(in crate::render) fn new(
        label: &'static str,
        shader: EmbeddedShader,
        parameters: Parameters,
    ) -> Self {
        Self {
            label,
            shader,
            textures: Vec::new(),
            parameters,
            arguments: 0,
        }
    }

    pub(in crate::render) fn with_textures(
        mut self,
        textures: impl IntoIterator<Item = Image>,
    ) -> Self {
        self.textures.extend(textures);
        self
    }
}

pub(in crate::render) struct Chain {
    /// Уже нарисованная картинка. `None` — её рисует первый из `steps`.
    picture: Option<Image>,
    size: PixelSize,
    /// Шаги, которые ещё не нарисованы и поместятся в один проход.
    steps: Vec<Step>,
    /// Эффекты, которые применить не удалось: картинка без них лучше чёрного экрана.
    failures: Vec<EngineError>,
}

impl Chain {
    /// Цепочка над готовой картинкой.
    pub(in crate::render) fn over(picture: Image, size: PixelSize) -> Self {
        Self {
            picture: Some(picture),
            size,
            steps: Vec::new(),
            failures: Vec::new(),
        }
    }

    /// Цепочка, которую начинает сам источник: `first` получает картинку из своих текстур.
    pub(in crate::render) fn from_source(mut first: Step, size: PixelSize) -> Self {
        first.arguments = first.textures.len();
        Self {
            picture: None,
            size,
            steps: vec![first],
            failures: Vec::new(),
        }
    }

    pub(in crate::render) const fn size(&self) -> PixelSize {
        self.size
    }

    pub(in crate::render) fn fail(&mut self, error: EngineError) {
        self.failures.push(error);
    }

    /// Ничего не изменилось: цепочка — это всё ещё исходная картинка `original`.
    pub(in crate::render) fn is_still(&self, original: Image) -> bool {
        self.steps.is_empty() && self.picture == Some(original)
    }

    /// Дорисовывает накопленное и отдаёт картинку: с ней потом сравнят или смешают результат.
    pub(in crate::render) fn settle(
        &mut self,
        passes: &mut Passes,
        graph: &mut Graph,
    ) -> Result<Image> {
        self.draw(passes, graph)?;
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
        let reads = match passes.reads(&step) {
            Ok(reads) => reads,
            Err(error) => {
                self.fail(error.into());
                return Ok(());
            }
        };
        // Одна картинка — сама цепочка.
        let taken: usize = 1 + self
            .steps
            .iter()
            .map(|old| old.textures.len())
            .sum::<usize>();
        if reads == Reads::Area || taken + step.textures.len() > MAX_TEXTURES {
            self.draw(passes, graph)?;
        }
        step.arguments = step.textures.len() + usize::from(reads == Reads::Area);
        self.steps.push(step);
        Ok(())
    }

    /// Дорисовывает остаток. Возвращает картинку и эффекты, которые не получились.
    pub(in crate::render) fn finish(
        mut self,
        passes: &mut Passes,
        graph: &mut Graph,
    ) -> Result<(Image, Vec<EngineError>)> {
        let picture = self.settle(passes, graph)?;
        Ok((picture, self.failures))
    }

    fn draw(&mut self, passes: &mut Passes, graph: &mut Graph) -> Result<()> {
        let steps = std::mem::take(&mut self.steps);
        if steps.len() > 1
            && let Some(program) = passes.fused(&steps)
        {
            self.picture = Some(self.run(graph, &program, &steps));
            return Ok(());
        }
        for step in &steps {
            match passes.single(step) {
                Ok(program) => {
                    let steps = std::slice::from_ref(step);
                    self.picture = Some(self.run(graph, &program, steps));
                }
                // Не проявился сам источник: показывать нечего.
                Err(error) if self.picture.is_none() => return Err(error.into()),
                Err(error) => self.fail(error.into()),
            }
        }
        Ok(())
    }

    fn run(&self, graph: &mut Graph, program: &Program, steps: &[Step]) -> Image {
        let target = canvas(graph, self.size);
        let labels: Vec<_> = steps.iter().map(|step| step.label).collect();
        let texel = [self.size.width, self.size.height].map(|side| 1.0 / side.max(1) as f32);
        graph.draw(Draw {
            label: labels.join(" + "),
            pipeline: program.pipeline.clone(),
            target,
            load: Load::Clear(TRANSPARENT),
            inputs: self
                .picture
                .into_iter()
                .chain(steps.iter().flat_map(|step| step.textures.iter().copied()))
                .collect(),
            sampler: Sampler::LINEAR,
            parameters: program.pack(texel, steps.iter().map(|step| &step.parameters)),
            vertices: 3,
        });
        target
    }
}
