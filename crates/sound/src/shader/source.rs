//! Текст автора: разбор на слова, запреты, приставки и ограничитель циклов.
//!
//! Отправленную видеокарте работу остановить нельзя, поэтому предел стоит в самом шейдере: каждый оборот
//! любого цикла тратит общий запас, и когда он кончился, все циклы заканчиваются, а вместо звука выходит
//! не-число, которое видно снаружи. Функции без циклов тоже умеют работать долго, вызывая друг друга по
//! многу раз, поэтому объём вложенных вызовов считается заранее.
use super::{
    ShaderRefusal,
    words::{MAIN, renamed},
};
use crate::node::Over;
use std::collections::{HashMap, HashSet};

/// Сколько слов кода исполнит одна нить, если раскрыть вложенные вызовы и не считать циклов.
const MAX_EXPANDED_WORDS: u64 = 200_000;
/// Приставка слов программы: автору она недоступна.
const HOST: &str = "host_";
/// Целые команды WGSL, которым в узле не место: они меняют правила всего шейдера.
const DIRECTIVES: [&str; 4] = ["enable", "requires", "diagnostic", "override"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Name,
    Number,
    Sign,
    /// Пробелы и комментарии: переносы строк в них нужны, чтобы номера строк в ошибках совпали.
    Rest,
}

#[derive(Clone, Copy, Debug)]
struct Token<'a> {
    kind: Kind,
    text: &'a str,
}

fn tokens(source: &str) -> Vec<Token<'_>> {
    let mut tokens = Vec::new();
    let mut rest = source;
    while let Some(first) = rest.chars().next() {
        let (kind, length) = if first.is_whitespace() {
            (Kind::Rest, first.len_utf8())
        } else if let Some(comment) = comment_length(rest) {
            (Kind::Rest, comment)
        } else if first.is_ascii_digit() {
            (Kind::Number, number_length(rest))
        } else if first.is_alphanumeric() || first == '_' {
            let end = rest.find(|letter: char| !letter.is_alphanumeric() && letter != '_');
            (Kind::Name, end.unwrap_or(rest.len()))
        } else {
            (Kind::Sign, first.len_utf8())
        };
        let (text, after) = rest.split_at(length);
        tokens.push(Token { kind, text });
        rest = after;
    }
    tokens
}

/// Длина комментария в начале текста. Комментарии `/* */` бывают вложены.
fn comment_length(text: &str) -> Option<usize> {
    if text.starts_with("//") {
        return Some(text.find('\n').unwrap_or(text.len()));
    }
    if !text.starts_with("/*") {
        return None;
    }
    let mut depth = 0usize;
    let mut at = 0;
    while at < text.len() {
        let rest = &text[at..];
        if rest.starts_with("/*") {
            depth += 1;
            at += 2;
        } else if rest.starts_with("*/") {
            depth -= 1;
            at += 2;
            if depth == 0 {
                return Some(at);
            }
        } else {
            at += rest.chars().next().map_or(1, char::len_utf8);
        }
    }
    Some(text.len())
}

/// Число вместе с дробью, степенью и суффиксом: `1.5e-3f`, `0x1Fu`.
fn number_length(text: &str) -> usize {
    let is_hexadecimal = text.starts_with("0x") || text.starts_with("0X");
    let mut previous = ' ';
    for (at, letter) in text.char_indices() {
        let is_power_sign = matches!(letter, '+' | '-')
            && if is_hexadecimal {
                matches!(previous, 'p' | 'P')
            } else {
                matches!(previous, 'e' | 'E')
            };
        if !letter.is_ascii_alphanumeric() && letter != '.' && !is_power_sign {
            return at;
        }
        previous = letter;
    }
    text.len()
}

/// Переписывает текст автора: имена получают `prefix`, циклы — ограничитель. `words` — слова, которые даёт
/// узлу программа.
pub(super) fn rewritten(
    source: &str,
    prefix: &str,
    words: &[String],
    over: Over,
) -> Result<String, ShaderRefusal> {
    let tokens = tokens(source);
    let meaningful: Vec<Token<'_>> = tokens
        .iter()
        .copied()
        .filter(|token| token.kind != Kind::Rest)
        .collect();
    refuse_foreign_things(&meaningful)?;
    let declared = declared(&meaningful);
    let wanted = match over {
        Over::Frames => MAIN[0],
        Over::Channels => MAIN[1],
    };
    if !declared.contains(wanted) {
        return Err(ShaderRefusal::NoMain(over));
    }
    let given: HashSet<&str> = words.iter().map(String::as_str).collect();
    let common = super::words::COMMON.iter().copied();
    let common: HashSet<&str> = common.filter(|word| !MAIN.contains(word)).collect();
    let is_given = |name: &str| given.contains(name) || common.contains(name);
    if let Some(name) = declared.iter().find(|name| is_given(name)) {
        return Err(ShaderRefusal::NameTaken((*name).to_owned()));
    }
    check_expansion(&meaningful)?;
    let bodies = loop_bodies(&tokens)?;
    let mut text = String::with_capacity(source.len() * 2);
    let mut names = Names::default();
    for (index, token) in tokens.iter().enumerate() {
        let next = || {
            let mut rest = tokens[index + 1..].iter();
            rest.find(|token| token.kind != Kind::Rest)
                .map(|token| token.text)
        };
        let is_ours = token.kind == Kind::Name
            && (is_given(token.text) || declared.contains(token.text))
            && !names.is_field(next);
        if is_ours {
            text.push_str(&renamed(token.text, prefix));
        } else {
            text.push_str(token.text);
        }
        if bodies.contains(&index) {
            text.push_str(" if host_spent() { break; }");
        }
        names.pass(token);
    }
    text.push('\n');
    Ok(text)
}

