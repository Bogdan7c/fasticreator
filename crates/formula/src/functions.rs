//! Функции языка: как пишутся, что делают и из каких операций состоят.
use crate::graph::{Draft, Id, Op};

/// Слова о функции для подсказки в окне.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FunctionHelp {
    pub name: &'static str,
    /// Как её пишут.
    pub usage: &'static str,
    pub about: &'static str,
}

const fn help(name: &'static str, usage: &'static str, about: &'static str) -> FunctionHelp {
    FunctionHelp { name, usage, about }
}

/// Все функции, от самых нужных.
pub const FUNCTIONS: [FunctionHelp; 28] = [
    help(
        "shake",
        "shake(times, size)",
        "Smooth random shaking: how many times a second and how far",
    ),
    help("clamp", "clamp(x, low, high)", "Keeps x between two limits"),
    help(
        "mix",
        "mix(a, b, share)",
        "From a to b: 0 gives a, 1 gives b",
    ),
    help(
        "smoothstep",
        "smoothstep(from, to, x)",
        "0 before “from”, 1 after “to”, smooth in between",
    ),
    help("min", "min(a, b)", "The smaller one"),
    help("max", "max(a, b)", "The larger one"),
    help("abs", "abs(x)", "Without the minus"),
    help("round", "round(x)", "The nearest whole number"),
    help("floor", "floor(x)", "Whole number below"),
    help("ceil", "ceil(x)", "Whole number above"),
    help("fract", "fract(x)", "What is after the dot"),
    help("sign", "sign(x)", "-1, 0 or 1"),
    help(
        "sin",
        "sin(angle)",
        "Wave from -1 to 1, the angle is in radians",
    ),
    help("cos", "cos(angle)", "The same wave, a quarter earlier"),
    help("tan", "tan(angle)", "sin divided by cos"),
    help("atan2", "atan2(y, x)", "Direction to a point, in radians"),
    help("degrees", "degrees(radians)", "Radians to degrees"),
    help("radians", "radians(degrees)", "Degrees to radians"),
    help("sqrt", "sqrt(x)", "Square root"),
    help("pow", "pow(x, power)", "x to a power"),
    help("exp", "exp(x)", "Fast growth; exp(-x) fades out"),
    help("ln", "ln(x)", "Natural logarithm"),
    help(
        "rand",
        "rand(n)",
        "Random number from 0 to 1, always the same for the same n",
    ),
    help("noise", "noise(x)", "Smooth random line from -1 to 1"),
    help("length", "length(vec2(x, y))", "Distance from the middle"),
    help("vec2", "vec2(x, y)", "Two numbers together: a position"),
    help("vec3", "vec3(x, y, z)", "Three numbers together"),
    help("vec4", "vec4(r, g, b, a)", "Four numbers together: a color"),
];

/// Степени до этой раскладываются на умножения: так они точны и годятся для отрицательных чисел.
const MOST_MULTIPLIED: f32 = 16.0;

/// Действия, которые сами состоят из операций.
impl Draft {
    pub(crate) fn not(&mut self, flag: Id) -> Id {
        let one = self.number(1.0);
        self.put(Op::Subtract(one, flag))
    }

    pub(crate) fn min(&mut self, one: Id, other: Id) -> Id {
        let is_first = self.put(Op::Less(one, other));
        self.put(Op::Select(is_first, one, other))
    }

    pub(crate) fn max(&mut self, one: Id, other: Id) -> Id {
        let is_first = self.put(Op::Less(other, one));
        self.put(Op::Select(is_first, one, other))
    }

    pub(crate) fn clamp(&mut self, value: Id, low: Id, high: Id) -> Id {
        let raised = self.max(value, low);
        self.min(raised, high)
    }

    pub(crate) fn mix(&mut self, one: Id, other: Id, share: Id) -> Id {
        let way = self.put(Op::Subtract(other, one));
        let part = self.put(Op::Multiply(way, share));
        self.put(Op::Add(one, part))
    }

    /// Плавный ход от нуля к единице.
    fn eased(&mut self, share: Id) -> Id {
        let (two, three) = (self.number(2.0), self.number(3.0));
        let double = self.put(Op::Multiply(two, share));
        let rest = self.put(Op::Subtract(three, double));
        let square = self.put(Op::Multiply(share, share));
        self.put(Op::Multiply(square, rest))
    }

