//! Лист букв титра: каждая разная буква один раз, расстоянием до края. По одному листу
//! рисуются все слои оформления, а сдвинуть, повернуть или размыть букву можно без нового листа.
use super::super::passes::{ListRequest, Passes, Shader};
use crate::error::Result;
use gpu::{Format, Graph, Image, Load, Purpose, Size, Texture};
use lettering::{Face, Outlines, Typeset};
use std::collections::HashMap;

/// Одно число на точку; дробной точности хватает и вблизи края, и вдали от него.
const SHEET_FORMAT: Format = Format::R16Float;
/// Расстояние там, где букв нет: заведомо дальше любого оформления.
const FAR: f32 = 10_000.0;
/// Промежуток между ячейками: соседняя буква не попадает в сглаживание.
const GAP: f32 = 2.0;
const MAX_SIDE: f32 = 8192.0;
/// Больше точек на лист не тратим: крупное свечение гладкое и в меньшем размере.
const MAX_AREA: f32 = 16_000_000.0;
/// Мельче лист не делаем: у тонких штрихов не остаётся точек.
const MIN_PIXELS_PER_EM: f32 = 24.0;
const MAX_PIXELS_PER_EM: f32 = 2048.0;

/// Буква на листе.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Cell {
    /// Левый верхний угол и размер в точках листа.
    pub(super) left: f32,
    pub(super) top: f32,
    pub(super) width: f32,
    pub(super) height: f32,
    /// Сдвиг угла ячейки от начала буквы на опорной линии, в точках листа.
    pub(super) offset: [f32; 2],
    pub(super) pixels_per_em: f32,
}

/// Знак в определённом размере.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct CellKey {
    face: Face,
    glyph: u32,
    pixels_per_em: u32,
}

/// Описание листа без видеокарты.
struct Plan {
    size: [f32; 2],
    cells: HashMap<CellKey, Cell>,
    parameters: Vec<[f32; 4]>,
}

pub(super) struct Sheet {
    texture: Texture,
    pub(super) size: [f32; 2],
    /// Ячейка каждого знака набора; `None` — рисовать нечего.
    pub(super) cells: Vec<Option<Cell>>,
}

/// Что нужно листу от титра.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Demand {
    /// Пикселей холста на единицу проекта.
    pub(super) pixels_per_unit: f32,
    /// На сколько единиц проекта оформление отходит от края буквы.
    pub(super) reach: f32,
}

/// Ближайшая сверху ступень: при плавном изменении размера лист служит долго.
fn step_up(value: f32, steps_per_doubling: f32) -> f32 {
    ((value.log2() * steps_per_doubling).ceil() / steps_per_doubling).exp2()
}

impl Demand {
    /// То же требование со ступенями вместо точных чисел: по нему и решают, годен ли лист.
    pub(super) fn stepped(self) -> Self {
        Self {
            pixels_per_unit: step_up(self.pixels_per_unit.max(1e-3), 4.0),
            reach: if self.reach > 0.0 {
                step_up(self.reach, 2.0)
            } else {
                0.0
            },
        }
    }
}

impl Sheet {
    /// Рисует лист для набора; `None` — в тексте нет ни одной видимой буквы.
    pub(super) fn draw(
        passes: &mut Passes,
        graph: &mut Graph,
        outlines: &mut Outlines,
        set: &Typeset,
        demand: Demand,
    ) -> Result<Option<Self>> {
        let mut shrink = 1.0;
        let plan = loop {
            match plan(outlines, set, demand, shrink) {
                Some(plan) => break plan,
                // Не поместился: та же картина, но в меньшем размере.
                None => shrink *= 0.7,
            }
        };
        if plan.cells.is_empty() {
            return Ok(None);
        }
        let size = Size::new(plan.size[0] as u32, plan.size[1] as u32);
        let texture = passes
            .gpu()
            .create_texture(Purpose::Table, size, SHEET_FORMAT)?;
        let target = graph.external(&texture);
        passes.add_list(
            graph,
            ListRequest {
                label: "Glyph sheet",
                shader: Shader::GlyphSheet,
                target,
                load: Load::Clear([FAR; 4]),
                input: None,
                count: plan.cells.len(),
                parameters: bytemuck::cast_slice(&plan.parameters).to_vec(),
            },
        )?;
        let cells = set
            .glyphs
            .iter()
            .map(|glyph| {
                let key = CellKey {
                    face: set.faces[glyph.face].clone(),
                    glyph: glyph.glyph,
                    pixels_per_em: pixels_per_em(glyph.size, demand, shrink) as u32,
                };
                plan.cells.get(&key).copied()
            })
            .collect();
        Ok(Some(Self {
            texture,
            size: plan.size,
            cells,
        }))
    }