/// Следит, где имя — поле структуры, а не слово: приставки таким не нужны.
#[derive(Default)]
struct Names {
    after_dot: bool,
    /// Глубина скобок внутри объявления структуры; `None` — мы не в нём.
    structure: Option<usize>,
}

impl Names {
    fn is_field<'a>(&self, next: impl FnOnce() -> Option<&'a str>) -> bool {
        self.after_dot || (self.structure == Some(1) && next() == Some(":"))
    }

    fn pass(&mut self, token: &Token<'_>) {
        if token.kind == Kind::Rest {
            return;
        }
        self.after_dot = token.text == ".";
        self.structure = match (self.structure, token.text) {
            (None, "struct") => Some(0),
            (Some(depth), "{") => Some(depth + 1),
            (Some(1), "}") => None,
            (Some(depth), "}") => Some(depth.saturating_sub(1)),
            (structure, _) => structure,
        };
    }
}

fn refuse_foreign_things(tokens: &[Token<'_>]) -> Result<(), ShaderRefusal> {
    let refused = |what: &str| Err(ShaderRefusal::Forbidden(what.to_owned()));
    for (index, token) in tokens.iter().enumerate() {
        let following = |step: usize| tokens.get(index + step).map(|token| token.text);
        match token.text {
            // Привязки, точки входа и размеры групп раздаёт программа.
            "@" => return refused(&format!("@{}", following(1).unwrap_or_default())),
            "var" if following(1) == Some("<") => {
                let space = following(2).unwrap_or_default();
                if !matches!(space, "private" | "function") {
                    return refused(&format!("var<{space}>"));
                }
            }
            name if token.kind == Kind::Name => {
                let is_program_name = name.starts_with(HOST)
                    || name.strip_prefix('n').is_some_and(|rest| {
                        let digits =
                            rest.trim_start_matches(|letter: char| letter.is_ascii_digit());
                        digits.len() < rest.len() && digits.starts_with('_')
                    });
                if is_program_name || DIRECTIVES.contains(&name) {
                    return refused(name);
                }
            }
            _ => {}
        }
    }
    Ok(())
}

/// Имена, которые автор объявил на верхнем уровне.
fn declared<'a>(tokens: &[Token<'a>]) -> HashSet<&'a str> {
    let mut declared = HashSet::new();
    let mut depth = 0usize;
    let mut tokens = tokens.iter().peekable();
    while let Some(token) = tokens.next() {
        match token.text {
            "{" | "(" => depth += 1,
            "}" | ")" => depth = depth.saturating_sub(1),
            "fn" | "const" | "struct" | "alias" if depth == 0 => {
                declared.extend(tokens.peek().map(|name| name.text));
            }
            "var" if depth == 0 => {
                // `var<private> имя`: угловые скобки пропускаются.
                let name = tokens.find(|token| {
                    token.kind == Kind::Name && !matches!(token.text, "private" | "function")
                });
                declared.extend(name.map(|name| name.text));
            }
            _ => {}
        }
    }
    declared
}

