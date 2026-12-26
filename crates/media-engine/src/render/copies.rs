//! Картинка клипа, повторённая много раз, ложится на пустой холст одной командой.
//!
//! Готовый холст дальше идёт как обычный слой: режим наложения, общая маска, накидка и смаз о копиях не
//! знают.
use super::{
    FrameRenderer,
    geometry::{Extent, clip_rows, crop_window},
    lead::Leads,
    passes::{COUNTED_TOGETHER, CopiesRequest, Counting, canvas},
    pins::Rubber,
    posture,
};
use crate::{
    error::{EngineError, Result},
    timeline::{
        Arrangement, CopiesLook, CopyFormula, CopyFormulas, CopyLane, CopyLook, CopyOrder,
        CopyZone, FallLook, GuideLead, LEAST_REACH, Pinned, PixelSize, Posture, VisualStyle,
        WAVE_SEED, ZoneOutline, cells_inside,
    },
};
use formula::wgsl::OtherMoments;
use gpu::{Graph, Image};
use std::{num::NonZeroU32, sync::Arc};

/// Столько точек холста видеокарта закрашивает копиями за одну отправку. Это доли её предела: занять её
/// надолго — значит остановить весь экран.
const PIXELS_IN_A_BAND: f64 = 2.0e8;

/// Поля те же, что у `Copies` в `copies.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Parameters {
    onto: [[f32; 4]; 3],
    visible: [f32; 4],
    sides: [f32; 4],
    arranged: [f32; 4],
    course: [f32; 4],
    guide: [f32; 4],
    offsets: [f32; 4],
    each: [f32; 4],
    next: [f32; 4],
    scatter: [f32; 4],
    scatter_offset: [f32; 4],
    stand: [f32; 4],
    stand_box: [f32; 4],
    waves: [f32; 4],
    zones: [f32; 4],
}

/// Картинка клипа, которой осталось занять свои места на холсте.
#[derive(Clone, Copy)]
pub(super) struct Finished<'a> {
    pub(super) picture: Image,
    /// Своя маска; у картинки на булавках она уже внутри неё.
    pub(super) mask: Option<Image>,
    pub(super) rubber: Option<&'a Rubber>,
    pub(super) extent: Extent,
    /// Точек картинки на пиксель проекта.
    pub(super) pixels_per_unit: f64,
}

/// Что меняет картинку прежде, чем она ляжет на холст.
#[derive(Clone, Copy)]
pub(super) struct Changes<'a> {
    pub(super) pinned: Option<&'a Pinned>,
    pub(super) fall: Option<&'a FallLook>,
    pub(super) copies: Option<&'a CopiesLook>,
    /// Кто везёт фигуру, по которой стоят копии.
    pub(super) lead: Option<&'a GuideLead>,
}

/// Стена копий и физика, которая её двигает.
#[derive(Clone, Copy)]
struct Wall<'a> {
    copies: &'a CopiesLook,
    /// Кто везёт чужую фигуру под копиями.
    lead: Option<&'a GuideLead>,
    /// Поза тела, которое везёт саму стену, и часть этой позы.
    ride: Option<(&'a Posture, usize)>,
}

/// Обрезка уже легла на картинку: второй раз её не режут.
fn uncropped(style: &VisualStyle) -> VisualStyle {
    VisualStyle {
        crop: VisualStyle::default().crop,
        ..*style
    }
}