    pub(crate) fn smoothstep(&mut self, from: Id, to: Id, value: Id) -> Id {
        let passed = self.put(Op::Subtract(value, from));
        let whole = self.put(Op::Subtract(to, from));
        let share = self.put(Op::Divide(passed, whole));
        let (zero, one) = (self.number(0.0), self.number(1.0));
        let share = self.clamp(share, zero, one);
        self.eased(share)
    }

    pub(crate) fn cos(&mut self, angle: Id) -> Id {
        let quarter = self.number(std::f32::consts::FRAC_PI_2);
        let earlier = self.put(Op::Add(angle, quarter));
        self.put(Op::Sin(earlier))
    }

    pub(crate) fn times(&mut self, value: Id, factor: f32) -> Id {
        let factor = self.number(factor);
        self.put(Op::Multiply(value, factor))
    }

    pub(crate) fn round(&mut self, value: Id) -> Id {
        let half = self.number(0.5);
        let raised = self.put(Op::Add(value, half));
        self.put(Op::Floor(raised))
    }

    pub(crate) fn ceil(&mut self, value: Id) -> Id {
        let below = self.put(Op::Negate(value));
        let below = self.put(Op::Floor(below));
        self.put(Op::Negate(below))
    }

    pub(crate) fn fract(&mut self, value: Id) -> Id {
        let whole = self.put(Op::Floor(value));
        self.put(Op::Subtract(value, whole))
    }

    pub(crate) fn sign(&mut self, value: Id) -> Id {
        let zero = self.number(0.0);
        let is_above = self.put(Op::Less(zero, value));
        let is_below = self.put(Op::Less(value, zero));
        self.put(Op::Subtract(is_above, is_below))
    }

    /// Остаток всегда не меньше нуля, поэтому повтор не ломается до начала клипа.
    pub(crate) fn remainder(&mut self, value: Id, step: Id) -> Id {
        let count = self.put(Op::Divide(value, step));
        let count = self.put(Op::Floor(count));
        let passed = self.put(Op::Multiply(count, step));
        self.put(Op::Subtract(value, passed))
    }

    pub(crate) fn power(&mut self, value: Id, power: Id) -> Id {
        let known = self.constant(power);
        let whole = known.filter(|it| it.fract() == 0.0 && it.abs() <= MOST_MULTIPLIED);
        let Some(whole) = whole else {
            // Дробная степень отрицательного числа смысла не имеет: `Ln` отвечает нулём, но ответ должен быть
            // нулём, а не единицей.
            let logarithm = self.put(Op::Ln(value));
            let grown = self.put(Op::Multiply(logarithm, power));
            let answer = self.put(Op::Exp(grown));
            let zero = self.number(0.0);
            let is_positive = self.put(Op::Less(zero, value));
            return self.put(Op::Select(is_positive, answer, zero));
        };
        let mut answer = self.number(1.0);
        for _ in 0..whole.abs() as u32 {
            answer = self.put(Op::Multiply(answer, value));
        }
        if whole < 0.0 {
            let one = self.number(1.0);
            answer = self.put(Op::Divide(one, answer));
        }
        answer
    }

    /// Плавная случайная линия: между целыми местами случайные высоты соединены без углов.
    pub(crate) fn noise(&mut self, place: Id, seed: Id) -> Id {
        let whole = self.put(Op::Floor(place));
        let share = self.put(Op::Subtract(place, whole));
        let one = self.number(1.0);
        let next = self.put(Op::Add(whole, one));
        let from = self.put(Op::Rand(whole, seed));
        let to = self.put(Op::Rand(next, seed));
        let share = self.eased(share);
        let height = self.mix(from, to, share);
        let double = self.times(height, 2.0);
        self.put(Op::Subtract(double, one))
    }

    pub(crate) fn length(&mut self, parts: &[Id]) -> Id {
        let mut sum = self.number(0.0);
        for part in parts {
            let square = self.put(Op::Multiply(*part, *part));
            sum = self.put(Op::Add(sum, square));
        }
        self.put(Op::Sqrt(sum))
    }
}