/// Номера слов, открывающих тела циклов: сразу за ними встаёт проверка.
fn loop_bodies(tokens: &[Token<'_>]) -> Result<HashSet<usize>, ShaderRefusal> {
    let mut bodies = HashSet::new();
    // Для начатого, но не открытого цикла — глубина круглых скобок, где он начался.
    let mut waiting: Option<usize> = None;
    let mut depth = 0usize;
    for (index, token) in tokens.iter().enumerate() {
        match token.text {
            "(" | "[" => depth += 1,
            ")" | "]" => depth = depth.saturating_sub(1),
            "for" | "while" | "loop" if token.kind == Kind::Name => waiting = Some(depth),
            "{" if waiting == Some(depth) => {
                bodies.insert(index);
                waiting = None;
            }
            _ => {}
        }
    }
    if waiting.is_some() {
        return Err(ShaderRefusal::LoopWithoutBody);
    }
    Ok(bodies)
}

/// Отказывает, если вложенные вызовы раскрываются в непомерную работу.
fn check_expansion(tokens: &[Token<'_>]) -> Result<(), ShaderRefusal> {
    let functions = functions(tokens);
    let mut known = HashMap::new();
    for name in functions.keys() {
        let words = expanded(name, &functions, &mut known, functions.len())?;
        if words > MAX_EXPANDED_WORDS {
            return Err(ShaderRefusal::TooLong {
                function: (*name).to_owned(),
            });
        }
    }
    Ok(())
}

/// Слова каждой функции.
fn functions<'a>(tokens: &[Token<'a>]) -> HashMap<&'a str, Vec<&'a str>> {
    let mut functions: HashMap<&str, Vec<&str>> = HashMap::new();
    let mut tokens = tokens.iter();
    let mut current = None;
    let mut depth = 0usize;
    while let Some(token) = tokens.next() {
        match token.text {
            "fn" if depth == 0 => current = tokens.next().map(|name| name.text),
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

/// `left` — сколько ещё вызовов может быть вложено: длиннее всего списка функций цепочка бывает, только если
/// она замкнулась.
fn expanded<'a>(
    name: &'a str,
    functions: &HashMap<&'a str, Vec<&'a str>>,
    known: &mut HashMap<&'a str, u64>,
    left: usize,
) -> Result<u64, ShaderRefusal> {
    if let Some(words) = known.get(name) {
        return Ok(*words);
    }
    let Some(left) = left.checked_sub(1) else {
        return Err(ShaderRefusal::CallsItself {
            function: name.to_owned(),
        });
    };
    let mut total = 0u64;
    let body = functions.get(name).map_or(&[][..], Vec::as_slice);
    for (place, word) in body.iter().enumerate() {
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

#[cfg(test)]
mod tests {
    use super::*;

    const PLAIN: &str = "fn sound(frame: u32, channel: u32) -> f32 { return level(frame); }";

    fn rewrite(source: &str) -> Result<String, ShaderRefusal> {
        rewritten(source, "n0_", &["level".into()], Over::Frames)
    }

    #[test]
    fn names_get_the_prefix_and_fields_do_not() {
        let source = "struct Voice { level: f32, own: f32 }
/* level */ fn helper(level: f32) -> Voice { return Voice(level, 1.5e-3f); }
fn sound(frame: u32, channel: u32) -> f32 { return helper(level(frame)).level * f32(frames); }";
        let text = rewrite(source).unwrap();
        assert_eq!(
            text,
            "struct n0_Voice { level: f32, own: f32 }
/* level */ fn n0_helper(n0_level: f32) -> n0_Voice { return n0_Voice(n0_level, 1.5e-3f); }
fn n0_sound(frame: u32, channel: u32) -> f32 { return n0_helper(n0_level(frame)).level * f32(host_frames); }
"
        );
        assert_eq!(text.lines().count(), source.lines().count());
    }

    #[test]
    fn every_loop_carries_the_limit() {
        let source = "fn sound(frame: u32, channel: u32) -> f32 {
    var sum = 0.0;
    for (var turn = 0u; turn < 4u; turn++) { while sum < 1.0 { sum += 0.1; } }
    loop { break; }
    return sum;
}";
        let text = rewrite(source).unwrap();
        assert_eq!(text.matches("{ if host_spent() { break; }").count(), 3);
    }

    #[test]
    fn a_shader_cannot_reach_beyond_its_own_words() {
        let forbidden = |what: &str| Err(ShaderRefusal::Forbidden(what.to_owned()));
        for (line, what) in [
            (
                "@group(0) @binding(9) var<storage, read> other: array<f32>;",
                "@group",
            ),
            (
                "var<storage, read_write> other: array<f32>;",
                "var<storage>",
            ),
            ("var<workgroup> shared: u32;", "var<workgroup>"),
            ("fn peek() -> f32 { return host_told[0]; }", "host_told"),
            ("fn peek() -> f32 { return n1_sound(0u, 0u); }", "n1_sound"),
            ("enable f16;", "enable"),
        ] {
            assert_eq!(rewrite(&format!("{line}\n{PLAIN}")), forbidden(what));
        }
        assert!(rewrite(&format!("var<private> note: f32;\n{PLAIN}")).is_ok());
    }

    #[test]
    fn misshapen_shaders_say_what_is_wrong() {
        assert_eq!(
            rewrite("fn run(channel: u32) {}"),
            Err(ShaderRefusal::NoMain(Over::Frames))
        );
        let twice = format!("fn level(frame: u32) -> f32 {{ return 1.0; }}\n{PLAIN}");
        assert_eq!(
            rewrite(&twice),
            Err(ShaderRefusal::NameTaken("level".into()))
        );
        let mut doubling = String::from("fn f0() -> f32 { return 1.0; }\n");
        for index in 1..30 {
            let before = index - 1;
            doubling += &format!("fn f{index}() -> f32 {{ return f{before}() + f{before}(); }}\n");
        }
        let refusal = rewrite(&format!("{doubling}{PLAIN}"));
        assert!(matches!(refusal, Err(ShaderRefusal::TooLong { .. })));
        let circle =
            format!("fn a() -> f32 {{ return b(); }} fn b() -> f32 {{ return a(); }}\n{PLAIN}");
        assert!(matches!(
            rewrite(&circle),
            Err(ShaderRefusal::CallsItself { .. })
        ));
    }
}
