//! Склейка эффектов: соседние эффекты, которым хватает цвета своей точки, рисуются одним
//! проходом. Кадр при этом читается и пишется один раз, а не по разу на эффект.
//!
//! Эффект — файл WGSL с главной функцией и, если нужны ручки, структурой `Params`:
//!
//! - `fn pixel(color: Grade, <входы>, at: Place, p: Params) -> Grade` — меняет цвет точки;
//! - `fn area(picture: LightPicture, <входы>, at: Place, p: Params) -> Light` — смотрит
//!   на соседние точки, поэтому получает уже готовую картинку.
//!
//! Типом цвета — `Light`, `Grade` или `Screen` — эффект говорит, в чём он считает. Переводы
//! между ними ставит сборка, и только там, где соседи просят разное. Дополнительные входы —
//! таблица цвета, маска, цвет другой картинки. Всё остальное рендер узнаёт из самого файла.
mod background;
mod chain;
mod program;
mod source;

#[cfg(test)]
mod tests;

pub(super) use chain::{Chain, Section, Step};
pub(super) use program::{Parameters, Program, Value};
pub(super) use source::{Reads, Signature};

use super::{
    colour::Space,
    passes::{COMMON, common_text},
};
use background::Background;
use gpu::{EmbeddedShader, Gpu, GpuError, ShaderTexts};
use program::{ParameterShape, Part, Recipe, shapes};
use source::{EffectSource, Input};
use std::collections::HashMap;

/// Что делать, пока склеенный шейдер новой цепочки ещё собирается.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RenderPace {
    /// Кадр не ждёт: эффекты пока рисуются по одному. Для показа на экране.
    Live,
    /// Кадр ждёт сборки. Для экспорта, где важнее одинаковый путь всех кадров.
    Offline,
}

/// По чему узнаётся один эффект цепочки: файл, входы и форма ручек.
type PartKey = (&'static str, Vec<Input>, Vec<ParameterShape>);

/// По чему узнаётся цепочка: эффекты и вид цвета на обоих её концах.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Key {
    start: Option<Space>,
    parts: Vec<PartKey>,
    end: Option<Space>,
}

impl Key {
    fn of(section: Section<'_>) -> Self {
        let part = |step: &Step| (step.shader.file, step.inputs(), shapes(&step.parameters));
        Self {
            start: section.start,
            parts: section.steps.iter().map(part).collect(),
            end: section.end,
        }
    }
}

enum State {
    Ready(Program),
    /// Ошибка в тексте: пока он не изменится, пробовать снова незачем.
    Broken(GpuError),
    Building,
}

struct Entry {
    recipe: Recipe,
    state: State,
}

/// Собранные шейдеры цепочек.
pub(super) struct Programs {
    gpu: Gpu,
    pace: RenderPace,
    entries: HashMap<Key, Entry>,
    /// Главная функция каждого встреченного эффекта.
    signatures: HashMap<&'static str, (EmbeddedShader, gpu::Result<Signature>)>,
    background: Option<Background>,
    /// Растёт при правке шейдеров на ходу: сборка по старому тексту тогда уже не нужна.
    edition: u64,
}

impl Programs {
    pub(super) fn new(gpu: Gpu, pace: RenderPace) -> Self {
        Self {
            gpu,
            pace,
            entries: HashMap::new(),
            signatures: HashMap::new(),
            background: None,
            edition: 0,
        }
    }

    /// Чего эффект ждёт и что отдаёт.
    pub(super) fn signature(
        &mut self,
        texts: &mut ShaderTexts,
        step: &Step,
    ) -> gpu::Result<Signature> {
        self.signatures
            .entry(step.shader.file)
            .or_insert_with(|| (step.shader, read_signature(texts, step.shader)))
            .1
            .clone()
    }

    /// Шейдер одного эффекта или одного перевода цвета. Собирается сразу: рисовать вместо него
    /// нечем.
    pub(super) fn single(
        &mut self,
        texts: &mut ShaderTexts,
        section: Section<'_>,
    ) -> gpu::Result<Program> {
        self.compiled(texts, section)
    }

