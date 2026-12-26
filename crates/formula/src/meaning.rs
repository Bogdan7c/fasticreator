//! Смысл: дерево проверяется на типы и становится программой операций.
use crate::{
    Input, Kind, Repeats, Words,
    functions::FUNCTIONS,
    graph::{Draft, Graph, Id, Op},
    mistake::{Mistake, MistakeKind, similar},
    numbers,
    tree::{Binary, Body, Expr, ExprKind},
};
use std::ops::Range;

/// Защита памяти и времени кадра, а не выбор человека: чужой шаблон не должен принести формулу, которую
/// считают минутами. Самая длинная из настоящих не занимает и десятой части.
const MOST_OPERATIONS: usize = 4096;

/// Значение: его числа и что они значат вместе.
#[derive(Debug, Clone)]
struct Value {
    kind: Kind,
    parts: Vec<Id>,
}

impl Value {
    fn number(id: Id) -> Self {
        Self {
            kind: Kind::Number,
            parts: vec![id],
        }
    }

    fn flag(id: Id) -> Self {
        Self {
            kind: Kind::Flag,
            parts: vec![id],
        }
    }
}

/// Программа и входы, на которые ссылаются её `Op::Input`.
pub(crate) fn build(body: &Body, words: &Words<'_>) -> Result<(Graph, Vec<Input>), Mistake> {
    let mut builder = Builder {
        draft: Draft::default(),
        inputs: Vec::new(),
        names: Vec::new(),
        words,
    };
    let answer = builder.body(body)?;
    if answer.kind != words.own {
        let text = format!(
            "This knob needs {}, but the formula gives {}",
            words.own.about(),
            answer.kind.about()
        );
        return Err(Mistake::new(body.result.at.clone(), text));
    }
    let draft = &mut builder.draft;
    let answers: Vec<Id> = answer
        .parts
        .iter()
        .map(|part| draft.put(Op::Finish(*part)))
        .collect();
    let mut graph = builder.draft.finish(&answers);
    let inputs = keep_used(&mut graph, &builder.inputs);
    Ok((graph, inputs))
}

/// Входы, которые понадобились только лишним `let`, снаружи не спрашивают.
fn keep_used(graph: &mut Graph, all: &[Input]) -> Vec<Input> {
    let mut used: Vec<Input> = Vec::new();
    for op in &mut graph.ops {
        if let Op::Input(place) = op
            && let Some(input) = all.get(usize::from(*place))
        {
            // Одинаковых входов в программе нет, поэтому каждый встречается один раз.
            *place = used.len() as u16;
            used.push(*input);
        }
    }
    used
}

struct Builder<'a> {
    draft: Draft,
    inputs: Vec<Input>,
    /// Имена из `let`; ближнее стоит дальше.
    names: Vec<(String, Value)>,
    words: &'a Words<'a>,
}

