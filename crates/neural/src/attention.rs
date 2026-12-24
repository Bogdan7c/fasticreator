//! Внимание, где спрашивают одни места, а отвечают другие: точки кадра смотрят в память, метки
//! предмета — на кадр. Внимание внутри одного прогона звука — в [`crate::transformer`].
use crate::{
    error::Result,
    layers::number,
    network::{Binding, Element, NetworkBuilder, Operation, TensorId},
    transformer::Attention,
};
use std::ops::Range;

/// Больше чисел в голове не помещается в общую память группы, которую обещает Vulkan.
const MAX_HEAD: u32 = 256;
/// Сколько ближних мест может видеть одно место.
const MAX_NEAR: u32 = 64;

/// Кто спрашивает и что ему видно.
pub(crate) struct Gaze {
    /// Чисел в одной голове.
    pub(crate) head: u32,
    /// Какие места спрашивают.
    pub(crate) asking: Range<u32>,
    /// Сколько первых мест отвечает.
    pub(crate) answering: u32,
    /// Закрытые места не видны никому. `None` — открыты все.
    pub(crate) open: Option<Openness>,
}

/// Как внимание узнаёт, далеко ли места друг от друга.
#[derive(Clone, Copy)]
pub(crate) struct Turning<'a> {
    /// Выражение WGSL `vec3u(a, b, поворачивать ли)` от номера места `place`: первая половина чисел
    /// поворачивается по `a`, вторая — по `b`.
    pub(crate) seat: &'a str,
    /// Во сколько раз самый медленный поворот отстаёт от самого быстрого. У каждой сети своё.
    pub(crate) slowest: f32,
    /// Номера мест меньше этого.
    pub(crate) side: u32,
}

/// Какие места открыты.
pub(crate) struct Openness {
    /// Числа, от которых это зависит; в шейдере они видны как `state`.
    pub(crate) state: TensorId,
    /// Условие WGSL от номера места `key`.
    pub(crate) rule: String,
}

