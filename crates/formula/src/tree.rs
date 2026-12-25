//! Разбор: из слов строится дерево. Смысла слов оно ещё не знает.
use crate::{
    mistake::Mistake,
    words::{Word, split},
};
use std::ops::Range;

/// Глубже не вкладывают и длинные формулы, а стек процессора конечен: это защита памяти, а не выбор человека.
const MOST_NESTED: u32 = 64;

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Expr {
    pub(crate) at: Range<usize>,
    pub(crate) kind: ExprKind,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum ExprKind {
    Number(f32),
    Name(String),
    Negate(Box<Expr>),
    Not(Box<Expr>),
    Binary(Binary, Box<Expr>, Box<Expr>),
    Call {
        name: String,
        arguments: Vec<Expr>,
    },
    /// `place.x`
    Part {
        of: Box<Expr>,
        name: String,
    },
    /// `Width.at(time - 1)`
    Moment {
        of: Box<Expr>,
        moment: Box<Expr>,
    },
    If(Box<Choice>),
    Body(Box<Body>),
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Choice {
    pub(crate) condition: Expr,
    pub(crate) then: Expr,
    pub(crate) other: Expr,
}

/// `let` по порядку и то, чему всё это равно.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Body {
    pub(crate) names: Vec<Named>,
    pub(crate) result: Expr,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Named {
    pub(crate) at: Range<usize>,
    pub(crate) name: String,
    pub(crate) value: Expr,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Binary {
    Or,
    And,
    Less,
    More,
    NotMore,
    NotLess,
    Same,
    Different,
    Add,
    Subtract,
    Multiply,
    Divide,
    Remainder,
}

/// Знаки от самых слабых к самым сильным: `a + b * c` — это `a + (b * c)`.
const LEVELS: [&[(&str, Binary)]; 5] = [
    &[("||", Binary::Or)],
    &[("&&", Binary::And)],
    &[
        ("<", Binary::Less),
        (">", Binary::More),
        ("<=", Binary::NotMore),
        (">=", Binary::NotLess),
        ("==", Binary::Same),
        ("!=", Binary::Different),
    ],
    &[("+", Binary::Add), ("-", Binary::Subtract)],
    &[
        ("*", Binary::Multiply),
        ("/", Binary::Divide),
        ("%", Binary::Remainder),
    ],
];
/// Уровень сравнений: `a < b < c` почти всегда ошибка.
const COMPARISONS: usize = 2;

pub(crate) fn parse(text: &str) -> Result<Body, Mistake> {
    let mut parser = Parser {
        words: split(text)?,
        next: 0,
        nested: 0,
    };
    let body = parser.body()?;
    match parser.word() {
        Word::End => Ok(body),
        _ => Err(parser.fail("This part is not connected to the rest: a sign is missing")),
    }
}

struct Parser<'a> {
    /// Последним всегда стоит `Word::End`.
    words: Vec<(Word<'a>, Range<usize>)>,
    next: usize,
    nested: u32,
}

impl<'a> Parser<'a> {
    fn word(&self) -> &Word<'a> {
        &self.words[self.next].0
    }

    fn place(&self) -> Range<usize> {
        self.words[self.next].1.clone()
    }

    fn step(&mut self) {
        // `End` остаётся последним навсегда.
        self.next = (self.next + 1).min(self.words.len() - 1);
    }

    fn fail(&self, text: &str) -> Mistake {
        Mistake::new(self.place(), text)
    }

    fn takes(&mut self, sign: &str) -> bool {
        let is_here = matches!(self.word(), Word::Sign(found) if *found == sign);
        if is_here {
            self.step();
        }
        is_here
    }

    fn needs(&mut self, sign: &str) -> Result<(), Mistake> {
        if self.takes(sign) {
            return Ok(());
        }
        Err(self.fail(&format!("“{sign}” is expected here")))
    }

    fn takes_name(&mut self, name: &str) -> bool {
        let is_here = matches!(self.word(), Word::Name(found) if *found == name);
        if is_here {
            self.step();
        }
        is_here
    }

    /// Место от начала `from` до последнего прочитанного слова.
    fn since(&self, from: usize) -> Range<usize> {
        from..self.words[self.next.saturating_sub(1)].1.end.max(from)
    }

    fn body(&mut self) -> Result<Body, Mistake> {
        let mut names = Vec::new();
        while self.takes_name("let") {
            let at = self.place();
            let Word::Name(name) = *self.word() else {
                return Err(self.fail("A name is expected after “let”"));
            };
            self.step();
            self.needs("=")?;
            let value = self.expression()?;
            self.needs(";")?;
            names.push(Named {
                at,
                name: name.to_owned(),
                value,
            });
        }
        let result = self.expression()?;
        // Точка с запятой в самом конце — привычка, а не ошибка.
        self.takes(";");
        Ok(Body { names, result })
    }

    fn expression(&mut self) -> Result<Expr, Mistake> {
        self.nested += 1;
        if self.nested > MOST_NESTED {
            return Err(self.fail("Too many brackets inside each other. Use “let” to split it"));
        }
        let expression = self.level(0);
        self.nested -= 1;
        expression
    }

    fn level(&mut self, level: usize) -> Result<Expr, Mistake> {
        let Some(signs) = LEVELS.get(level) else {
            return self.signed();
        };
        let from = self.place().start;
        let mut left = self.level(level + 1)?;
        let mut count = 0;
        while let Some(sign) = self.binary(signs) {
            count += 1;
            if level == COMPARISONS && count > 1 {
                return Err(self.fail("Join two comparisons with “&&”: a < b && b < c"));
            }
            let right = self.level(level + 1)?;
            left = Expr {
                at: self.since(from),
                kind: ExprKind::Binary(sign, left.into(), right.into()),
            };
        }
        Ok(left)
    }

    fn binary(&mut self, signs: &[(&str, Binary)]) -> Option<Binary> {
        let Word::Sign(found) = *self.word() else {
            return None;
        };
        let (_, sign) = signs.iter().find(|(text, _)| *text == found)?;
        self.step();
        Some(*sign)
    }

    fn signed(&mut self) -> Result<Expr, Mistake> {
        let from = self.place().start;
        // Минусов подряд бывает сколько угодно, поэтому они считаются циклом, а не вложенностью.
        let mut signs = Vec::new();
        loop {
            if self.takes("-") {
                signs.push(ExprKind::Negate as fn(Box<Expr>) -> ExprKind);
            } else if self.takes("!") {
                signs.push(ExprKind::Not);
            } else {
                break;
            }
        }
        let mut value = self.with_parts()?;
        for sign in signs.into_iter().rev().take(MOST_NESTED as usize) {
            value = Expr {
                at: self.since(from),
                kind: sign(value.into()),
            };
        }
        Ok(value)
    }

    /// Значение и всё, что после точки: `place.x`, `Width.at(time - 1)`.
    fn with_parts(&mut self) -> Result<Expr, Mistake> {
        let from = self.place().start;
        let mut value = self.single()?;
        while self.takes(".") {
            let Word::Name(name) = *self.word() else {
                return Err(self.fail("A part is expected after the dot: x, y, r, g…"));
            };
            let name_place = self.place();
            self.step();
            let kind = if self.takes("(") {
                if name != "at" {
                    let text = format!("Write it the other way round: {name}(…)");
                    return Err(Mistake::new(name_place, text));
                }
                let moment = self.expression()?;
                self.needs(")")?;
                ExprKind::Moment {
                    of: value.into(),
                    moment: moment.into(),
                }
            } else {
                ExprKind::Part {
                    of: value.into(),
                    name: name.to_owned(),
                }
            };
            value = Expr {
                at: self.since(from),
                kind,
            };
        }
        Ok(value)
    }

    fn single(&mut self) -> Result<Expr, Mistake> {
        let at = self.place();
        let word = self.word().clone();
        let kind = match word {
            Word::Number(value) => {
                self.step();
                ExprKind::Number(value)
            }
            Word::Name("if") => return self.choice(),
            Word::Name(word @ ("else" | "let")) => {
                return Err(self.fail(&format!("“{word}” cannot stand here")));
            }
            Word::Name(name) => {
                self.step();
                if self.takes("(") {
                    let arguments = self.arguments()?;
                    ExprKind::Call {
                        name: name.to_owned(),
                        arguments,
                    }
                } else {
                    ExprKind::Name(name.to_owned())
                }
            }
            Word::Sign("(") => {
                self.step();
                let inner = self.expression()?;
                if matches!(self.word(), Word::Sign(",")) {
                    let text = "Use vec2(x, y) for two numbers and a dot in 1.5";
                    return Err(self.fail(text));
                }
                self.needs(")")?;
                inner.kind
            }
            Word::Sign("{") => {
                self.step();
                self.braces()?.kind
            }
            Word::End => return Err(self.fail("The formula stops here: a value is missing")),
            Word::Sign(sign) => {
                return Err(self.fail(&format!("A value is expected instead of “{sign}”")));
            }
        };
        Ok(Expr {
            at: self.since(at.start),
            kind,
        })
    }

    fn arguments(&mut self) -> Result<Vec<Expr>, Mistake> {
        let mut arguments = Vec::new();
        while !self.takes(")") {
            arguments.push(self.expression()?);
            if !self.takes(",") {
                self.needs(")")?;
                break;
            }
        }
        Ok(arguments)
    }

    /// Содержимое фигурных скобок; открывающая уже прочитана.
    fn braces(&mut self) -> Result<Expr, Mistake> {
        let from = self.place().start;
        let body = self.body()?;
        self.needs("}")?;
        Ok(Expr {
            at: self.since(from),
            kind: ExprKind::Body(body.into()),
        })
    }

    fn choice(&mut self) -> Result<Expr, Mistake> {
        let from = self.place().start;
        // «Иначе если» вкладывается, поэтому длинная цепочка тоже ограничена.
        self.nested += 1;
        if self.nested > MOST_NESTED {
            return Err(self.fail("Too many “if” inside each other"));
        }
        self.step();
        let condition = self.expression()?;
        self.needs("{")?;
        let then = self.braces()?;
        if !self.takes_name("else") {
            return Err(self.fail("“if” needs “else”: a knob always has a value"));
        }
        let other = if matches!(self.word(), Word::Name("if")) {
            self.choice()?
        } else {
            self.needs("{")?;
            self.braces()?
        };
        self.nested -= 1;
        let choice = Choice {
            condition,
            then,
            other,
        };
        Ok(Expr {
            at: self.since(from),
            kind: ExprKind::If(choice.into()),
        })
    }
}