impl FrameRenderer {
    /// Пустой холст, на котором лежит только этот клип: согнутый булавками, повторённый копиями или и то
    /// и другое. Непрозрачность самого клипа сюда не входит.
    pub(super) fn on_own_canvas(
        &mut self,
        graph: &mut Graph,
        finished: Finished<'_>,
        style: &VisualStyle,
        changes: Changes<'_>,
        sizes: (PixelSize, PixelSize),
    ) -> Result<Image> {
        let Changes {
            pinned,
            fall,
            copies,
            lead,
        } = changes;
        let bending = finished.rubber.zip(pinned);
        // Физика мнёт и бьёт уже согнутую картинку. Копий у такого клипа не бывает.
        if let Some(fall) = fall.filter(|fall| fall.is_in_parts()) {
            let Some((rubber, pinned)) = bending else {
                return self.in_parts(graph, &finished, style, fall, sizes);
            };
            let bent = self.bent_alone(graph, (rubber, pinned), &finished, style)?;
            return self.in_parts(graph, &bent, &uncropped(style), fall, sizes);
        }
        let ride = match fall {
            Some(FallLook::Rigid { posture, part }) => Some((posture, *part)),
            _ => None,
        };
        let alone = single();
        let is_plain = copies.is_none() && ride.is_none();
        let wall = Wall {
            copies: copies.unwrap_or(&alone),
            lead,
            ride,
        };
        let Some((rubber, pinned)) = bending else {
            return self.copied(graph, finished, style, wall, sizes);
        };
        if is_plain {
            return self.bent(graph, rubber, style, pinned, sizes);
        }
        // Сначала гнётся одна картинка, потом её повторяют и уносят.
        let bent = self.bent_alone(graph, (rubber, pinned), &finished, style)?;
        self.copied(graph, bent, &uncropped(style), wall, sizes)
    }

    fn in_parts(
        &mut self,
        graph: &mut Graph,
        finished: &Finished<'_>,
        style: &VisualStyle,
        fall: &FallLook,
        sizes: (PixelSize, PixelSize),
    ) -> Result<Image> {
        match fall {
            FallLook::Bent { posture, shading } => {
                self.draped(graph, finished, style, (posture, *shading), sizes)
            }
            FallLook::Broken { posture, edges } => {
                self.shattered(graph, finished, style, (posture, *edges), sizes)
            }
            // Эти едут целиком: им хватает пустого холста.
            FallLook::Rigid { .. } | FallLook::Line(_) => Ok(canvas(graph, sizes.1)),
        }
    }

    /// Согнутая картинка сама по себе, ещё не поставленная на своё место. Она выходит за прежний край.
    fn bent_alone(
        &mut self,
        graph: &mut Graph,
        (rubber, pinned): (&Rubber, &Pinned),
        finished: &Finished<'_>,
        style: &VisualStyle,
    ) -> Result<Finished<'static>> {
        let (room, size) = finished.room_to_bend();
        let alone = VisualStyle {
            crop: style.crop,
            ..VisualStyle::default()
        };
        Ok(Finished {
            picture: self.bent(graph, rubber, &alone, pinned, (room, size))?,
            mask: None,
            rubber: None,
            extent: Extent::drawn([f64::from(room.width), f64::from(room.height)]),
            pixels_per_unit: finished.pixels_per_unit,
        })
    }

    fn copied(
        &mut self,
        graph: &mut Graph,
        finished: Finished<'_>,
        style: &VisualStyle,
        Wall { copies, lead, ride }: Wall<'_>,
        (project, output): (PixelSize, PixelSize),
    ) -> Result<Image> {
        let target = canvas(graph, output);
        let mut told = Told::by(&copies.formulas)?;
        let mut places = Vec::new();
        let (guide, live) = told.add_guide(&copies.arrangement, lead);
        if let Some(LiveGuide { lines, leads }) = live {
            let gpu = self.passes.gpu();
            let lines = gpu.create_geometry(&[bytemuck::cast_slice(&lines)])?;
            leads.run(&mut self.passes, graph, &lines, None)?;
            places.push(lines);
        }
        match ride {
            Some((posture, part)) => {
                let standing = posture::stand(&mut self.passes, graph, &[posture], [0.0; 2])?;
                let head = posture.skeleton.heads.get(part).copied().flatten();
                if told.add_ride(head, project, places.len()) {
                    places.push(standing.places);
                }
            }
            None => told.stay(),
        }
        let lists = Lists {
            guide,
            waves: told.add_waves(copies),
            zones: told.add_zones(&copies.zones),
        };
        let parameters = Parameters::of(&finished, style, copies, project, lists);
        let numbers = bytemuck::cast_slice(&told.numbers);
        let request = CopiesRequest {
            target,
            picture: finished.picture,
            mask: finished.mask,
            parameters: [bytemuck::bytes_of(&parameters), numbers].concat(),
            drawing: told.drawing,
            counting: told.counting,
            places,
            count: copies.count(),
            bands: bands(&finished, style, copies, (project, output)),
        };
        self.passes.add_copies(graph, request)?;
        Ok(target)
    }
}