impl NetworkBuilder<'_> {
    /// Каждое спрашивающее место смотрит на все открытые. Ответ ложится в `answer` на то же
    /// место, поэтому разные места одной таблицы могут спрашивать по-разному.
    pub(crate) fn attend(
        &mut self,
        label: &str,
        parts: Attention,
        gaze: &Gaze,
        answer: TensorId,
    ) -> Result<()> {
        /// Запросы одной группы: на них один раз читаются все ключи.
        const QUERIES: u32 = 8;
        let heads = self.check_gaze(label, parts, gaze, answer)?;
        let mut bindings = vec![
            Binding::reads("queries", Element::Float4, parts.queries),
            Binding::reads("keys", Element::Float4, parts.keys),
            Binding::reads("values", Element::Float4, parts.values),
        ];
        let rule = gaze.open.as_ref().map_or("true", |open| {
            bindings.push(Binding::reads("state", Element::Float, open.state));
            &open.rule
        });
        bindings.push(Binding::writes("result", answer));
        let asking = gaze.asking.len() as u32;
        self.operation(Operation {
            label: label.to_owned(),
            body: include_str!("shaders/attend.wgsl"),
            constants: vec![
                ("HEADS", number(heads)),
                ("HEAD", number(gaze.head)),
                ("FIRST", number(gaze.asking.start)),
                ("ASKING", number(asking)),
                ("KEYS", number(gaze.answering)),
                ("SCALE", scale(gaze.head)),
            ],
            helpers: format!("fn is_open(key: u32) -> bool {{ return {rule}; }}\n"),
            bindings,
            groups: asking.div_ceil(QUERIES) * heads,
        });
        Ok(())
    }

    /// Каждое место смотрит только на несколько ближних. `place` — выражение WGSL: какое место
    /// стоит под номером `number` у спрашивающего `query`, считая от первого спрашивающего.
    pub(crate) fn attend_near(
        &mut self,
        label: &str,
        parts: Attention,
        gaze: &Gaze,
        (near, place): (u32, &str),
        answer: TensorId,
    ) -> Result<()> {
        let heads = self.check_gaze(label, parts, gaze, answer)?;
        if heads != 1 || near > MAX_NEAR || gaze.open.is_some() {
            return Err(self.error(format!("{label}: ближних мест {near}, голов {heads}")));
        }
        self.operation(Operation {
            label: label.to_owned(),
            body: include_str!("shaders/attend_near.wgsl"),
            constants: vec![
                ("HEAD", number(gaze.head)),
                ("FIRST", number(gaze.asking.start)),
                ("NEAR", number(near)),
                ("SCALE", scale(gaze.head)),
            ],
            helpers: format!(
                "fn near_place(query: u32, number: u32) -> u32 {{ return {place}; }}\n"
            ),
            bindings: vec![
                Binding::reads("queries", Element::Float4, parts.queries),
                Binding::reads("keys", Element::Float4, parts.keys),
                Binding::reads("values", Element::Float4, parts.values),
                Binding::writes("result", answer),
            ],
            groups: gaze.asking.len() as u32,
        });
        Ok(())
    }

    /// Поворачивает пары чисел на угол, который зависит от места: так внимание узнаёт, далеко ли
    /// точки друг от друга.
    pub(crate) fn turn(
        &mut self,
        label: &str,
        input: TensorId,
        turning: Turning<'_>,
    ) -> Result<TensorId> {
        let shape = self.shape(input);
        if !shape.channels.is_multiple_of(8) {
            return Err(self.error(format!("{label}: каналов {}", shape.channels)));
        }
        let turns = self.table(&turns(turning, shape.channels));
        let output = self.tensor(shape);
        let count = shape.width() / 4;
        self.operation(Operation {
            label: label.to_owned(),
            body: include_str!("shaders/turn.wgsl"),
            constants: vec![
                ("LANES", number(shape.channels / 4)),
                ("COUNT", number(count)),
            ],
            helpers: format!(
                "fn seat(place: u32) -> vec3u {{ return {}; }}\n",
                turning.seat
            ),
            bindings: vec![
                Binding::reads("source", Element::Float4, input),
                Binding::constant("turns", Element::Float2, turns),
                Binding::writes("result", output),
            ],
            groups: count.div_ceil(64),
        });
        Ok(output)
    }

    /// Проверяет размеры и отвечает, сколько голов.
    fn check_gaze(
        &self,
        label: &str,
        parts: Attention,
        gaze: &Gaze,
        answer: TensorId,
    ) -> Result<u32> {
        let [queries, keys, values] =
            [parts.queries, parts.keys, parts.values].map(|part| self.shape(part));
        let width = queries.channels;
        let fits = self.steps() == 1
            && keys == values
            && keys.channels == width
            && self.shape(answer) == queries
            && gaze.asking.end <= queries.places
            && (1..=keys.places).contains(&gaze.answering)
            && !gaze.asking.is_empty()
            && gaze.head.is_multiple_of(4)
            && (4..=MAX_HEAD).contains(&gaze.head)
            && width.is_multiple_of(gaze.head);
        if !fits {
            return Err(self.error(format!(
                "{label}: спрашивают {queries:?}, отвечают {keys:?} и {values:?}, голова {}",
                gaze.head
            )));
        }
        Ok(width / gaze.head)
    }
}

/// Произведения делятся на корень из ширины головы: иначе мягкий максимум вырождается.
fn scale(head: u32) -> String {
    format!("{:?}", 1.0 / (head as f32).sqrt())
}

/// Косинус и синус поворота: на каждое место стороны по углу на пару чисел. Первая половина пар
/// поворачивается по одной оси, вторая по другой, углы у половин общие.
fn turns(turning: Turning<'_>, width: u32) -> Vec<[f32; 2]> {
    let Turning { side, slowest, .. } = turning;
    let pairs = width / 4;
    (0..side * pairs)
        .map(|index| {
            let (place, pair) = (index / pairs, index % pairs);
            let speed = slowest.powf(-((4 * pair) as f32) / width as f32);
            let (sin, cos) = (place as f32 * speed).sin_cos();
            [cos, sin]
        })
        .collect()
}
