//! Как память инструмента выглядит в его шейдере: буферы, их размеры и функции, которыми из них читают.
//!
//! Память `smoke` автор видит как список `smoke[i]`. У сетки есть `smoke_size`, `smoke_place(cell)`, `smoke_at(cell)` и
//! `smoke_look(uv)`, у списка — `smoke_count`. Если память хранит прежнюю копию, та зовётся `smoke_before`.
use super::super::fusion::SourceText;
use effect_catalog::{Machine, Memory, MemoryShape};
use std::fmt::Write as _;

/// Строки таблицы, в которых лежат момент расчёта и размеры памяти.
pub(in crate::render) const NOW_ROWS: u32 = 7;
/// С какой из них идут размеры: по два в строке.
const SIZES_FROM: u32 = 3;

/// Имя момента и его чтение. `rows` — где лежат строки, например `program.tables`.
pub(in crate::render) fn moment(rows: &str) -> String {
    format!(
        "struct Now {{
    number: u32,
    turn: u32,
    seconds: f32,
    dt: f32,
    part: f32,
    aspect: f32,
    wind: vec2f,
    gravity: vec2f,
}}
fn moment_at(line: u32, turn: u32) -> Now {{
    let clock = {rows}[line];
    let air = {rows}[line + 1u];
    let count = {rows}[line + 2u];
    return Now(u32(count.x), turn, clock.x, clock.y, clock.z, clock.w, air.xy, air.zw);
}}
"
    )
}

/// Одна занятая память: номер и какая из копий.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::render) struct Slot {
    pub(in crate::render) memory: usize,
    pub(in crate::render) copy: MemoryCopy,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::render) enum MemoryCopy {
    Current,
    Before,
}

/// Что шейдеру можно с памятью делать.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::render) enum Access {
    /// Шаг расчёта пишет.
    Steps,
    /// Рисование только читает.
    Draws,
}

/// Память, о которой файл вспоминает.
pub(in crate::render) struct Remembered {
    pub(in crate::render) slots: Vec<Slot>,
    /// Имена, которым нужна та же приставка, что и своим именам файла.
    pub(in crate::render) names: Vec<String>,
    /// Объявления буферов и функций.
    pub(in crate::render) text: String,
    /// Команды, которые узнают размеры: стоят в начале главной функции.
    pub(in crate::render) sizes: String,
}

impl MemoryCopy {
    fn name(self, memory: &Memory) -> String {
        match self {
            Self::Current => memory.field(),
            Self::Before => format!("{}_before", memory.field()),
        }
    }
}

const HELPERS: [&str; 3] = ["", "_at", "_look"];

impl Remembered {
    /// Память из описания, которую упоминает `source`. Буферы получают номера с `first`, имена — приставку `prefix`, а
    /// размеры лежат в `rows`, начиная со строки `line`.
    pub(in crate::render) fn new(
        machine: &Machine,
        source: &SourceText<'_>,
        (prefix, first): (&str, usize),
        (rows, line): (&str, &str),
        access: Access,
    ) -> Self {
        let mut own = Self {
            slots: Vec::new(),
            names: Vec::new(),
            text: String::new(),
            sizes: String::new(),
        };
        for (number, memory) in machine.memories().iter().enumerate() {
            own.size(memory, number, prefix, (rows, line));
            let copies = [
                Some(MemoryCopy::Current),
                memory.turns().then_some(MemoryCopy::Before),
            ];
            for copy in copies.into_iter().flatten() {
                let name = copy.name(memory);
                let names = HELPERS.map(|helper| format!("{name}{helper}"));
                let is_used = names.iter().any(|name| source.mentions(name));
                own.names.extend(names);
                if is_used {
                    let binding = first + own.slots.len();
                    own.buffer(memory, (&name, prefix, binding), source, access);
                    own.slots.push(Slot {
                        memory: number,
                        copy,
                    });
                }
            }
        }
        own
    }

    /// Размер известен и той памяти, которую файл не трогает: по ней бывает идёт сам шаг.
    fn size(&mut self, memory: &Memory, number: usize, prefix: &str, (rows, line): (&str, &str)) {
        let name = memory.field();
        let row = SIZES_FROM + number as u32 / 2;
        let sides = if number.is_multiple_of(2) { "xy" } else { "zw" };
        // Запись в строку не бывает неудачной.
        let _ = match memory.shape() {
            MemoryShape::List(_) => {
                self.names.push(format!("{name}_count"));
                let first = &sides[..1];
                let _ = writeln!(self.text, "var<private> {prefix}{name}_count: u32;");
                write!(
                    self.sizes,
                    "{prefix}{name}_count = u32({rows}[{line} + {row}u].{first}); "
                )
            }
            MemoryShape::Grid(_) => {
                self.names.push(format!("{name}_size"));
                self.names.push(format!("{name}_place"));
                let _ = writeln!(
                    self.text,
                    "var<private> {prefix}{name}_size: vec2u;
fn {prefix}{name}_place(cell: vec2u) -> u32 {{ return cell.y * {prefix}{name}_size.x + cell.x; }}"
                );
                write!(
                    self.sizes,
                    "{prefix}{name}_size = vec2u({rows}[{line} + {row}u].{sides}); "
                )
            }
        };
    }