/// Ручки «у каждой копии» на языке шейдеров и числа, которые им нужны.
struct Told {
    /// Входы рисования и функции `each_…`: число на всех или готовый ответ формулы.
    drawing: String,
    counting: Option<Counting>,
    /// Описания движений и входы стоят раньше самих записей: их места не зависят от длины клипа, и текст
    /// шейдера от кадра к кадру не меняется.
    numbers: Vec<[f32; 4]>,
}

/// Одна из таких ручек: имя, вид ответа, сколько в нём чисел и откуда взять число, если формулы нет.
struct EachKnob<'a> {
    name: &'static str,
    kind: &'static str,
    parts: usize,
    plain: &'static str,
    formula: &'a Option<CopyFormula>,
}

impl Told {
    /// Формулу считает отдельный проход, один раз на копию: в рисовании её повторила бы каждая вершина. На
    /// длинных формулах это впятеро дороже, на коротких — столько же (`copy_formulas` в крейте `formula`).
    fn by(formulas: &CopyFormulas) -> Result<Self> {
        let number = |name, plain, formula| EachKnob {
            name,
            kind: "f32",
            parts: 1,
            plain,
            formula,
        };
        let knobs = [
            EachKnob {
                name: "offset",
                kind: "vec2f",
                parts: 2,
                plain: "copies.offsets.xy",
                formula: &formulas.offset,
            },
            number("turn", "copies.each.x", &formulas.turn),
            number("size", "copies.each.y", &formulas.size),
            number("opacity", "copies.each.z", &formulas.opacity),
        ];
        // Столько чисел отвечают формулы одной копии: место каждого ответа известно заранее.
        let told = knobs.iter().filter(|knob| knob.formula.is_some());
        let stride: usize = told.map(|knob| knob.parts).sum();
        let mut drawing = "@group(0) @binding(3) var<storage, read> copies: Copies;\n".to_owned();
        if stride > 0 {
            drawing += "@group(0) @binding(4) var<storage, read> answers: array<f32>;\n";
        }
        let mut counting = String::new();
        let mut steps = String::new();
        let mut heads: Vec<[f32; 4]> = Vec::new();
        let mut records = Vec::new();
        let mut slot = 0;
        for knob in &knobs {
            let EachKnob {
                name,
                kind,
                parts,
                plain,
                ..
            } = *knob;
            let Some(told) = knob.formula else {
                drawing += &format!("fn each_{name}(index: f32) -> {kind} {{ return {plain}; }}\n");
                continue;
            };
            let courses_at = heads.len() * 4;
            for course in &told.courses {
                // Место записей станет известно, когда опишут все движения.
                records.push((heads.len(), Arc::clone(&course.samples)));
                let last = course.samples.len().saturating_sub(1);
                heads.push([course.from, course.step, last as f32, 0.0]);
            }
            let lanes_at = heads.len() * 4;
            let same = told.lanes.iter().map(|lane| match lane {
                CopyLane::Same(number) => *number,
                CopyLane::Index | CopyLane::Count => 0.0,
            });
            heads.extend(packed(same));
            let inputs = told
                .lanes
                .iter()
                .enumerate()
                .map(|(place, lane)| match lane {
                    CopyLane::Index => "index".to_owned(),
                    CopyLane::Count => "copies.arranged.y".to_owned(),
                    CopyLane::Same(_) => format!("number_at({}u)", lanes_at + place),
                });
            let inputs: Vec<String> = inputs.collect();
            let moved = format!("{name}_moved");
            let formula = told
                .formula
                .wgsl(&format!("{name}_formula"), OtherMoments::ReadBy(&moved))
                .map_err(|error| EngineError::InvalidRequest(format!("формула копий: {error}")))?;
            let ([least, most], unit) = (told.limits, told.unit);
            counting += &format!(
                "fn {moved}(place: u32, seconds: f32) -> f32 {{
    return course_at({courses_at}u + place * 4u, seconds);
}}
{formula}"
            );
            steps += &format!("    let {name} = {name}_formula({});\n", inputs.join(", "));
            for part in 0..parts {
                steps += &format!(
                    "    answers[copy * {stride}u + {}u] = clamp({name}[{part}], {least:?}, {most:?}) * {unit:?};\n",
                    slot + part
                );
            }
            let answers = (slot..slot + parts)
                .map(|place| format!("answers[u32(index) * {stride}u + {place}u]"))
                .collect::<Vec<_>>();
            drawing += &format!(
                "fn each_{name}(index: f32) -> {kind} {{ return {kind}({}); }}\n",
                answers.join(", ")
            );
            slot += parts;
        }
        let mut numbers = heads;
        for (head, samples) in records {
            numbers[head][3] = (numbers.len() * 4) as f32;
            numbers.extend(packed(samples.iter().copied()));
        }
        if numbers.is_empty() {
            // Список в буфере не бывает пустым.
            numbers.push([0.0; 4]);
        }
        let counting = (stride > 0).then(|| Counting {
            stride: stride as u32,
            text: format!(
                "@group(0) @binding(0) var<storage, read> copies: Copies;
@group(0) @binding(1) var<storage, read_write> answers: array<f32>;
{counting}
@compute @workgroup_size({COUNTED_TOGETHER})
fn count_copies(@builtin(global_invocation_id) id: vec3u) {{
    let copy = id.x;
    if f32(copy) >= copies.arranged.y {{ return; }}
    let index = f32(copy);
{steps}}}
"
            ),
        });
        Ok(Self {
            drawing,
            counting,
            numbers,
        })
    }
}

