//! Разбор текста эффекта: какая в нём главная функция и какие имена он заводит.
//!
//! Эффекты склеиваются в один шейдер, а пишут их независимо, поэтому одинаковые имена
//! в разных файлах — обычное дело. Перед склейкой каждому файлу достаётся своя приставка.
use std::collections::HashSet;

/// Что эффекту нужно от картинки. Это видно по его главной функции.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::render) enum Reads {
    /// `fn pixel`: хватает цвета своей точки, поэтому эффект склеивается с предыдущим.
    Pixel,
    /// `fn area`: нужны соседние точки готовой картинки, поэтому эффект начинает новый проход.
    Area,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Name,
    Mark,
    /// Пробелы, комментарии и числа.
    Rest,
}

#[derive(Clone, Copy, Debug)]
struct Token<'a> {
    kind: Kind,
    text: &'a str,
}

/// Структура с ручками эффекта называется только так.
const PARAMETERS: &str = "Params";

pub(super) struct EffectSource<'a> {
    tokens: Vec<Token<'a>>,
    /// Имена, заведённые на верхнем уровне файла.
    names: HashSet<&'a str>,
    /// Номера полей структур в `tokens`: их видно только через точку, и приставка им не нужна.
    fields: HashSet<usize>,
    reads: Reads,
}

impl<'a> EffectSource<'a> {
    /// В ошибке — что в файле нарушает договор с рендером.
    pub(super) fn parse(text: &'a str) -> Result<Self, String> {
        let tokens = split(text)?;
        let (names, fields) = declarations(&tokens)?;
        let reads = match (names.contains("pixel"), names.contains("area")) {
            (true, false) => Reads::Pixel,
            (false, true) => Reads::Area,
            (true, true) => return Err("нужна одна главная функция: pixel или area".into()),
            (false, false) => return Err("нет главной функции pixel или area".into()),
        };
        Ok(Self {
            tokens,
            names,
            fields,
            reads,
        })
    }

    pub(super) const fn reads(&self) -> Reads {
        self.reads
    }

    pub(super) fn has_parameters(&self) -> bool {
        self.names.contains(PARAMETERS)
    }

    /// Тот же текст, где все свои имена начинаются с `prefix`.
    pub(super) fn with_prefix(&self, prefix: &str) -> String {
        let mut text = String::new();
        let mut previous = "";
        for (index, token) in self.tokens.iter().enumerate() {
            let own = token.kind == Kind::Name
                && self.names.contains(token.text)
                && !matches!(previous, "." | "@")
                && !self.fields.contains(&index);
            if own {
                text.push_str(prefix);
            }
            text.push_str(token.text);
            if token.kind != Kind::Rest {
                previous = token.text;
            }
        }
        text
    }
}

/// Имена верхнего уровня и номера полей структур.
fn declarations<'a>(tokens: &[Token<'a>]) -> Result<(HashSet<&'a str>, HashSet<usize>), String> {
    let mut names = HashSet::new();
    let mut fields = HashSet::new();
    let mut depth = 0usize;
    // Слово, с которого началось нынешнее объявление верхнего уровня.
    let mut declaration: Option<&str> = None;
    let mut named = false;
    let mut meaningful = tokens
        .iter()
        .enumerate()
        .filter(|(_, token)| token.kind != Kind::Rest)
        .peekable();
    while let Some((index, token)) = meaningful.next() {
        match token.text {
            "{" | "(" | "[" => depth += 1,
            "}" | ")" | "]" => {
                depth = depth
                    .checked_sub(1)
                    .ok_or_else(|| format!("лишняя скобка {}", token.text))?;
                if depth == 0 && token.text == "}" {
                    declaration = None;
                }
            }
            ";" if depth == 0 => declaration = None,
            word if depth == 0 && declaration.is_none() => {
                if !matches!(word, "fn" | "struct" | "const" | "alias") {
                    return Err(format!(
                        "вне функций можно объявить только fn, struct, const и alias, а здесь {word}"
                    ));
                }
                declaration = Some(word);
                named = false;
            }
            word if depth == 0 && token.kind == Kind::Name && !named => {
                names.insert(word);
                named = true;
            }
            _ if depth == 1
                && declaration == Some("struct")
                && token.kind == Kind::Name
                && meaningful.peek().is_some_and(|(_, next)| next.text == ":") =>
            {
                fields.insert(index);
            }
            _ => {}
        }
    }
    if depth > 0 {
        return Err("не закрыта скобка".into());
    }
    Ok((names, fields))
}

