//! Разбор текста эффекта: какая в нём главная функция и какие имена он заводит.
//!
//! Эффекты склеиваются в один шейдер, а пишут их независимо, поэтому одинаковые имена
//! в разных файлах — обычное дело. Перед склейкой каждому файлу достаётся своя приставка.
use super::guard;
use crate::render::colour::Space;
use std::collections::HashSet;

/// Что эффекту нужно от картинки. Это видно по его главной функции.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::render) enum Reads {
    /// `fn pixel`: хватает цвета своей точки, поэтому эффект склеивается с предыдущим.
    Pixel,
    /// `fn area`: нужны соседние точки готовой картинки, поэтому эффект начинает новый проход.
    Area,
}

/// Поле места точки, в котором лежит время эффекта.
const CLOCK: &str = "time";

/// Дополнительный вход главной функции.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(in crate::render) enum Input {
    /// Цвет этой же точки другой картинки: рендер читает его сам и отдаёт в нужном виде.
    Colour(Space),
    /// Цветная картинка целиком: шейдер читает её где хочет, а рендер готовит заранее в нужном
    /// виде.
    Picture(Space),
    /// Картинка целиком: таблица, маска.
    Data,
}

impl Input {
    /// Чем такой вход выглядит со стороны рендера, когда переводить ничего не надо.
    pub(super) const fn stored(self) -> Self {
        match self {
            Self::Colour(space) | Self::Picture(space) => Self::Colour(space),
            Self::Data => Self::Data,
        }
    }
}

/// Чего главная функция ждёт и что отдаёт.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::render) struct Signature {
    pub(super) reads: Reads,
    /// В каком виде нужен цвет или вся картинка. `None` — годится любой.
    pub(super) takes: Option<Space>,
    /// Входы после первого и до места точки.
    pub(super) inputs: Vec<Input>,
    /// `None` — вид цвета остаётся прежним.
    pub(super) gives: Option<Space>,
    /// Меняется ли картинка сама, без ключей: шейдер спрашивает время.
    pub(super) moves: bool,
    /// Просит ли эффект момент своего расчёта; стоит он сразу за местом точки.
    pub(super) takes_now: bool,
}

impl Signature {
    pub(in crate::render) fn inputs(&self) -> &[Input] {
        &self.inputs
    }

    /// Вид цвета, который нужен на входе. `None` — любой.
    pub(in crate::render) const fn takes(&self) -> Option<Space> {
        self.takes
    }

    /// Вид цвета на выходе. `None` — прежний.
    pub(in crate::render) const fn gives(&self) -> Option<Space> {
        self.gives
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Name,
    Mark,
    /// Пробелы, комментарии и числа.
    Rest,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Token<'a> {
    pub(super) kind: Kind,
    pub(super) text: &'a str,
}

/// Структура с ручками эффекта называется только так.
pub(in crate::render) const PARAMETERS: &str = "Params";
/// Тип аргумента с местом точки.
const PLACE: &str = "Place";
/// Тип аргумента с моментом расчёта: он есть только у инструментов с памятью.
pub(in crate::render) const NOW: &str = "Now";
/// Таблица, маска или плоскость декодера.
const TEXTURE: &str = "texture_2d";
/// Картинка, вид цвета которой эффекту не важен.
const ANY_PICTURE: &str = "AnyPicture";
/// Результат функции, которая не меняет цвет, а только переставляет точки.
const UNCHANGED: &str = "AsStored";

/// Разобранный файл, какой бы ни была его главная функция.
pub(in crate::render) struct SourceText<'a> {
    tokens: Vec<Token<'a>>,
    /// Имена, заведённые на верхнем уровне файла.
    names: HashSet<&'a str>,
    /// Номера полей структур в `tokens`: их видно только через точку, и приставка им не нужна.
    fields: HashSet<usize>,
    /// Скобки, открывающие тела циклов.
    loops: Vec<usize>,
}

/// Файл эффекта, который рисует картинку: в нём `pixel` или `area`.
pub(super) struct EffectSource<'a> {
    text: SourceText<'a>,
    signature: Signature,
}

impl<'a> EffectSource<'a> {
    /// В ошибке — что в файле нарушает договор с рендером.
    pub(super) fn parse(text: &'a str) -> Result<Self, String> {
        let text = SourceText::parse(text)?;
        let reads = match (text.has("pixel"), text.has("area")) {
            (true, false) => Reads::Pixel,
            (false, true) => Reads::Area,
            (true, true) => return Err("keep one main function: either `pixel` or `area`".into()),
            (false, false) => return Err("there is no main function `pixel` or `area`".into()),
        };
        Ok(Self {
            signature: signature(&text, reads)?,
            text,
        })
    }

