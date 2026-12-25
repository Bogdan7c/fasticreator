//! Сценарий выполняется один раз и возвращает собранное строкой JSON.
//!
//! Внутри нет сети, диска и часов, а случайные числа каждый раз одни и те же: одинаковый сценарий всегда
//! собирает одинаковую сцену. Время и память ограничены, поэтому вечный цикл не повесит редактор.

use std::cell::Cell;
use std::fmt;
use std::rc::Rc;
use std::time::{Duration, Instant};

use rquickjs::context::{EvalOptions, intrinsic};
use rquickjs::{CatchResultExt, CaughtError, Context, Ctx, Runtime, Value};

#[cfg(test)]
mod tests;

/// Имя, под которым сценарий виден в следе ошибки: по нему отличаем его строки от строк словаря.
const SCRIPT_NAME: &str = "scene-script";
const WORDS_NAME: &str = "scene-words";

/// Чего в сценарии заведомо не будет. `Eval` нужен самому движку, чтобы прочитать сценарий, но слова
/// `eval` и `Function` убирает `FENCE`: собранный на лету код не увидеть, читая сценарий.
type Abilities = (
    intrinsic::Eval,
    intrinsic::RegExpCompiler,
    intrinsic::RegExp,
    intrinsic::Json,
    intrinsic::MapSet,
    intrinsic::TypedArrays,
    // Без него движок теряет память на асинхронных функциях и роняет программу при закрытии.
    intrinsic::Promise,
);

/// Случайность с постоянным началом (mulberry32): тот же сценарий — та же сцена.
const FENCE: &str = r#"
{
    let seed = 0x9E3779B9;
    Math.random = () => {
        seed = (seed + 0x6D2B79F5) | 0;
        let mixed = Math.imul(seed ^ (seed >>> 15), 1 | seed);
        mixed = (mixed + Math.imul(mixed ^ (mixed >>> 7), 61 | mixed)) ^ mixed;
        return ((mixed ^ (mixed >>> 14)) >>> 0) / 4294967296;
    };
    // У каждого вида функций свой создатель, и любой из них собирает код из строки.
    for (const sample of [function () {}, function* () {}, async function () {}, async function* () {}])
        delete Object.getPrototypeOf(sample).constructor;
    delete globalThis.eval;
    delete globalThis.Function;
}
"#;

/// Сколько сценарию можно.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    pub time: Duration,
    pub memory_bytes: usize,
}

/// Сценарий и слова, которыми он говорит.
#[derive(Debug, Clone, Copy)]
pub struct Script<'a> {
    /// Код владельца: объявляет слова. Выполняется первым.
    pub words: &'a str,
    pub source: &'a str,
    /// Выражение, которое отдаёт собранное.
    pub result: &'a str,
}

/// Почему сценарий не выполнился.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScriptError {
    /// Ошибка в самом сценарии. Строка известна, если движок её назвал.
    Failed { message: String, line: Option<u32> },
    /// Работал дольше разрешённого, скорее всего вечный цикл.
    TooLong,
    /// Ошибка не в сценарии: сломаны слова или не завёлся движок.
    Broken(String),
}

impl fmt::Display for ScriptError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Failed {
                message,
                line: Some(line),
            } => write!(formatter, "line {line}: {message}"),
            Self::Failed {
                message,
                line: None,
            } => formatter.write_str(message),
            Self::TooLong => formatter.write_str("the script ran too long and was stopped"),
            Self::Broken(reason) => write!(formatter, "the script engine failed: {reason}"),
        }
    }
}

impl std::error::Error for ScriptError {}

/// Выполняет сценарий и отдаёт собранное строкой JSON.
pub fn run(script: Script<'_>, limits: Limits) -> Result<String, ScriptError> {
    let runtime = Runtime::new().map_err(broken)?;
    runtime.set_memory_limit(limits.memory_bytes);
    let is_stopped = Rc::new(Cell::new(false));
    let started = Instant::now();
    runtime.set_interrupt_handler(Some(Box::new({
        let is_stopped = Rc::clone(&is_stopped);
        move || {
            let is_late = started.elapsed() > limits.time;
            is_stopped.set(is_stopped.get() || is_late);
            is_late
        }
    })));
    let context = Context::custom::<Abilities>(&runtime).map_err(broken)?;
    let built = context.with(|ctx| {
        evaluate(&ctx, FENCE, WORDS_NAME)
            .map_err(|error| ScriptError::Broken(error.to_string()))?;
        evaluate(&ctx, script.words, WORDS_NAME)
            .map_err(|error| ScriptError::Broken(error.to_string()))?;
        evaluate(&ctx, script.source, SCRIPT_NAME)?;
        let built = evaluate(&ctx, script.result, WORDS_NAME)?;
        let json = ctx.json_stringify(built).catch(&ctx).map_err(failed)?;
        let json = json.ok_or_else(|| ScriptError::Broken("the script built nothing".into()))?;
        json.to_string().map_err(broken)
    });
    // Остановленный сценарий кончается ошибкой без слов: настоящая причина — время.
    if is_stopped.get() {
        return Err(ScriptError::TooLong);
    }
    built
}

fn evaluate<'js>(ctx: &Ctx<'js>, source: &str, name: &str) -> Result<Value<'js>, ScriptError> {
    let mut options = EvalOptions::default();
    options.filename = Some(name.to_owned());
    ctx.eval_with_options(source, options)
        .catch(ctx)
        .map_err(failed)
}

fn failed(error: CaughtError<'_>) -> ScriptError {
    match &error {
        CaughtError::Exception(exception) => ScriptError::Failed {
            message: exception.message().unwrap_or_else(|| error.to_string()),
            line: exception.stack().as_deref().and_then(line_in),
        },
        CaughtError::Error(_) | CaughtError::Value(_) => ScriptError::Failed {
            message: error.to_string(),
            line: None,
        },
    }
}

/// Самая глубокая строка сценария в следе ошибки: `at <eval> (scene-script:3:5)`.
fn line_in(stack: &str) -> Option<u32> {
    let place = stack.split(SCRIPT_NAME).nth(1)?.strip_prefix(':')?;
    let digits = place
        .split(|letter: char| !letter.is_ascii_digit())
        .next()?;
    digits.parse().ok()
}

fn broken(error: rquickjs::Error) -> ScriptError {
    ScriptError::Broken(error.to_string())
}