impl Told {
    /// Копии никуда не уезжают.
    fn stay(&mut self) {
        self.drawing += "fn carried(at: vec3f) -> vec3f { return at; }\n";
    }

    /// Номер входа для буфера, перед которым рисование читает ещё `before`. Входы идут подряд, а ответы формул есть не
    /// всегда.
    fn binding(&self, before: usize) -> usize {
        4 + usize::from(self.counting.is_some()) + before
    }

    /// Вся стена уехала вместе с телом, поза которого начинается в `head`. Места на холсте — от -1 до 1. Отвечает, нужна ли
    /// рисованию поза: без тела ехать не с кем.
    fn add_ride(&mut self, head: Option<usize>, project: PixelSize, before: usize) -> bool {
        let Some(head) = head else {
            self.stay();
            return false;
        };
        let half = [project.width, project.height].map(|side| side as f32 / 2.0);
        let binding = self.binding(before);
        self.drawing += &format!(
            "@group(0) @binding({binding}) var<storage, read> places: array<vec4f>;
fn carried(at: vec3f) -> vec3f {{
    let half = vec2f({:?}, -{:?});
    return vec3f(ridden(at.xy * half, at.z, places[{head}u], places[{}u]) / half, at.z);
}}
",
            half[0],
            half[1],
            head + 1,
        );
        true
    }

    /// Добавляет чужую фигуру. Отдаёт поле `guide` шейдера: где она лежит. Ту, которую ведёт физика, видеокарта ставит
    /// сама, поэтому у неё свои строки, а не общие числа.
    fn add_guide(
        &mut self,
        arrangement: &Arrangement,
        lead: Option<&GuideLead>,
    ) -> ([f32; 4], Option<LiveGuide>) {
        let guide = arrangement.guide();
        // Без фигуры везти некого.
        let lead = lead.filter(|_| guide.is_some());
        if lead.is_some() {
            self.drawing += &format!(
                "@group(0) @binding({}) var<storage, read> guide_lines: array<vec4f>;
fn guide_line(line: u32) -> vec4f {{ return guide_lines[line]; }}
",
                self.binding(0)
            );
        } else {
            self.drawing += "fn guide_line(line: u32) -> vec4f { return copies.numbers[line]; }\n";
        }
        let Some(guide) = guide else {
            return ([0.0; 4], None);
        };
        let mut lines = Vec::new();
        let onto = match lead {
            Some(_) => &mut lines,
            None => &mut self.numbers,
        };
        let first = onto.len();
        onto.extend(guide.segments());
        let lengths = onto.len() * 4;
        onto.extend(packed(guide.reached().iter().copied()));
        let place = [first, guide.segments().len(), lengths, 0].map(|place| place as u32);
        let Some(lead) = lead else {
            return (place.map(|place| place as f32), None);
        };
        let mut leads = Leads::default();
        let place = leads.lead_guide(lead, place, &mut lines);
        let live = LiveGuide { lines, leads };
        (place.map(|place| place as f32), Some(live))
    }
}