    /// Общий шейдер цепочки. `None` — ещё собирается или не собрался: тогда эффекты рисуются
    /// по одному, и негодный назовёт себя сам.
    pub(super) fn fused(
        &mut self,
        texts: &mut ShaderTexts,
        section: Section<'_>,
    ) -> Option<Program> {
        if self.pace == RenderPace::Offline {
            return self.compiled(texts, section).ok();
        }
        self.accept_finished();
        let key = Key::of(section);
        if let Some(entry) = self.entries.get(&key) {
            return match &entry.state {
                State::Ready(program) => Some(program.clone()),
                State::Broken(_) | State::Building => None,
            };
        }
        if self.background.is_none() {
            match Background::start(self.gpu.clone()) {
                Ok(background) => self.background = Some(background),
                Err(error) => {
                    // Без второго потока один кадр подождёт сборки, а дальше всё как обычно.
                    eprintln!("Фоновая сборка шейдеров недоступна: {error}");
                    return self.compiled(texts, section).ok();
                }
            }
        }
        let recipe = recipe(texts, section);
        if let Some(background) = &self.background {
            background.request(key.clone(), self.edition, recipe.clone());
        }
        let state = State::Building;
        self.entries.insert(key, Entry { recipe, state });
        None
    }

    fn compiled(&mut self, texts: &mut ShaderTexts, section: Section<'_>) -> gpu::Result<Program> {
        let key = Key::of(section);
        match self.entries.get(&key).map(|entry| &entry.state) {
            Some(State::Ready(program)) => return Ok(program.clone()),
            Some(State::Broken(error)) => return Err(error.clone()),
            Some(State::Building) | None => {}
        }
        let recipe = recipe(texts, section);
        let result = recipe.compile(&self.gpu);
        self.remember(key, recipe, result.clone());
        result
    }

    fn remember(&mut self, key: Key, recipe: Recipe, result: gpu::Result<Program>) {
        let state = match result {
            Ok(program) => State::Ready(program),
            Err(error @ GpuError::Shader { .. }) => State::Broken(error),
            // Нехватка памяти может пройти сама: в следующий раз пробуем заново.
            Err(_) => {
                self.entries.remove(&key);
                return;
            }
        };
        self.entries.insert(key, Entry { recipe, state });
    }

    /// Забирает всё, что успел собрать второй поток.
    fn accept_finished(&mut self) {
        while let Some(built) = self.background.as_ref().and_then(Background::take) {
            if built.edition == self.edition {
                self.remember(built.key, built.recipe, built.result);
            }
        }
    }

    /// Пересобирает цепочки с изменёнными файлами. Готовая цепочка с ошибкой в новом тексте
    /// остаётся прежней. Отвечает, изменится ли картинка.
    pub(super) fn reload(&mut self, texts: &mut ShaderTexts, changes: &[&'static str]) -> bool {
        self.edition += 1;
        let mut rebuilt = Vec::new();
        for (file, (shader, known)) in &mut self.signatures {
            let now = read_signature(texts, *shader);
            // Как и готовый шейдер, договор эффекта переживает опечатку в новом тексте.
            if now == *known || (now.is_err() && known.is_ok()) {
                continue;
            }
            *known = now;
            rebuilt.push(*file);
        }
        // Начатые сборки читали старый текст, а негодным шейдерам правка даёт новую попытку.
        let before = self.entries.len();
        // Эффект с другим договором встаёт в цепочку иначе: прежние сборки с ним не пригодятся.
        self.entries.retain(|key, entry| {
            matches!(entry.state, State::Ready(_))
                && !key.parts.iter().any(|(file, ..)| rebuilt.contains(file))
        });
        let mut changed = self.entries.len() < before;
        for entry in self.entries.values_mut() {
            let touched = changes.contains(&COMMON.file)
                || entry
                    .recipe
                    .parts
                    .iter()
                    .any(|part| changes.contains(&part.shader.file));
            if !touched {
                continue;
            }
            entry.recipe.common = common_text(texts);
            for part in &mut entry.recipe.parts {
                part.text = texts.text(part.shader).to_owned();
            }
            match entry.recipe.compile(&self.gpu) {
                Ok(program) => {
                    entry.state = State::Ready(program);
                    changed = true;
                }
                Err(error) => eprintln!("{error}"),
            }
        }
        changed
    }
}

fn read_signature(texts: &mut ShaderTexts, shader: EmbeddedShader) -> gpu::Result<Signature> {
    EffectSource::parse(texts.text(shader))
        .map(|source| source.signature().clone())
        .map_err(|reason| GpuError::Shader {
            label: shader.file.to_owned(),
            reason,
        })
}

fn recipe(texts: &mut ShaderTexts, section: Section<'_>) -> Recipe {
    Recipe {
        common: common_text(texts),
        start: section.start,
        end: section.end,
        parts: section
            .steps
            .iter()
            .map(|step| Part {
                shader: step.shader,
                text: texts.text(step.shader).to_owned(),
                inputs: step.inputs(),
                parameters: shapes(&step.parameters),
            })
            .collect(),
    }
}
