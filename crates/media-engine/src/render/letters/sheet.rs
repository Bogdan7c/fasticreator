//! Лист букв титра: каждая разная буква один раз, расстоянием до края. По одному листу
//! рисуются все слои оформления, а сдвинуть, повернуть или размыть букву можно без нового листа.
use super::super::passes::{ListRequest, Passes, Shader};
use crate::error::Result;
use gpu::{Format, Graph, Image, Load, Purpose, Size, Texture};
use lettering::{Face, Outlines, PlacedGlyph, Typeset};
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
    /// Точек на кегль, пока лист не пришлось уменьшать.
    pixels_per_em: u32,
}

/// Знаки, которые нужны титру, и запас вокруг каждого в точках листа. Буквы разного размера
/// бывают одной ячейкой, поэтому запас берётся по самой требовательной.
#[derive(Default)]
pub(super) struct Needs(HashMap<CellKey, f32>);

impl Needs {
    pub(super) fn of(set: &Typeset, demand: Demand) -> Self {
        let mut needs = HashMap::new();
        for glyph in &set.glyphs {
            let key = cell_key(set, glyph, demand);
            let swell = set.faces[glyph.face].swell();
            let reach = (demand.reach / glyph.size.max(1e-3) + swell) * key.pixels_per_em as f32;
            let most = needs.entry(key).or_insert(0.0f32);
            *most = most.max(reach);
        }
        Self(needs)
    }
}

/// Описание листа без видеокарты.
struct Plan {
    size: [f32; 2],
    cells: HashMap<CellKey, Cell>,
    parameters: Vec<[f32; 4]>,
}

pub(super) struct Sheet {
    texture: Option<Texture>,
    pub(super) size: [f32; 2],
    /// Что есть на листе. У невидимых знаков места нет, но и они сюда записаны.
    cells: HashMap<CellKey, Option<Cell>>,
    /// Запас, с которым лист нарисован.
    reaches: HashMap<CellKey, f32>,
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
            reach: self.reach,
        }
    }
}

impl Sheet {
    /// Рисует лист для знаков `needs`.
    pub(super) fn draw(
        passes: &mut Passes,
        graph: &mut Graph,
        outlines: &mut Outlines,
        needs: &Needs,
    ) -> Result<Self> {
        // Запас растёт ступенями: лист не придётся рисовать заново из-за каждой доли точки.
        let reaches: HashMap<CellKey, f32> = needs
            .0
            .iter()
            .map(|(key, reach)| (key.clone(), step_up(reach.max(1.0), 2.0)))
            .collect();
        let mut shrink = 1.0;
        let plan = loop {
            match plan(outlines, &reaches, shrink) {
                Some(plan) => break plan,
                // Не поместился: та же картина, но в меньшем размере.
                None => shrink *= 0.7,
            }
        };
        let texture = if plan.cells.is_empty() {
            None
        } else {
            Some(draw_plan(passes, graph, &plan)?)
        };
        let cells = reaches
            .keys()
            .map(|key| (key.clone(), plan.cells.get(key).copied()))
            .collect();
        Ok(Self {
            texture,
            size: plan.size,
            cells,
            reaches,
        })
    }

    /// Есть ли на листе всё, что нужно.
    pub(super) fn covers(&self, needs: &Needs) -> bool {
        let mut wanted = needs.0.iter();
        wanted.all(|(key, reach)| self.reaches.get(key).is_some_and(|ready| ready >= reach))
    }

    /// Ячейка каждого знака набора; `None` — рисовать нечего.
    pub(super) fn cells(&self, set: &Typeset, demand: Demand) -> Vec<Option<Cell>> {
        let cell = |glyph| self.cells.get(&cell_key(set, glyph, demand)).copied();
        set.glyphs
            .iter()
            .map(|glyph| cell(glyph).flatten())
            .collect()
    }

    /// Картинка листа; `None` — видимых букв на нём нет.
    pub(super) fn image(&self, graph: &mut Graph) -> Option<Image> {
        self.texture.as_ref().map(|texture| graph.external(texture))
    }
}

fn draw_plan(passes: &mut Passes, graph: &mut Graph, plan: &Plan) -> Result<Texture> {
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
            inputs: Vec::new(),
            count: plan.cells.len(),
            places: Vec::new(),
            parameters: bytemuck::cast_slice(&plan.parameters).to_vec(),
        },
    )?;
    Ok(texture)
}

fn cell_key(set: &Typeset, glyph: &PlacedGlyph, demand: Demand) -> CellKey {
    let wanted = step_up((glyph.size * demand.pixels_per_unit).max(1.0), 4.0);
    CellKey {
        face: set.faces[glyph.face].clone(),
        glyph: glyph.glyph,
        pixels_per_em: wanted.clamp(MIN_PIXELS_PER_EM, MAX_PIXELS_PER_EM).round() as u32,
    }
}

struct Draft {
    key: CellKey,
    /// Точек листа на кегль на самом деле.
    scale: f32,
    /// Контур и место ячейки относительно начала буквы, в точках листа.
    contour: std::sync::Arc<lettering::Contour>,
    left: f32,
    top: f32,
    width: f32,
    height: f32,
    reach: f32,
}

/// Раскладывает буквы по листу; `None` — в этом размере они не помещаются.
fn plan(outlines: &mut Outlines, reaches: &HashMap<CellKey, f32>, shrink: f32) -> Option<Plan> {
    let mut drafts: Vec<Draft> = Vec::new();
    for (key, reach) in reaches {
        let scale = (key.pixels_per_em as f32 * shrink).round().max(1.0);
        let contour = outlines.contour(&key.face, key.glyph, scale);
        if contour.is_empty() {
            continue;
        }
        // Запас вокруг буквы: оформление, утолщение и точка на сглаживание.
        let reach = reach * scale / key.pixels_per_em as f32 + 2.0;
        let left = (contour.left * scale - reach).floor();
        let top = (contour.top * scale - reach).floor();
        drafts.push(Draft {
            key: key.clone(),
            scale,
            left,
            top,
            width: (contour.right * scale + reach).ceil() - left,
            height: (contour.bottom * scale + reach).ceil() - top,
            contour,
            reach,
        });
    }
    // Полками, от высоких букв к низким: пустого места остаётся немного.
    drafts.sort_by(|a, b| {
        let size = b.height.total_cmp(&a.height);
        // Порядок в таблице случайный, а одинаковые титры должны рисоваться одинаково.
        size.then_with(|| b.width.total_cmp(&a.width))
            .then_with(|| a.key.glyph.cmp(&b.key.glyph))
    });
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
        let scale = draft.scale;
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