impl Builder<'_> {
    fn input(&mut self, input: Input) -> Id {
        let known = self.inputs.iter().position(|it| *it == input);
        let place = known.unwrap_or_else(|| {
            self.inputs.push(input);
            self.inputs.len() - 1
        });
        self.draft.put(Op::Input(place as u16))
    }

    fn body(&mut self, body: &Body) -> Result<Value, Mistake> {
        let outside = self.names.len();
        for named in &body.names {
            if named.name == "if" || named.name == "else" || named.name == "let" {
                let text = format!("“{}” cannot be a name", named.name);
                return Err(Mistake::new(named.at.clone(), text));
            }
            let value = self.value(&named.value)?;
            self.names.push((named.name.clone(), value));
        }
        let result = self.value(&body.result);
        self.names.truncate(outside);
        result
    }

    fn value(&mut self, expr: &Expr) -> Result<Value, Mistake> {
        let value = match &expr.kind {
            ExprKind::Number(number) => Value::number(self.draft.number(numbers::finish(*number))),
            ExprKind::Name(name) => self.name(name, &expr.at)?,
            ExprKind::Negate(inner) => {
                let inner = self.numbers(inner)?;
                self.each(inner, |draft, part| draft.put(Op::Negate(part)))
            }
            ExprKind::Not(inner) => {
                let flag = self.flag(inner)?;
                Value::flag(self.draft.not(flag))
            }
            ExprKind::Binary(sign, one, other) => self.binary(*sign, one, other, &expr.at)?,
            ExprKind::Call { name, arguments } => self.call(name, arguments, &expr.at)?,
            ExprKind::Part { of, name } => self.part(of, name, &expr.at)?,
            ExprKind::Moment { of, moment } => self.moment(of, moment)?,
            ExprKind::If(choice) => {
                let condition = self.flag(&choice.condition)?;
                let then = self.value(&choice.then)?;
                let other = self.value(&choice.other)?;
                if then.kind != other.kind {
                    let text = format!(
                        "Both sides of “if” must be alike: here are {} and {}",
                        then.kind.about(),
                        other.kind.about()
                    );
                    return Err(Mistake::new(choice.other.at.clone(), text));
                }
                let kind = then.kind;
                let pairs = then.parts.into_iter().zip(other.parts);
                let draft = &mut self.draft;
                let parts = pairs
                    .map(|(then, other)| draft.put(Op::Select(condition, then, other)))
                    .collect();
                Value { kind, parts }
            }
            ExprKind::Body(body) => self.body(body)?,
        };
        if self.draft.len() > MOST_OPERATIONS {
            return Err(Mistake::new(expr.at.clone(), "The formula is too long"));
        }
        Ok(value)
    }

    fn name(&mut self, name: &str, at: &Range<usize>) -> Result<Value, Mistake> {
        if let Some((_, value)) = self.names.iter().rev().find(|(known, _)| known == name) {
            return Ok(value.clone());
        }
        let mut references = self.words.references.iter();
        if let Some(number) = references.position(|it| it.name == name) {
            let kind = self.words.references[number].kind;
            let parts = 0..kind.parts();
            let parts = parts.map(|part| self.input(Input::Reference { number, part }));
            let parts = parts.collect();
            return Ok(Value { kind, parts });
        }
        Ok(match name {
            "value" => {
                let kind = self.words.own;
                let parts = (0..kind.parts()).map(|part| self.input(Input::Own { part }));
                let parts = parts.collect();
                Value { kind, parts }
            }
            "time" => Value::number(self.input(Input::Time)),
            "seed" => Value::number(self.input(Input::Seed)),
            "index" | "count" if self.words.repeats == Repeats::Once => {
                let text = format!("“{name}” is known only where copies differ: Copies, Each copy");
                return Err(Mistake::new(at.clone(), text));
            }
            "index" => Value::number(self.input(Input::Index)),
            "count" => Value::number(self.input(Input::Count)),
            "pi" => Value::number(self.draft.number(std::f32::consts::PI)),
            "true" => Value::flag(self.draft.number(1.0)),
            "false" => Value::flag(self.draft.number(0.0)),
            _ => return Err(self.unknown_name(name, at)),
        })
    }

    fn unknown_name(&self, name: &str, at: &Range<usize>) -> Mistake {
        if let Some(function) = FUNCTIONS.iter().find(|it| it.name == name) {
            let text = format!("Write it with brackets: {}", function.usage);
            return Mistake::new(at.clone(), text);
        }
        let own = self.names.iter().map(|(name, _)| name.as_str());
        let references = self.words.references.iter().map(|it| it.name);
        let ready = ["value", "time", "seed", "pi", "true", "false"];
        let numbered = ["index", "count"].into_iter();
        let numbered = numbered.filter(|_| self.words.repeats == Repeats::PerCopy);
        let known = own.chain(references).chain(ready).chain(numbered);
        let advice = similar(name, known);
        let kind = if advice.is_some() {
            MistakeKind::Other
        } else {
            MistakeKind::UnknownName
        };
        let advice = advice.map_or_else(String::new, |word| format!(". Did you mean “{word}”?"));
        Mistake {
            kind,
            ..Mistake::new(at.clone(), format!("Nothing is called “{name}”{advice}"))
        }
    }

    fn numbers(&mut self, expr: &Expr) -> Result<Value, Mistake> {
        let value = self.value(expr)?;
        if value.kind == Kind::Flag {
            let text = "This is yes or no, but a number is needed. Use “if”";
            return Err(Mistake::new(expr.at.clone(), text));
        }
        Ok(value)
    }

    fn single(&mut self, expr: &Expr) -> Result<Id, Mistake> {
        let value = self.numbers(expr)?;
        match value.parts.as_slice() {
            [one] => Ok(*one),
            _ => {
                let text = format!(
                    "One number is needed, but here are {}. Take a part: .x or .y",
                    value.kind.about()
                );
                Err(Mistake::new(expr.at.clone(), text))
            }
        }
    }

    fn flag(&mut self, expr: &Expr) -> Result<Id, Mistake> {
        let value = self.value(expr)?;
        if let (Kind::Flag, [flag]) = (value.kind, value.parts.as_slice()) {
            return Ok(*flag);
        }
        let text = "Yes or no is needed here: a comparison such as time > 1";
        Err(Mistake::new(expr.at.clone(), text))
    }

    fn each(&mut self, value: Value, act: impl Fn(&mut Draft, Id) -> Id) -> Value {
        let parts = value.parts.iter();
        let parts = parts.map(|part| act(&mut self.draft, *part)).collect();
        Value {
            kind: value.kind,
            parts,
        }
    }

    /// Действие над двумя значениями по частям. Одно число действует на каждую часть другого.
    fn pairs(
        &mut self,
        one: &Value,
        other: &Value,
        at: &Range<usize>,
        act: impl Fn(&mut Draft, Id, Id) -> Id,
    ) -> Result<Value, Mistake> {
        let (kind, count) = match (one.parts.len(), other.parts.len()) {
            (first, second) if first == second => (one.kind, first),
            (count, 1) => (one.kind, count),
            (1, count) => (other.kind, count),
            _ => {
                let text = format!(
                    "{} and {} do not go together",
                    one.kind.about(),
                    other.kind.about()
                );
                return Err(Mistake::new(at.clone(), text));
            }
        };
        let ones = one.parts.iter().cycle();
        let pairs = ones.zip(other.parts.iter().cycle()).take(count);
        let parts = pairs.map(|(one, other)| act(&mut self.draft, *one, *other));
        let parts = parts.collect();
        Ok(Value { kind, parts })
    }

    fn binary(
        &mut self,
        sign: Binary,
        one: &Expr,
        other: &Expr,
        at: &Range<usize>,
    ) -> Result<Value, Mistake> {
        let act: fn(&mut Draft, Id, Id) -> Id = match sign {
            Binary::Add => |draft, one, other| draft.put(Op::Add(one, other)),
            Binary::Subtract => |draft, one, other| draft.put(Op::Subtract(one, other)),
            Binary::Multiply => |draft, one, other| draft.put(Op::Multiply(one, other)),
            Binary::Divide => |draft, one, other| draft.put(Op::Divide(one, other)),
            Binary::Remainder => Draft::remainder,
            Binary::Or | Binary::And => {
                let (one, other) = (self.flag(one)?, self.flag(other)?);
                let known = self
                    .draft
                    .number(if sign == Binary::Or { 1.0 } else { 0.0 });
                let op = if sign == Binary::Or {
                    Op::Select(one, known, other)
                } else {
                    Op::Select(one, other, known)
                };
                return Ok(Value::flag(self.draft.put(op)));
            }
            _ => return self.comparison(sign, one, other),
        };
        let (one, other) = (self.numbers(one)?, self.numbers(other)?);
        self.pairs(&one, &other, at, act)
    }

    fn comparison(&mut self, sign: Binary, one: &Expr, other: &Expr) -> Result<Value, Mistake> {
        let (one, other) = (self.single(one)?, self.single(other)?);
        let draft = &mut self.draft;
        let answer = match sign {
            Binary::Less => draft.put(Op::Less(one, other)),
            Binary::More => draft.put(Op::Less(other, one)),
            // «Не числа» не бывает, поэтому «не больше» — это в точности «не (больше)».
            Binary::NotMore => {
                let is_more = draft.put(Op::Less(other, one));
                draft.not(is_more)
            }
            Binary::NotLess => {
                let is_less = draft.put(Op::Less(one, other));
                draft.not(is_less)
            }
            Binary::Different => {
                let is_same = draft.put(Op::Equal(one, other));
                draft.not(is_same)
            }
            _ => draft.put(Op::Equal(one, other)),
        };
        Ok(Value::flag(answer))
    }

    fn part(&mut self, of: &Expr, name: &str, at: &Range<usize>) -> Result<Value, Mistake> {
        let value = self.numbers(of)?;
        let place = ["x", "y", "z", "w"].iter().position(|part| *part == name);
        let place = place.or_else(|| ["r", "g", "b", "a"].iter().position(|part| *part == name));
        let part = place.filter(|_| value.parts.len() > 1);
        let part = part.and_then(|place| value.parts.get(place));
        let part = part.ok_or_else(|| {
            let text = format!("{} have no part “{name}”", value.kind.about());
            Mistake::new(at.clone(), capital(&text))
        })?;
        Ok(Value::number(*part))
    }

    fn moment(&mut self, of: &Expr, moment: &Expr) -> Result<Value, Mistake> {
        let refusal = || {
            let text = "Only a linked knob can be read at another moment";
            Mistake::new(of.at.clone(), text)
        };
        let ExprKind::Name(name) = &of.kind else {
            return Err(refusal());
        };
        let is_own = self.names.iter().any(|(known, _)| known == name);
        let mut references = self.words.references.iter();
        let number = references.position(|it| it.name == name);
        let number = number.filter(|_| !is_own).ok_or_else(refusal)?;
        let kind = self.words.references[number].kind;
        let moment = self.single(moment)?;
        let parts = (0..kind.parts()).map(|part| {
            self.draft.put(Op::Read {
                reference: number as u16,
                part: part as u8,
                moment,
            })
        });
        let parts = parts.collect();
        Ok(Value { kind, parts })
    }

    fn call(&mut self, name: &str, given: &[Expr], at: &Range<usize>) -> Result<Value, Mistake> {
        let Some(function) = FUNCTIONS.iter().find(|it| it.name == name) else {
            let advice = similar(name, FUNCTIONS.iter().map(|it| it.name));
            let advice = advice.map_or_else(String::new, |it| format!(". Did you mean “{it}”?"));
            let text = format!("There is no function “{name}”{advice}");
            return Err(Mistake::new(at.clone(), text));
        };
        let wrong_count = || {
            let text = format!("Write it like this: {}", function.usage);
            Mistake::new(at.clone(), text)
        };
        match (name, given) {
            ("vec2" | "vec3" | "vec4", parts) => {
                let count = usize::from(name.as_bytes()[3] - b'0');
                if parts.len() != count {
                    return Err(wrong_count());
                }
                let parts: Result<Vec<Id>, Mistake> =
                    parts.iter().map(|part| self.single(part)).collect();
                Ok(Value {
                    kind: Kind::Vector(count as u8),
                    parts: parts?,
                })
            }
            ("length", [value]) => {
                let value = self.numbers(value)?;
                Ok(Value::number(self.draft.length(&value.parts)))
            }
            ("rand" | "noise", [place]) => {
                let place = self.single(place)?;
                let seed = self.draft.number(0.0);
                Ok(Value::number(if name == "rand" {
                    self.draft.put(Op::Rand(place, seed))
                } else {
                    self.draft.noise(place, seed)
                }))
            }
            ("shake", [times, size]) => self.shake(times, size),
            ("atan2", [up, across]) => {
                let (up, across) = (self.single(up)?, self.single(across)?);
                Ok(Value::number(self.draft.put(Op::Atan2(up, across))))
            }
            (_, [one]) => {
                let act = one_by_one(name).ok_or_else(wrong_count)?;
                let value = self.numbers(one)?;
                Ok(self.each(value, act))
            }
            ("min" | "max" | "pow", [one, other]) => {
                let (one, other) = (self.numbers(one)?, self.numbers(other)?);
                self.pairs(&one, &other, at, |draft, one, other| match name {
                    "min" => draft.min(one, other),
                    "max" => draft.max(one, other),
                    _ => draft.power(one, other),
                })
            }
            ("clamp", [value, low, high]) => {
                let value = self.numbers(value)?;
                let (low, high) = (self.numbers(low)?, self.numbers(high)?);
                let raised = self.pairs(&value, &low, at, Draft::max)?;
                self.pairs(&raised, &high, at, Draft::min)
            }
            ("mix", [one, other, share]) => {
                let (one, other) = (self.numbers(one)?, self.numbers(other)?);
                let share = self.single(share)?;
                self.pairs(&one, &other, at, |draft, one, other| {
                    draft.mix(one, other, share)
                })
            }
            ("smoothstep", [from, to, value]) => {
                let (from, to) = (self.single(from)?, self.single(to)?);
                let value = self.single(value)?;
                Ok(Value::number(self.draft.smoothstep(from, to, value)))
            }
            _ => Err(wrong_count()),
        }
    }

    /// Дрожание столько же частей, сколько у самой ручки: у места по ширине и по высоте оно разное.
    fn shake(&mut self, times: &Expr, size: &Expr) -> Result<Value, Mistake> {
        /// Чем отличаются зёрна частей: любое число, лишь бы линии не совпали.
        const NEXT_LINE: f32 = 17.0;
        let (times, size) = (self.single(times)?, self.single(size)?);
        let (time, seed) = (self.input(Input::Time), self.input(Input::Seed));
        let place = self.draft.put(Op::Multiply(time, times));
        let kind = match self.words.own {
            Kind::Flag => Kind::Number,
            kind => kind,
        };
        let draft = &mut self.draft;
        let parts = (0..kind.parts()).map(|part| {
            let line = draft.number(part as f32 * NEXT_LINE);
            let seed = draft.put(Op::Add(seed, line));
            let height = draft.noise(place, seed);
            draft.put(Op::Multiply(height, size))
        });
        let parts = parts.collect();
        Ok(Value { kind, parts })
    }
}