    pub(super) fn image(&self, graph: &mut Graph) -> Image {
        graph.external(&self.texture)
    }
}

fn pixels_per_em(size: f32, demand: Demand, shrink: f32) -> f32 {
    let wanted = step_up((size * demand.pixels_per_unit).max(1.0), 4.0);
    (wanted.clamp(MIN_PIXELS_PER_EM, MAX_PIXELS_PER_EM) * shrink)
        .round()
        .max(1.0)
}

struct Draft {
    key: CellKey,
    /// Контур и место ячейки относительно начала буквы, в точках листа.
    contour: std::sync::Arc<lettering::Contour>,
    left: f32,
    top: f32,
    width: f32,
    height: f32,
    reach: f32,
}

/// Раскладывает буквы по листу; `None` — в этом размере они не помещаются.
fn plan(outlines: &mut Outlines, set: &Typeset, demand: Demand, shrink: f32) -> Option<Plan> {
    let mut drafts: Vec<Draft> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for glyph in &set.glyphs {
        let face = &set.faces[glyph.face];
        let scale = pixels_per_em(glyph.size, demand, shrink);
        let key = CellKey {
            face: face.clone(),
            glyph: glyph.glyph,
            pixels_per_em: scale as u32,
        };
        if !seen.insert(key.clone()) {
            continue;
        }
        let contour = outlines.contour(face, glyph.glyph, scale);
        if contour.is_empty() {
            continue;
        }
        // Запас вокруг буквы: оформление, утолщение и точка на сглаживание.
        let reach = (demand.reach / glyph.size.max(1e-3) + face.swell()) * scale + 2.0;
        let left = (contour.left * scale - reach).floor();
        let top = (contour.top * scale - reach).floor();
        drafts.push(Draft {
            key,
            left,
            top,
            width: (contour.right * scale + reach).ceil() - left,
            height: (contour.bottom * scale + reach).ceil() - top,
            contour,
            reach,
        });
    }
    // Полками, от высоких букв к низким: пустого места остаётся немного.
    drafts.sort_by(|a, b| b.height.total_cmp(&a.height));
    let area: f32 = drafts
        .iter()
        .map(|draft| (draft.width + GAP) * (draft.height + GAP))
        .sum();
    let widest = drafts.iter().map(|draft| draft.width).fold(0.0, f32::max);
    let width = (area.sqrt() * 1.1).max(widest + GAP).ceil();
    let mut cells = HashMap::new();
    let mut places = Vec::new();
    let mut segments = Vec::new();
    let (mut x, mut y, mut shelf) = (0.0, 0.0, 0.0f32);
    // Перед отрезками лежат заголовок и по две ячейки чисел на букву.
    let first_segment = 1 + drafts.len() * 2;
    for draft in drafts {
        if x + draft.width > width {
            x = 0.0;
            y += shelf + GAP;
            shelf = 0.0;
        }
        shelf = shelf.max(draft.height);
        places.push([x, y, draft.width, draft.height]);
        places.push([
            (first_segment + segments.len()) as f32,
            draft.contour.segments.len() as f32,
            draft.reach,
            0.0,
        ]);
        let scale = draft.key.pixels_per_em as f32;
        let (dx, dy) = (x - draft.left, y - draft.top);
        segments.extend(draft.contour.segments.iter().map(|[x0, y0, x1, y1]| {
            [
                x0 * scale + dx,
                y0 * scale + dy,
                x1 * scale + dx,
                y1 * scale + dy,
            ]
        }));
        cells.insert(
            draft.key,
            Cell {
                left: x,
                top: y,
                width: draft.width,
                height: draft.height,
                offset: [draft.left, draft.top],
                pixels_per_em: scale,
            },
        );
        x += draft.width + GAP;
    }
    let height = (y + shelf).max(1.0);
    let too_big = width > MAX_SIDE || height > MAX_SIDE || width * height > MAX_AREA;
    // Совсем мелкий лист уже ничего не спасёт: рисуем как есть.
    if too_big && shrink > 0.05 {
        return None;
    }
    let size = [width.clamp(1.0, MAX_SIDE), height.min(MAX_SIDE)];
    let mut parameters = vec![[size[0], size[1], cells.len() as f32, 0.0]];
    parameters.extend(places);
    parameters.extend(segments);
    Some(Plan {
        size,
        cells,
        parameters,
    })
}