    pub(super) const fn signature(&self) -> &Signature {
        &self.signature
    }

    pub(super) const fn text(&self) -> &SourceText<'a> {
        &self.text
    }

    pub(super) fn has_parameters(&self) -> bool {
        self.text.has(PARAMETERS)
    }
}

impl<'a> SourceText<'a> {
    pub(in crate::render) fn parse(text: &'a str) -> Result<Self, String> {
        let tokens = split(text)?;
        let (names, fields) = declarations(&tokens)?;
        guard::check_expansion(&tokens)?;
        let loops = guard::loop_bodies(&tokens)?;
        Ok(Self {
            tokens,
            names,
            fields,
            loops,
        })
    }

    /// Объявлено ли это имя в самом файле.
    pub(in crate::render) fn has(&self, name: &str) -> bool {
        self.names.contains(name)
    }

    /// Встречается ли имя в тексте хоть раз.
    pub(in crate::render) fn mentions(&self, name: &str) -> bool {
        let mut tokens = self.tokens.iter();
        tokens.any(|token| token.kind == Kind::Name && token.text == name)
    }

    /// Слова без пробелов и комментариев.
    fn words(&self) -> impl Iterator<Item = &'a str> {
        let meaningful = self.tokens.iter().filter(|token| token.kind != Kind::Rest);
        meaningful.map(|token| token.text)
    }

    /// Типы аргументов функции и всё, что написано после них. Для неизвестной функции — пусто.
    pub(in crate::render) fn arguments(&self, function: &str) -> (Vec<&'a str>, Vec<&'a str>) {
        let words: Vec<_> = self.words().collect();
        let header = words
            .windows(2)
            .position(|pair| pair == ["fn", function])
            .map_or(&[][..], |start| &words[start..]);
        let end = header.iter().position(|word| *word == ")");
        let (arguments, rest) = header.split_at(end.unwrap_or(header.len()));
        // Двоеточие в списке аргументов стоит только между именем и типом.
        let types = arguments.windows(2).filter(|pair| pair[0] == ":");
        (types.map(|pair| pair[1]).collect(), rest.to_vec())
    }

    /// Поля структуры `Params` по порядку вместе с их типами.
    pub(in crate::render) fn parameters(&self) -> Result<Vec<(&'a str, String)>, String> {
        let mut words = self.words().peekable();
        let mut fields = Vec::new();
        while let Some(word) = words.next() {
            if word == "struct" && words.peek() == Some(&PARAMETERS) {
                break;
            }
        }
        words.next();
        if words.next() != Some("{") {
            return Ok(fields);
        }
        while let Some(name) = words.next().filter(|word| *word != "}") {
            if words.next() != Some(":") {
                return Err(format!("write the `Params` field `{name}` as `name: type`"));
            }
            let mut kind = String::new();
            while let Some(word) = words.next_if(|word| !matches!(*word, "," | "}")) {
                kind.push_str(word);
            }
            words.next_if_eq(&",");
            fields.push((name, kind));
        }
        Ok(fields)
    }

    /// Тот же текст, где все свои имена начинаются с `prefix`, а циклы не бесконечны. `given` — имена, которые этому файлу
    /// даёт сборка: приставка нужна и им.
    pub(in crate::render) fn with_prefix(&self, prefix: &str, given: &[String]) -> String {
        let mut text = String::new();
        let mut previous = "";
        for (index, token) in self.tokens.iter().enumerate() {
            let own = token.kind == Kind::Name
                && (self.names.contains(token.text) || given.iter().any(|name| name == token.text))
                && !matches!(previous, "." | "@")
                && !self.fields.contains(&index);
            if own {
                text.push_str(prefix);
            }
            text.push_str(token.text);
            if self.loops.contains(&index) {
                text.push_str(&guard::check());
            }
            if token.kind != Kind::Rest {
                previous = token.text;
            }
        }
        text
    }
}