    fn buffer(
        &mut self,
        memory: &Memory,
        (name, prefix, binding): (&str, &str, usize),
        source: &SourceText<'_>,
        access: Access,
    ) {
        let item = item_type(memory.item(), source, prefix, access);
        let mode = match access {
            Access::Steps => "read_write",
            Access::Draws => "read",
        };
        let _ = writeln!(
            self.text,
            "@group(0) @binding({binding}) var<storage, {mode}> {prefix}{name}: array<{item}>;"
        );
        let is_grid = matches!(memory.shape(), MemoryShape::Grid(_));
        // Общее число читают особой командой, и готовая функция здесь не поможет.
        if !is_grid || item.starts_with("atomic") {
            return;
        }
        let (own, size) = (
            format!("{prefix}{name}"),
            format!("{prefix}{}_size", memory.field()),
        );
        let _ = writeln!(
            self.text,
            "fn {own}_at(cell: vec2i) -> {item} {{
    let inside = vec2u(clamp(cell, vec2i(0), vec2i({size}) - 1));
    return {own}[inside.y * {size}.x + inside.x];
}}"
        );
        // Смешивать можно только числа.
        if matches!(item.as_str(), "f32" | "vec2f" | "vec3f" | "vec4f") {
            let _ = writeln!(
                self.text,
                "fn {own}_look(uv: vec2f) -> {item} {{
    let place = uv * vec2f({size}) - 0.5;
    let cell = vec2i(floor(place));
    let part = place - floor(place);
    let above = mix({own}_at(cell), {own}_at(cell + vec2i(1, 0)), part.x);
    let below = mix({own}_at(cell + vec2i(0, 1)), {own}_at(cell + vec2i(1, 1)), part.x);
    return mix(above, below, part.y);
}}"
            );
        }
    }
}

/// Тип места памяти: у своих структур файла появляется приставка, а при чтении общее число становится обычным.
fn item_type(item: &str, source: &SourceText<'_>, prefix: &str, access: Access) -> String {
    let plain = item
        .strip_prefix("atomic<")
        .and_then(|inner| inner.strip_suffix('>'))
        .filter(|_| access == Access::Draws)
        .unwrap_or(item);
    if source.has(plain) {
        format!("{prefix}{plain}")
    } else {
        plain.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Память и её соседи не путаются, а имена, похожие на чужие, остаются своими.
    #[test]
    fn only_what_the_file_mentions_is_bound() {
        let effect = super::super::tests::effect(
            "[[memory]]\nid = \"smoke\"\nof = \"f32\"\nrows = 64\nturns = true\n\
             [[memory]]\nid = \"dots\"\nof = \"Dot\"\ncount = 10\n\
             [[memory]]\nid = \"hits\"\nof = \"atomic<u32>\"\ncount = 10\n\
             [[step]]\nshader = \"step.wgsl\"\nover = \"smoke\"\nturn = [\"smoke\"]\n",
            &[(
                "step.wgsl",
                "struct Dot { x: f32 } fn advance(cell: vec2u, now: Now) { smoke[0] = smoke_before_look(vec2f()); }",
            )],
        );
        let machine = effect.machine().unwrap();
        let slots = |text: &str, access| {
            let source = SourceText::parse(text).unwrap();
            let own = Remembered::new(machine, &source, ("a_", 1), ("rows", "0u"), access);
            (own.slots, own.text, own.names)
        };
        let step = machine.steps()[0].shader().text().to_owned();
        let (used, text, names) = slots(&step, Access::Steps);
        assert_eq!(used.len(), 2, "две копии дыма");
        assert_eq!(used[1].copy, MemoryCopy::Before);
        assert!(text.contains("@binding(2) var<storage, read_write> a_smoke_before: array<f32>"));
        assert!(names.contains(&"dots_count".to_owned()));
        let draws = "struct Dot { x: f32 } fn corner() { dots[0].x; hits[1]; }";
        let (used, text, _) = slots(draws, Access::Draws);
        assert_eq!(
            used.iter().map(|slot| slot.memory).collect::<Vec<_>>(),
            [1, 2]
        );
        assert!(text.contains("var<storage, read> a_dots: array<a_Dot>"));
        assert!(
            text.contains("a_hits: array<u32>"),
            "рисованию обычное число"
        );
    }
}