/// Функции одного числа: у вектора они действуют на каждую часть.
fn one_by_one(name: &str) -> Option<fn(&mut Draft, Id) -> Id> {
    Some(match name {
        "abs" => |draft, value| draft.put(Op::Abs(value)),
        "floor" => |draft, value| draft.put(Op::Floor(value)),
        "sqrt" => |draft, value| draft.put(Op::Sqrt(value)),
        "sin" => |draft, value| draft.put(Op::Sin(value)),
        "exp" => |draft, value| draft.put(Op::Exp(value)),
        "ln" => |draft, value| draft.put(Op::Ln(value)),
        "tan" => |draft, value| {
            let (up, across) = (draft.put(Op::Sin(value)), draft.cos(value));
            draft.put(Op::Divide(up, across))
        },
        "degrees" => |draft, value| draft.times(value, 180.0 / std::f32::consts::PI),
        "radians" => |draft, value| draft.times(value, std::f32::consts::PI / 180.0),
        "cos" => Draft::cos,
        "round" => Draft::round,
        "ceil" => Draft::ceil,
        "fract" => Draft::fract,
        "sign" => Draft::sign,
        _ => return None,
    })
}

fn capital(text: &str) -> String {
    let mut letters = text.chars();
    let first = letters.next().map(|letter| letter.to_uppercase());
    first.into_iter().flatten().chain(letters).collect()
}
