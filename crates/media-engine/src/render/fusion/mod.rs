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
pub(super) mod guard;
mod program;
mod shader;
mod source;
mod table;

#[cfg(test)]
pub(super) use guard::LOOP_BUDGET;
#[cfg(test)]
pub(super) mod bench;
#[cfg(test)]
mod tests;

pub(super) use chain::{Chain, Section, Step, converted};
pub(super) use program::{Contract, Parameters, Program, Shape, Value, in_own_lines};
pub(super) use source::{Input, NOW, PARAMETERS, Reads, Signature, SourceText};
pub(super) use table::{Table, TableKind};

use super::{
    colour::Space,
    machine,
    passes::{COMMON, common_text},
    tables,
};
use background::Background;
use effect_catalog::{Effect, Fingerprint};
use gpu::{Gpu, GpuError, ShaderTexts};
use program::{ParameterShape, Part, Recipe, shapes};
use shader::{EffectShader, ShaderKey};
use source::EffectSource;
use std::{collections::HashMap, sync::Arc};
use trace::FrameTrace;

/// Что делать, пока склеенный шейдер новой цепочки ещё собирается.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RenderPace {
    /// Кадр не ждёт: эффекты пока рисуются по одному. Для показа на экране.
    Live,
    /// Кадр ждёт сборки. Для экспорта, где важнее одинаковый путь всех кадров.
    Offline,
}

/// Помощники, которые видит эффект: общие для всех шейдеров и чтение таблиц.
fn effect_text(texts: &mut ShaderTexts) -> String {
    let common = common_text(texts);
    format!(
        "{common}\n{}\n{}",
        tables::constants(),
        texts.text(tables::HELPERS)
    )
}

/// То же для прохода, который читает память инструмента: у него есть ещё случайные числа и шум.
fn part_text(texts: &mut ShaderTexts, recalls: bool) -> String {
    let mut common = effect_text(texts);
    if recalls {
        common.push('\n');
        common += texts.text(machine::HELPERS);
    }
    common
}

/// По чему узнаётся один эффект цепочки: файл, входы и форма ручек.
/// Память описана не в самом файле, поэтому с ней нужен и отпечаток всего эффекта.
type PartKey = (
    ShaderKey,
    Vec<Input>,
    Vec<ParameterShape>,
    Option<Fingerprint>,
);

/// По чему узнаётся цепочка: эффекты и вид цвета на обоих её концах.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Key {
    start: Option<Space>,
    parts: Vec<PartKey>,
    end: Option<Space>,
}

impl Key {
    fn of(section: Section<'_>) -> Self {
        let part = |step: &Step| {
            (
                step.shader.key(),
                step.inputs(),
                shapes(&step.parameters),
                step.recalls().map(|effect| effect.fingerprint()),
            )
        };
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
    signatures: HashMap<ShaderKey, (EffectShader, gpu::Result<Signature>)>,
    /// Проверенные шейдеры каталога.
    contracts: HashMap<(Fingerprint, Option<Fingerprint>), gpu::Result<Contract>>,
    background: Option<Background>,
    /// Растёт при правке шейдеров на ходу: сборка по старому тексту тогда уже не нужна.
    edition: u64,
}

impl Programs {
    /// Сборка, которой кадр ждёт, в журнале относится к нему.
    pub(super) fn work_for(&mut self, frame: FrameTrace) {
        self.gpu = self.gpu.working_for(frame);
    }

    pub(super) fn new(gpu: Gpu, pace: RenderPace) -> Self {
        Self {
            gpu,
            pace,
            entries: HashMap::new(),
            signatures: HashMap::new(),
            contracts: HashMap::new(),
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
            .entry(step.shader.key())
            .or_insert_with(|| (step.shader.clone(), read_signature(texts, &step.shader)))
            .1
            .clone()
    }

    /// Полная проверка шейдера каталога. Видеокарта в ней не участвует.
    pub(super) fn contract(
        &mut self,
        texts: &mut ShaderTexts,
        shader: &effect_catalog::Shader,
        recalls: Option<&Arc<Effect>>,
    ) -> gpu::Result<Contract> {
        let key = (
            shader.fingerprint(),
            recalls.map(|effect| effect.fingerprint()),
        );
        self.contracts
            .entry(key)
            .or_insert_with(|| {
                let text = shader.text().to_owned();
                let common = part_text(texts, recalls.is_some());
                program::check(shader.clone().into(), text, common, recalls.cloned())
            })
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
            // Кадр этой сборки не ждёт, и в журнале она сама по себе.
            match Background::start(self.gpu.working_for(FrameTrace::UNKNOWN)) {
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
        for (key, (shader, known)) in &mut self.signatures {
            let now = read_signature(texts, shader);
            // Как и готовый шейдер, договор эффекта переживает опечатку в новом тексте.
            if now == *known || (now.is_err() && known.is_ok()) {
                continue;
            }
            *known = now;
            rebuilt.push(*key);
        }
        // Начатые сборки читали старый текст, а негодным шейдерам правка даёт новую попытку.
        let before = self.entries.len();
        // Эффект с другим договором встаёт в цепочку иначе: прежние сборки с ним не пригодятся.
        self.entries.retain(|key, entry| {
            matches!(entry.state, State::Ready(_))
                && !key
                    .parts
                    .iter()
                    .any(|(shader, ..)| rebuilt.contains(shader))
        });
        let mut changed = self.entries.len() < before;
        for entry in self.entries.values_mut() {
            let touched = changes.contains(&COMMON.file)
                || entry
                    .recipe
                    .parts
                    .iter()
                    .any(|part| matches!(part.shader.key(), ShaderKey::File(file) if changes.contains(&file)));
            if !touched {
                continue;
            }
            let recalls = entry.recipe.parts.iter().any(|part| part.recalls.is_some());
            entry.recipe.common = part_text(texts, recalls);
            for part in &mut entry.recipe.parts {
                part.text = part.shader.text(texts).to_owned();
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

fn read_signature(texts: &mut ShaderTexts, shader: &EffectShader) -> gpu::Result<Signature> {
    EffectSource::parse(shader.text(texts))
        .map(|source| source.signature().clone())
        .map_err(|reason| GpuError::Shader {
            label: shader.label().to_owned(),
            fault: reason.into(),
        })
}

fn recipe(texts: &mut ShaderTexts, section: Section<'_>) -> Recipe {
    let recalls = section.steps.iter().any(|step| step.recalls().is_some());
    Recipe {
        common: part_text(texts, recalls),
        start: section.start,
        end: section.end,
        parts: section
            .steps
            .iter()
            .map(|step| Part {
                shader: step.shader.clone(),
                text: step.shader.text(texts).to_owned(),
                inputs: step.inputs(),
                parameters: shapes(&step.parameters),
                recalls: step.recalls().cloned(),
            })
            .collect(),
    }
}
