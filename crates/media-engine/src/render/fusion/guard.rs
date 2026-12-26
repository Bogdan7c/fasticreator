//! Ограничитель чужого кода: бесконечный цикл занял бы видеокарту, и драйвер сбросил бы её.
//!
//! Отправленную работу остановить нельзя, поэтому предел стоит в самом шейдере: каждый оборот
//! любого цикла тратит общий на точку запас, и когда он кончился, все циклы заканчиваются.
//! Функции без циклов тоже умеют работать долго, вызывая друг друга по многу раз, поэтому
//! число команд с учётом всех вложенных вызовов считается заранее.
use super::source::{Kind, Token};
use std::collections::HashMap;

/// Сколько оборотов достаётся одной точке за проход на все циклы вместе. Широкое размытие
/// обходится десятками, поэтому настоящему эффекту запаса хватает.
pub(in crate::render) const LOOP_BUDGET: u16 = 4096;
/// Сколько слов кода исполнит точка, если раскрыть вложенные вызовы и не считать циклов.
const MAX_EXPANDED_WORDS: u64 = 200_000;
/// Счётчик и его проверка; эти имена эффекту недоступны.
const COUNTER: &str = "loops_left";
const CHECK: &str = "out_of_loops";
/// Буфер программы: чужие ручки и запас оборотов эффекту видеть незачем.
const PROGRAM: &str = "program";

/// Объявления, которые нужны вставленным проверкам.
///
/// Запас приходит с данными кадра, а не постоянной. Mesa сама считает обороты циклов и из
/// нескольких выходов с известным числом оборотов оставляет один, с наименьшим. Для дробного
/// счётчика, застрявшего из-за округления, её расчёт неверен: она оставила бы вечный выход, а
/// нашу проверку выбросила. Проверку с неизвестным ей запасом выбросить нельзя.
pub(in crate::render) fn prologue() -> String {
    format!(
        "var<private> {COUNTER}: i32;
fn {CHECK}() -> bool {{ {COUNTER} -= 1; return {COUNTER} < 0; }}
"
    )
}

/// Первая команда прохода: выдаёт точке её запас оборотов из поля `field`.
pub(in crate::render) fn refill(field: &str) -> String {
    format!("{COUNTER} = i32({field});")
}

/// После какой по счёту скобки `{` вставить проверку: номера слов, открывающих тела циклов.
pub(super) fn loop_bodies(tokens: &[Token<'_>]) -> Result<Vec<usize>, String> {
    let mut bodies = Vec::new();
    // Для каждого начатого, но не открытого цикла — глубина круглых скобок, где он начался.
    let mut waiting: Option<usize> = None;
    let mut depth = 0usize;
    for (index, token) in tokens.iter().enumerate() {
        match token.text {
            "(" | "[" => depth += 1,
            ")" | "]" => depth = depth.saturating_sub(1),
            "for" | "while" | "loop" if token.kind == Kind::Name => waiting = Some(depth),
            "{" if waiting == Some(depth) => {
                bodies.push(index);
                waiting = None;
            }
            COUNTER | CHECK | PROGRAM => {
                return Err(format!("the name {} is reserved", token.text));
            }
            _ => {}
        }
    }
    if waiting.is_some() {
        return Err("a loop has no body".into());
    }
    Ok(bodies)
}

/// Текст, который встаёт сразу за открывающей скобкой тела цикла.
pub(super) fn check() -> String {
    format!(" if {CHECK}() {{ break; }}")
}

/// Отказывает, если вложенные вызовы раскрываются в непомерную работу.
pub(super) fn check_expansion(tokens: &[Token<'_>]) -> Result<(), String> {
    let functions = functions(tokens);
    let mut known = HashMap::new();
    for name in functions.keys() {
        let words = expanded(name, &functions, &mut known, functions.len())?;
        if words > MAX_EXPANDED_WORDS {
            return Err(format!(
                "the function `{name}` is too long with its nested calls: {words} words, \
                 the limit is {MAX_EXPANDED_WORDS}"
            ));
        }
    }
    Ok(())
}

/// Слова тела каждой функции файла.
fn functions<'a>(tokens: &[Token<'a>]) -> HashMap<&'a str, Vec<&'a str>> {
    let mut functions: HashMap<&str, Vec<&str>> = HashMap::new();
    let mut meaningful = tokens.iter().filter(|token| token.kind != Kind::Rest);
    let mut current = None;
    let mut depth = 0usize;
    while let Some(token) = meaningful.next() {
        match token.text {
            "fn" if depth == 0 => current = meaningful.next().map(|name| name.text),
            "{" => depth += 1,
            "}" => depth = depth.saturating_sub(1),
            _ => {}
        }
        if let Some(name) = current {
            functions.entry(name).or_default().push(token.text);
            if depth == 0 && token.text == "}" {
                current = None;
            }
        }
    }
    functions
}

/// `left` — сколько ещё вызовов может быть вложено: длиннее всего списка функций цепочка бывает,
/// только если она замкнулась.
fn expanded<'a>(
    name: &'a str,
    functions: &HashMap<&'a str, Vec<&'a str>>,
    known: &mut HashMap<&'a str, u64>,
    left: usize,
) -> Result<u64, String> {
    if let Some(words) = known.get(name) {
        return Ok(*words);
    }
    let Some(left) = left.checked_sub(1) else {
        return Err(format!("the function `{name}` calls itself"));
    };
    let mut total = 0u64;
    let body = functions.get(name).map_or(&[][..], Vec::as_slice);
    for (place, word) in body.iter().enumerate() {
        // Первое слово — открывающая скобка аргументов. Имя без скобок — переменная, пусть и названная как функция.
        let is_call = body.get(place + 1) == Some(&"(");
        let words = match functions.get_key_value(word).filter(|_| is_call) {
            Some((callee, _)) => expanded(callee, functions, known, left)?,
            None => 1,
        };
        total = total.saturating_add(words);
    }
    known.insert(name, total);
    Ok(total)
}