/// Типы аргументов и результата главной функции.
fn signature(text: &SourceText<'_>, reads: Reads) -> Result<Signature, String> {
    let function = match reads {
        Reads::Pixel => "pixel",
        Reads::Area => "area",
    };
    let (types, result) = text.arguments(function);
    let takes_now = types.contains(&NOW);
    let mut types = types.into_iter();
    let first = types.next().unwrap_or("nothing");
    let takes = match reads {
        Reads::Pixel => Some(Space::declared_by(first).ok_or_else(|| {
            format!("`pixel` takes a colour: `Light`, `Grade` or `Screen`, not {first}")
        })?),
        // Источник читает не картинку, а свои плоскости.
        Reads::Area if matches!(first, ANY_PICTURE | TEXTURE) => None,
        Reads::Area => Some(Space::of_picture(first).ok_or_else(|| {
            format!(
                "`area` takes `LightPicture`, `GradePicture`, `ScreenPicture` or `{ANY_PICTURE}`, \
                 not {first}"
            )
        })?),
    };
    let inputs = types
        .take_while(|name| *name != PLACE)
        .map(|name| {
            let colour = Space::declared_by(name).map(Input::Colour);
            let picture = || Space::of_picture(name).map(Input::Picture);
            let data = || (name == TEXTURE).then_some(Input::Data);
            let input = colour.or_else(picture).or_else(data);
            input.ok_or_else(|| format!("`{function}` cannot take {name}"))
        })
        .collect::<Result<_, _>>()?;
    let gives = match result.as_slice() {
        [")", "-", ">", name, ..] => match Space::declared_by(name) {
            Some(space) => Some(space),
            None if *name == UNCHANGED && reads == Reads::Area => None,
            None => {
                return Err(format!(
                    "`{function}` returns a colour: `Light`, `Grade` or `Screen`, not {name}"
                ));
            }
        },
        _ => return Err(format!("`{function}` returns nothing")),
    };
    Ok(Signature {
        reads,
        takes,
        inputs,
        gives,
        moves: text.mentions(CLOCK),
        takes_now,
    })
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
                    .ok_or_else(|| format!("there is an extra bracket {}", token.text))?;
                if depth == 0 && token.text == "}" {
                    declaration = None;
                }
            }
            ";" if depth == 0 => declaration = None,
            word if depth == 0 && declaration.is_none() => {
                if !matches!(word, "fn" | "struct" | "const" | "alias") {
                    return Err(format!(
                        "only fn, struct, const and alias are allowed outside functions, not {word}"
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
        return Err("a bracket is not closed".into());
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
                return Err("a comment is not closed".into());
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
fn pixel(color: Grade, at: Place, p: Params) -> Grade { return color * curve(p.gain) * luminance(color.rgb); }";
        let source = EffectSource::parse(text).unwrap();
        let expected = Signature {
            reads: Reads::Pixel,
            takes: Some(Space::Grade),
            inputs: Vec::new(),
            gives: Some(Space::Grade),
            moves: false,
            takes_now: false,
        };
        assert_eq!(source.signature(), &expected);
        assert!(source.has_parameters());
        assert_eq!(
            source.text().with_prefix("a_", &[]),
            "/* gain /* внутри */ */ struct a_Params { gain: f32, size: vec2f }
const a_gain = 2.0e1; // gain
fn a_curve(x: f32) -> f32 { return x * a_gain; }
fn a_pixel(color: Grade, at: Place, p: a_Params) -> Grade { return color * a_curve(p.gain) * luminance(color.rgb); }"
        );
    }

    #[test]
    fn the_signature_tells_what_the_effect_needs() {
        let read = |text| EffectSource::parse(text).unwrap().signature().clone();
        let masked = "fn pixel(color: Grade, untouched: Screen, mask: texture_2d<f32>, at: Place) -> Light {}";
        let expected = Signature {
            reads: Reads::Pixel,
            takes: Some(Space::Grade),
            inputs: vec![Input::Colour(Space::Screen), Input::Data],
            gives: Some(Space::Light),
            moves: false,
            takes_now: false,
        };
        assert_eq!(read(masked), expected);
        let flip = "fn area(picture: AnyPicture, at: Place) -> AsStored {}";
        let expected = Signature {
            reads: Reads::Area,
            takes: None,
            inputs: Vec::new(),
            gives: None,
            moves: false,
            takes_now: false,
        };
        assert_eq!(read(flip), expected);
        let blur = read("fn area(picture: LightPicture, at: Place) -> Light {}");
        assert_eq!(blur.takes, Some(Space::Light));
    }

    #[test]
    fn knobs_are_read_in_the_order_they_are_written() {
        let text = "struct Params { size: vec2<f32>, /* : */ look: Curve,\n    gain: f32 }
fn advance(i: u32, now: Now, p: Params) { grid[i] = p.gain; }";
        let source = SourceText::parse(text).unwrap();
        let expected = [("size", "vec2<f32>"), ("look", "Curve"), ("gain", "f32")];
        let expected = expected.map(|(name, kind)| (name, kind.to_owned()));
        assert_eq!(source.parameters().unwrap(), expected);
        assert_eq!(source.arguments("advance").0, ["u32", "Now", "Params"]);
        assert!(source.mentions("grid") && !source.has("grid"));
        let given = ["grid".to_owned()];
        assert!(
            source
                .with_prefix("a_", &given)
                .contains("a_grid[i] = p.gain")
        );
        let empty = SourceText::parse("fn advance(i: u32) {}").unwrap();
        assert!(empty.parameters().unwrap().is_empty());
    }

    #[test]
    fn a_broken_contract_is_named() {
        let reason = |text| EffectSource::parse(text).err().unwrap();
        assert!(reason("fn other() {}").contains("no main function"));
        assert!(reason("fn pixel() {} fn area() {}").contains("one main"));
        assert!(reason("var<private> x: f32; fn pixel() {}").contains("var"));
        assert!(reason("@fragment fn pixel() {}").contains('@'));
        assert!(reason("fn pixel() {").contains("bracket"));
        assert!(reason("fn pixel() {} }").contains("bracket"));
        assert!(reason("/* fn pixel() {}").contains("comment"));
        assert!(reason("").contains("no main function"));
        // Без вида цвета рендер не знает, что подать и что получил.
        assert!(reason("fn pixel(color: vec4f, at: Place) -> Grade {}").contains("takes"));
        assert!(
            reason("fn pixel(color: Grade, at: Place) -> vec4f {}").contains("returns a colour")
        );
        assert!(
            reason("fn pixel(color: Grade, at: Place) -> AsStored {}").contains("returns a colour")
        );
        assert!(reason("fn pixel(color: Grade, at: Place) {}").contains("returns nothing"));
        assert!(reason("fn area(color: Grade, at: Place) -> Grade {}").contains("LightPicture"));
        assert!(
            reason("fn pixel(color: Grade, extra: vec4f, at: Place) -> Grade {}")
                .contains("cannot take")
        );
    }

    #[test]
    fn every_loop_gets_a_limit() {
        let text = "fn area(picture: LightPicture, at: Place) -> Light {
    for (var x = f(array(1)[0]); x < 2; x++) { while x > 1 { } }
    loop { continuing { break if x > 1; } }
    return look(picture, at.uv); // for { }
}";
        let source = EffectSource::parse(text)
            .unwrap()
            .text()
            .with_prefix("a_", &[]);
        assert_eq!(source.matches("{ if out_of_loops() { break; }").count(), 3);
        assert!(source.contains("x++) { if out"), "{source}");
        let reason = |text| EffectSource::parse(text).err().unwrap();
        let cheat = "fn pixel(color: Light, at: Place) -> Light { loops_left = 9; return color; }";
        assert!(reason(cheat).contains("reserved"));
    }

    /// Двадцать функций, каждая из которых дважды зовёт предыдущую, — это миллион вызовов.
    #[test]
    fn calls_that_multiply_are_refused() {
        let chain = |depth: usize| {
            let mut text = "fn f0(x: f32) -> f32 { return x; }".to_owned();
            for number in 1..=depth {
                let below = number - 1;
                text += &format!("fn f{number}(x: f32) -> f32 {{ return f{below}(f{below}(x)); }}");
            }
            text + "fn pixel(color: Light, at: Place) -> Light { return color; }"
        };
        assert!(EffectSource::parse(&chain(8)).is_ok());
        let reason = EffectSource::parse(&chain(20)).err().unwrap();
        assert!(reason.contains("too long"), "{reason}");
        // Переменная с именем функции — не вызов.
        let twin = "fn curve(x: f32) -> f32 { return x; }
fn pixel(color: Light, at: Place) -> Light { let curve = curve(1.0); return color * curve; }";
        assert!(EffectSource::parse(twin).is_ok());
        let circle = "fn a() { b(); } fn b() { a(); }
fn pixel(color: Light, at: Place) -> Light { return color; }";
        let reason = EffectSource::parse(circle).err().unwrap();
        assert!(reason.contains("calls itself"), "{reason}");
    }
}