/// Фигура, которую ведёт физика: строки, где она лежит, и кто её по ним расставит.
struct LiveGuide {
    lines: Vec<[f32; 4]>,
    leads: Leads,
}

impl Told {
    /// Добавляет к числам волны: сначала описание каждой, потом её позы по две строки. Отдаёт поле `waves`.
    fn add_waves(&mut self, copies: &CopiesLook) -> [f32; 4] {
        let first = self.numbers.len();
        let count = copies.waves.len();
        self.numbers.resize(first + count, [0.0; 4]);
        for (number, wave) in copies.waves.iter().enumerate() {
            let order = match wave.order {
                CopyOrder::Forward => 0.0,
                CopyOrder::Backward => 1.0,
                CopyOrder::FromCenter => 2.0,
                CopyOrder::ToCenter => 3.0,
                CopyOrder::Random => 4.0,
                CopyOrder::LeftToRight => 5.0,
                CopyOrder::TopToBottom => 6.0,
            };
            let last = wave.poses.len().saturating_sub(1);
            let seed = copies.scatter.seed + WAVE_SEED + number as f32;
            self.numbers[first + number] = [order, self.numbers.len() as f32, last as f32, seed];
            self.numbers.extend(wave.poses.iter().flat_map(|pose| {
                let [x, y] = pose.offset;
                let place = [x, y, pose.turn_degrees, pose.size].map(|number| number as f32);
                [place, [pose.opacity as f32, 0.0, 0.0, 0.0]]
            }));
        }
        [count as f32, first as f32, 0.0, 0.0]
    }
}

impl Told {
    /// Добавляет к числам зоны, по четыре строки на каждую. Отдаёт поле `zones`.
    fn add_zones(&mut self, zones: &[CopyZone]) -> [f32; 4] {
        let first = self.numbers.len();
        for zone in zones {
            let outline = match zone.outline {
                ZoneOutline::Ellipse => 0.0,
                ZoneOutline::Box => 1.0,
            };
            let ([x, y], [across, down]) = (zone.place, zone.reach);
            let reach = [across, down].map(|reach| reach.abs().max(LEAST_REACH));
            let outside = f64::from(u8::from(zone.is_outside));
            let look = &zone.look;
            let lines = [
                [x, y, reach[0], reach[1]],
                [
                    outline,
                    zone.soft.clamp(0.0, 1.0),
                    outside,
                    look.turn_degrees,
                ],
                [look.offset[0], look.offset[1], look.size, look.opacity],
            ];
            let lines = lines.map(|line| line.map(|number| number as f32));
            self.numbers.extend(lines);
            self.numbers.push(zone.paint);
        }
        [zones.len() as f32, first as f32, 0.0, 0.0]
    }
}

/// Где среди чисел лежат списки: поля шейдера с теми же именами.
struct Lists {
    guide: [f32; 4],
    waves: [f32; 4],
    zones: [f32; 4],
}

/// Числа по четыре: так они лежат в буфере.
fn packed(numbers: impl Iterator<Item = f32>) -> Vec<[f32; 4]> {
    let numbers: Vec<f32> = numbers.collect();
    let fours = numbers.chunks(4).map(|part| {
        let mut four = [0.0; 4];
        four[..part.len()].copy_from_slice(part);
        four
    });
    fours.collect()
}

/// Одна копия на своём месте: просто картинка клипа.
fn single() -> CopiesLook {
    CopiesLook {
        count: 1,
        arrangement: Arrangement::Grid {
            columns: 1,
            spacing: [0.0; 2],
        },
        each: CopyLook::PLAIN,
        next: CopyLook::PLAIN,
        scatter: Default::default(),
        formulas: Default::default(),
        waves: Vec::new(),
        zones: Vec::new(),
    }
}

/// На сколько частей разрезать холст, чтобы одна отправка не заняла видеокарту надолго. Оценка сверху:
/// все копии взяты самыми крупными.
fn bands(
    finished: &Finished<'_>,
    style: &VisualStyle,
    copies: &CopiesLook,
    (project, output): (PixelSize, PixelSize),
) -> NonZeroU32 {
    let on_screen = f64::from(output.width) / f64::from(project.width.max(1));
    let growth = copies.largest() * on_screen;
    let (width, height) = finished.extent.laid();
    let whole = f64::from(output.width) * f64::from(output.height);
    let one = (width * height * style.scale_x * style.scale_y * growth * growth).min(whole);
    let pixels = one * f64::from(copies.count());
    // Больше строк холста частей всё равно не бывает: граф отрежет лишнее.
    let count = (pixels / PIXELS_IN_A_BAND).ceil().clamp(1.0, 8192.0);
    NonZeroU32::new(count as u32).unwrap_or(NonZeroU32::MIN)
}