fn split(text: &str) -> Result<Vec<Token<'_>>, String> {
    let mut tokens = Vec::new();
    let mut rest = text;
    while let Some(first) = rest.chars().next() {
        let word = |character: char| character.is_alphanumeric() || character == '_';
        let until = |stop: &dyn Fn(char) -> bool| rest.find(stop).unwrap_or(rest.len());
        let (kind, length) = if rest.starts_with("//") {
            (Kind::Rest, until(&|character| character == '\n'))
        } else if rest.starts_with("/*") {
            (Kind::Rest, block_comment(rest)?)
        } else if first.is_whitespace() {
            (Kind::Rest, until(&|character| !character.is_whitespace()))
        } else if first.is_ascii_digit() {
            // Буквы в числе — это его вид (`2u`, `1e5`), а не имя.
            (
                Kind::Rest,
                until(&|character| !word(character) && character != '.'),
            )
        } else if word(first) {
            (Kind::Name, until(&|character| !word(character)))
        } else {
            (Kind::Mark, first.len_utf8())
        };
        let (token, following) = rest.split_at(length);
        tokens.push(Token { kind, text: token });
        rest = following;
    }
    Ok(tokens)
}

/// Длина комментария `/* … */`; в WGSL такие комментарии вкладываются друг в друга.
fn block_comment(text: &str) -> Result<usize, String> {
    let mut depth = 0usize;
    let mut position = 0;
    loop {
        let rest = &text[position..];
        if rest.starts_with("/*") {
            depth += 1;
            position += 2;
        } else if rest.starts_with("*/") {
            depth -= 1;
            position += 2;
            if depth == 0 {
                return Ok(position);
            }
        } else {
            let Some(next) = rest.chars().next() else {
                return Err("не закрыт комментарий".into());
            };
            position += next.len_utf8();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn own_names_get_a_prefix_and_everything_else_stays() {
        let text = "/* gain /* внутри */ */ struct Params { gain: f32, size: vec2f }
const gain = 2.0e1; // gain
fn curve(x: f32) -> f32 { return x * gain; }
fn pixel(color: vec4f, at: Place, p: Params) -> vec4f { return color * curve(p.gain) * luminance(color.rgb); }";
        let source = EffectSource::parse(text).unwrap();
        assert_eq!(source.reads(), Reads::Pixel);
        assert!(source.has_parameters());
        assert_eq!(
            source.with_prefix("a_"),
            "/* gain /* внутри */ */ struct a_Params { gain: f32, size: vec2f }
const a_gain = 2.0e1; // gain
fn a_curve(x: f32) -> f32 { return x * a_gain; }
fn a_pixel(color: vec4f, at: Place, p: a_Params) -> vec4f { return color * a_curve(p.gain) * luminance(color.rgb); }"
        );
    }

    #[test]
    fn a_broken_contract_is_named() {
        let reason = |text| EffectSource::parse(text).err().unwrap();
        assert!(reason("fn other() {}").contains("нет главной функции"));
        assert!(reason("fn pixel() {} fn area() {}").contains("одна главная"));
        assert!(reason("var<private> x: f32; fn pixel() {}").contains("var"));
        assert!(reason("@fragment fn pixel() {}").contains('@'));
        assert!(reason("fn pixel() {").contains("скобка"));
        assert!(reason("fn pixel() {} }").contains("скобка"));
        assert!(reason("/* fn pixel() {}").contains("комментарий"));
        assert!(reason("").contains("нет главной функции"));
    }
}
