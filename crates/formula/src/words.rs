//! Текст формулы, разрезанный на слова, числа и знаки.
use crate::mistake::Mistake;
use std::ops::Range;

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Word<'a> {
    Number(f32),
    Name(&'a str),
    /// Знак, в том числе из двух букв: `<=`, `&&`.
    Sign(&'static str),
    End,
}

/// Длинные знаки стоят раньше своих начал: `<=` не должен прочитаться как `<`.
const SIGNS: [&str; 24] = [
    "<=", ">=", "==", "!=", "&&", "||", "+", "-", "*", "/", "%", "(", ")", "{", "}", ",", ";", "=",
    "<", ">", "!", ".", "[", "]",
];

pub(crate) fn split(text: &str) -> Result<Vec<(Word<'_>, Range<usize>)>, Mistake> {
    let mut words = Vec::new();
    let mut at = 0;
    while let Some(letter) = text[at..].chars().next() {
        let rest = &text[at..];
        if letter.is_whitespace() {
            at += letter.len_utf8();
            continue;
        }
        let (word, length) = if starts_number(rest) {
            number(rest, at)?
        } else if letter.is_alphabetic() || letter == '_' {
            let is_part = |letter: char| letter.is_alphanumeric() || letter == '_';
            let length = rest.find(|letter| !is_part(letter)).unwrap_or(rest.len());
            (Word::Name(&rest[..length]), length)
        } else {
            let sign = SIGNS.into_iter().find(|sign| rest.starts_with(sign));
            let sign = sign.ok_or_else(|| {
                let place = at..at + letter.len_utf8();
                Mistake::new(place, format!("“{letter}” does not belong in a formula"))
            })?;
            (Word::Sign(sign), sign.len())
        };
        words.push((word, at..at + length));
        at += length;
    }
    words.push((Word::End, text.len()..text.len()));
    Ok(words)
}

/// `.5` — тоже число, а точка в `place.x` — нет.
fn starts_number(rest: &str) -> bool {
    let digits = rest.strip_prefix('.').unwrap_or(rest);
    digits.starts_with(|letter: char| letter.is_ascii_digit())
}

fn number(rest: &str, at: usize) -> Result<(Word<'_>, usize), Mistake> {
    let is_part = |letter: char| letter.is_ascii_digit() || letter == '.';
    let length = rest.find(|letter| !is_part(letter)).unwrap_or(rest.len());
    let place = at..at + length;
    let value: Option<f32> = rest[..length]
        .parse()
        .ok()
        .filter(|it: &f32| it.is_finite());
    let value = value.ok_or_else(|| {
        Mistake::new(
            place.clone(),
            format!("“{}” is not a number", &rest[..length]),
        )
    })?;
    // Запятая вместо точки разрезала бы число на два: `vec2(1,5, 2)` человек не заметит.
    Ok((Word::Number(value), length))
}