impl Finished<'_> {
    /// Холст для согнутой картинки: в единицах проекта и в точках.
    fn room_to_bend(&self) -> (PixelSize, PixelSize) {
        /// Дальше этого, в долях своего размера, рука или хвост за край картинки не уходят.
        const ROOM: f64 = 2.0;
        const LARGEST: f64 = 8192.0;
        let (width, height) = self.extent.laid();
        let side = |units: f64| (units * ROOM).ceil().clamp(1.0, LARGEST);
        let units = [side(width), side(height)];
        let fits = (LARGEST / units[0].max(units[1])).min(self.pixels_per_unit);
        let size = |scale: f64| PixelSize {
            width: (units[0] * scale).round().max(1.0) as u32,
            height: (units[1] * scale).round().max(1.0) as u32,
        };
        (size(1.0), size(fits))
    }
}

impl Parameters {
    fn of(
        finished: &Finished<'_>,
        style: &VisualStyle,
        copies: &CopiesLook,
        project: PixelSize,
        Lists {
            guide,
            waves,
            zones,
        }: Lists,
    ) -> Self {
        let (width, height) = finished.extent.laid();
        let has_mask = f32::from(finished.mask.is_some());
        let count = copies.count();
        let (kind, columns, course) = match &copies.arrangement {
            Arrangement::Grid { columns, spacing } => {
                let course = [spacing[0], spacing[1], 0.0, 0.0];
                (0.0, (*columns).max(1), course)
            }
            &Arrangement::Circle {
                radius,
                start_degrees,
                arc_degrees,
                turns_along,
            } => {
                let turns = f64::from(u8::from(turns_along));
                (1.0, 1, [radius, start_degrees, arc_degrees, turns])
            }
            Arrangement::Along {
                guide,
                slide,
                turns_along,
            } => {
                let flag = |is_on| f64::from(u8::from(is_on));
                // Целые обороты на место не влияют, а точность у больших чисел хуже.
                let slide = slide % 1.0;
                let course = [slide, 0.0, flag(guide.is_closed()), flag(*turns_along)];
                (2.0, 1, course)
            }
            Arrangement::Inside { guide, spacing } => {
                let ([columns, _], [x, y]) = cells_inside(guide, *spacing);
                (3.0, columns, [spacing[0], spacing[1], x, y])
            }
        };
        let rows = count.div_ceil(columns).max(1);
        let look = |look: &CopyLook| {
            [look.turn_degrees, look.size, look.opacity, 0.0].map(|number| number as f32)
        };
        let scatter = &copies.scatter;
        let stand = copies.stand();
        let ([middle_x, middle_y], [left, top]) = (stand.middle, stand.corner);
        let chain = f64::from(u8::from(stand.is_chain));
        let [each_x, each_y] = copies.each.offset;
        let [next_x, next_y] = copies.next.offset;
        Self {
            onto: clip_rows(style, project),
            visible: crop_window(style, finished.extent).map(|edge| edge as f32),
            sides: [width as f32, height as f32, has_mask, scatter.seed],
            arranged: [kind, count as f32, columns as f32, rows as f32],
            course: course.map(|number| number as f32),
            guide,
            offsets: [each_x, each_y, next_x, next_y].map(|number| number as f32),
            each: look(&copies.each),
            next: look(&copies.next),
            scatter: [scatter.turn_degrees, scatter.size, scatter.opacity, 0.0]
                .map(|number| number as f32),
            scatter_offset: [scatter.offset[0], scatter.offset[1], 0.0, 0.0]
                .map(|number| number as f32),
            stand: [middle_x, middle_y, stand.farthest, chain].map(|number| number as f32),
            stand_box: [left, top, stand.sides[0], stand.sides[1]].map(|number| number as f32),
            waves,
            zones,
        }
    }
}

#[cfg(test)]
#[path = "copies_tests.rs"]
mod tests;
