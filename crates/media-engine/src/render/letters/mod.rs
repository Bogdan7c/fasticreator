//! Титры: буквы рисует видеокарта прямо по контурам шрифта.
//!
//! Набор ([`lettering`]) считается в единицах проекта, поэтому в уменьшенном предпросмотре и в
//! готовом файле строки переносятся одинаково. Картинка титра не меньше кадра: рамка, маски,
//! кадрирование и переходы работают с ним так же, как с видео.
#[cfg(test)]
mod cache_tests;
mod emoji;
mod motion;
mod shapes;
mod sheet;
#[cfg(test)]
mod tests;

use super::{
    catalog, colour,
    fusion::Chain,
    geometry::{self, Room as Canvas},
    limp::{Knots, QUADS_IN_A_LETTER},
    passes::{self, ListRequest, PassRequest, Passes, Shader, TRANSPARENT, WORKING_FORMAT},
};
use crate::{
    error::Result,
    time::MediaTime,
    timeline::{
        Digits, Moment, PixelSize, TextAlignment, TextContent, TextFont, TextLook, TextPlacement,
        TextRoom, TextUnit, UnitBends, UnitPoses,
    },
};
use emoji::Emojis;
use gpu::{Graph, Image, Load, Purpose, Texture};
use lettering::{
    Alignment, Fonts, LetterStyle, Outlines, PlacedGlyph, Room, StyledRange, TextBlock, Typeset,
};
use shapes::{Ground, Ink, Layer, Shape};
use sheet::{Demand, Needs, Sheet};
use std::rc::Rc;

/// Поля по краям рамки: вплотную к краю экрана текст плохо читается.
pub(crate) const SAFE_MARGIN: f64 = 0.05;
/// Низ субтитра в долях высоты кадра.
const SUBTITLE_BOTTOM: f64 = 1.0 - SAFE_MARGIN * 1.5;
/// Сколько наборов помнить: они лежат в обычной памяти.
const CACHE_LIMIT: usize = 32;
/// Какой по счёту одинаковый кадр кладёт картинку в запас. У титра, который печатается по
/// буквам, картинка стоит по нескольку кадров, и запасать её каждый раз дороже, чем рисовать.
const SEEN_BEFORE_KEEPING: u32 = 6;

/// Набирает титр в кадре проекта размера `frame`.
pub fn typeset(fonts: &Fonts, content: &TextContent, look: &TextLook, frame: PixelSize) -> Typeset {
    fonts.typeset(&text_block(content, look, frame))
}

/// Середина кадра от начала полосы набора.
fn frame_middle([left, top]: [f64; 2], frame: PixelSize) -> [f32; 2] {
    let middle = |side: u32, from: f64| (f64::from(side) / 2.0 - from) as f32;
    [middle(frame.width, left), middle(frame.height, top)]
}

/// Перевод точек полосы набора в точки кадра от его середины: `[x', y'] = rows * [x, y, 1]`.
pub type LetterPlace = [[f32; 3]; 2];

/// Где поставили каждый знак набора такие позы. Рисуются буквы ровно там же.
pub fn letter_places(
    set: &Typeset,
    origin: [f64; 2],
    poses: &[UnitPoses],
    frame: PixelSize,
) -> Vec<LetterPlace> {
    let Some(whole) = set.bounds() else {
        return Vec::new();
    };
    let middle = frame_middle(origin, frame);
    let motion = motion::Motion::new(set, poses, whole, middle);
    let glyphs = set.glyphs.iter();
    glyphs
        .map(|glyph| {
            let [mut across, mut down] = motion.letter(glyph).rows;
            across[2] -= middle[0];
            down[2] -= middle[1];
            [across, down]
        })
        .collect()
}

/// Левый верхний угол полосы набора в кадре проекта.
pub fn text_origin(content: &TextContent, set: &Typeset, frame: PixelSize) -> [f64; 2] {
    let (width, height) = (f64::from(frame.width), f64::from(frame.height));
    let (column, rows) = (f64::from(set.column()), f64::from(set.height()));
    match content.placement {
        TextPlacement::Held([across, down]) => [
            width / 2.0 - held_at(across, content.alignment, set),
            height / 2.0 - rows * down,
        ],
        TextPlacement::Bottom => {
            let left = match content.alignment {
                TextAlignment::Left => width * SAFE_MARGIN,
                TextAlignment::Center => (width - column) / 2.0,
                TextAlignment::Right => width * (1.0 - SAFE_MARGIN) - column,
            };
            [left, height * SUBTITLE_BOTTOM - rows]
        }
    }
}

/// Где в полосе набора стоит точка строк, за которую держат титр. Держат сами строки, а не полосу:
/// иначе титр посередине кадра от одного нажатия Left улетал бы к левому краю.
fn held_at(across: f64, alignment: TextAlignment, set: &Typeset) -> f64 {
    let column = f64::from(set.column());
    match (alignment, set.bounds()) {
        // Середина строк и есть середина полосы. Строку, которая шире полосы, набор начинает от левого
        // края.
        (TextAlignment::Center, Some(bounds))
            if across == 0.5 && f64::from(bounds.width()) <= column =>
        {
            column / 2.0
        }
        (_, Some(bounds)) => f64::from(bounds.left) + f64::from(bounds.width()) * across,
        // Букв ещё нет: курсор стоит там, где появится первая.
        (TextAlignment::Left, None) => 0.0,
        (TextAlignment::Center, None) => column / 2.0,
        (TextAlignment::Right, None) => column,
    }
}

/// Место для строк в кадре проекта.
fn room_of(room: TextRoom, frame: PixelSize) -> Room {
    let across = |share: f64| (f64::from(frame.width) * share).max(1.0) as f32;
    match room {
        TextRoom::Wrap { width } => Room::Wrap(across(width)),
        TextRoom::Shrink {
            width,
            least,
            lines,
        } => Room::Shrink {
            width: across(width),
            least: least as f32,
            lines,
        },
        TextRoom::Free => Room::Free,
    }
}

fn text_block(content: &TextContent, look: &TextLook, frame: PixelSize) -> TextBlock {
    let style = |font: &TextFont, ratio: f64| {
        let size = (look.size * ratio).max(1.0);
        LetterStyle {
            family: font.family.clone(),
            weight: font.weight,
            italic: font.italic,
            size: size as f32,
            spacing: (look.letter_spacing * size) as f32,
        }
    };
    TextBlock {
        text: content.text.clone(),
        style: style(&content.font, 1.0),
        parts: content
            .parts
            .iter()
            .map(|part| StyledRange {
                range: part.range.clone(),
                style: style(&part.font, part.size_ratio),
            })
            .collect(),
        alignment: match content.alignment {
            TextAlignment::Left => Alignment::Left,
            TextAlignment::Center => Alignment::Center,
            TextAlignment::Right => Alignment::Right,
        },
        line_spacing: look.line_spacing.max(0.1) as f32,
        room: room_of(look.room, frame),
        digits: match content.digits {
            Digits::AsDrawn => lettering::Digits::AsDrawn,
            Digits::Even => lettering::Digits::Even,
        },
    }
}

/// Всё, от чего зависит готовая картинка.
#[derive(Clone, Debug, PartialEq)]
struct PictureKey {
    block: TextBlock,
    colors: Vec<Option<crate::timeline::Rgba>>,
    placement: TextPlacement,
    look: TextLook,
    /// Выделенное слово. `None` и тогда, когда выделение выключено: такая картинка одна на всю
    /// фразу.
    spoken: Option<usize>,
    poses: Vec<UnitPoses>,
    bends: Option<UnitBends>,
    frame: PixelSize,
    room: Canvas,
}

/// То, что лежит в видеопамяти, живёт, пока нужно каждому кадру.
struct Kept<T> {
    value: T,
    used_at: u64,
}

/// Картинка титра, которую видели хотя бы раз.
struct Picture {
    key: PictureKey,
    seen: u32,
    /// Появляется, когда титр простоял [`SEEN_BEFORE_KEEPING`] кадров.
    texture: Option<Texture>,
}

/// Наборы, листы и картинки титров.
#[derive(Default)]
pub(super) struct TextCache {
    outlines: Outlines,
    emoji: Emojis,
    /// Последние наборы, самый свежий в конце.
    sets: Vec<(TextBlock, Rc<Typeset>)>,
    sheets: Vec<Kept<Rc<Sheet>>>,
    pictures: Vec<Kept<Picture>>,
    /// С каким набором шрифтов это сделано.
    fonts: u64,
    frame: u64,
    /// Прошлый кадр не дорисовался: в запасе могут лежать пустые картинки.
    unfinished: bool,
}

/// Когда смотрят на титр.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct TextMoment<'a> {
    pub(super) at: Moment<'a>,
    /// Какое слово выделено, решает сам кадр, а не миг выдержки: иначе в одном кадре были бы видны
    /// два выделения сразу.
    pub(super) spoken_at: MediaTime,
}

impl TextCache {
    pub(super) fn begin_frame(&mut self) {
        if self.unfinished {
            self.clear();
        }
        self.unfinished = true;
        self.frame += 1;
    }

    /// Кадр ушёл на видеокарту целиком. Что ему не понадобилось, больше не занимает память.
    pub(super) fn finish_frame(&mut self) {
        self.unfinished = false;
        let frame = self.frame;
        self.sheets.retain(|sheet| sheet.used_at == frame);
        self.pictures.retain(|picture| picture.used_at == frame);
    }

    /// Забывает всё, что лежит в видеопамяти.
    pub(super) fn clear(&mut self) {
        self.sheets.clear();
        self.pictures.clear();
        self.emoji = Emojis::default();
    }

    /// На сколько титр с оформлением отходит от середины кадра по каждой оси.
    pub(super) fn reach(
        &mut self,
        content: &TextContent,
        at: Moment<'_>,
        frame: PixelSize,
    ) -> [f64; 2] {
        self.follow_fonts();
        let content = &*content.shown_at(at);
        let look = *content.look.at(at);
        let set = self.set(&text_block(content, &look, frame));
        let Some(bounds) = set.bounds() else {
            return [0.0; 2];
        };
        let scale = f64::from(set.scale());
        let blur = content.motion.as_deref().map(|motion| motion.most_blur(at));
        let around =
            shapes::margin(&look.scaled(scale)) + blur.unwrap_or(0.0).max(0.0) * scale / 2.0;
        let [left, top] = text_origin(content, &set, frame);
        let sides = [
            (left, bounds.left, bounds.right, frame.width),
            (top, bounds.top, bounds.bottom, frame.height),
        ];
        sides.map(|(origin, from, to, frame)| {
            let middle = f64::from(frame) / 2.0;
            let away = |edge: f32| (origin + f64::from(edge) - middle).abs();
            away(from).max(away(to)) + around
        })
    }

    /// Готовый титр на холсте `room`.
    pub(super) fn picture(
        &mut self,
        passes: &mut Passes,
        graph: &mut Graph,
        content: &TextContent,
        at: TextMoment<'_>,
        frame: PixelSize,
        room: &Canvas,
    ) -> Result<Image> {
        let (size, pixels_per_unit) = (room.size, room.pixels_per_unit);
        self.follow_fonts();
        let TextMoment { at, spoken_at } = at;
        let content = &*content.shown_at(at);
        let look = *content.look.at(at);
        let block = text_block(content, &look, frame);
        let set = self.set(&block);
        let look = look.scaled(f64::from(set.scale()));
        let motion = content.motion.as_deref();
        let key = PictureKey {
            block,
            colors: content.parts.iter().map(|part| part.color).collect(),
            placement: content.placement,
            look,
            spoken: look.spoken.and_then(|_| content.spoken_word(spoken_at)),
            poses: motion.map_or_else(Vec::new, |motion| motion.poses_at(at, &motion::count(&set))),
            bends: motion.and_then(|motion| motion.bends_at(at, &motion::count(&set))),
            frame,
            room: *room,
        };
        let index = self.picture_index(&key);
        if let Some(texture) = &self.pictures[index].value.texture {
            return Ok(graph.external(texture));
        }
        let demand = Demand {
            pixels_per_unit: pixels_per_unit as f32 * motion::lasting_growth(&key.poses),
            // Мягкий край уходит от буквы на половину своей ширины.
            reach: shapes::reach(&look)
                + motion.map_or(0.0, |motion| motion.most_blur(at).max(0.0) as f32) * set.scale()
                    / 2.0,
        };
        let demand = demand.stepped();
        let sheet = self.sheet(passes, graph, &set, demand)?;
        let ground = Ground {
            origin: room.place(text_origin(content, &set, frame), frame),
            pixels_per_unit: pixels_per_unit as f32,
        };
        let keeps = self.pictures[index].value.seen >= SEEN_BEFORE_KEEPING;
        let texture = keeps
            .then(|| {
                let gpu = passes.gpu();
                gpu.create_texture(Purpose::Picture, size.into(), WORKING_FORMAT)
            })
            .transpose()?;
        let target = match &texture {
            Some(texture) => graph.external(texture),
            None => passes::canvas(graph, size),
        };
        graph.clear(target, TRANSPARENT);
        let emoji = self.emoji.of(passes.gpu(), &set)?;
        let ink = Ink {
            cells: &sheet.cells(&set, demand),
            pictures: &emoji,
        };
        let middle = frame_middle(text_origin(content, &set, frame), frame);
        let bent = Bent::of(key.bends.as_ref(), &set, middle);
        let layers = shapes::layers(
            content,
            &shapes::Moment {
                look: &key.look,
                spoken: key.spoken,
                poses: &key.poses,
                heads: &bent.heads,
                frame_middle: middle,
            },
            &set,
            &ink,
            &ground,
        );
        let mut easel = Easel {
            passes,
            graph,
            sheet: &sheet,
            emoji: &self.emoji,
            target,
            size,
            knots: bent.knots,
        };
        for (index, layer) in layers.iter().enumerate() {
            easel.lay(layer, index == 0)?;
        }
        // В запас идёт только дорисованное: при ошибке выше титр начнётся заново.
        self.pictures[index].value.texture = texture;
        Ok(target)
    }

    /// Где в момент `at` стоит каждая буква: два противоположных угла, в пикселях проекта от левого
    /// верхнего угла кадра. По ним видно, движутся ли буквы.
    pub(super) fn letters_at(
        &mut self,
        content: &TextContent,
        at: Moment<'_>,
        frame: PixelSize,
    ) -> Vec<[f64; 2]> {
        self.follow_fonts();
        let content = &*content.shown_at(at);
        let set = self.set(&text_block(content, &content.look.at(at), frame));
        let Some(whole) = set.bounds() else {
            return Vec::new();
        };
        let motion = content.motion.as_deref();
        let bends = motion.and_then(|motion| motion.bends_at(at, &motion::count(&set)));
        if let Some(bends) = bends {
            // Согнутые буквы стоят там, где их сетки.
            let half = [frame.width, frame.height].map(|side| f64::from(side) / 2.0);
            let places = bends.meshes.iter().flatten().flat_map(|mesh| &mesh.places);
            let places = places.map(|[x, y, _]| [half[0] + f64::from(*x), half[1] + f64::from(*y)]);
            return places.collect();
        }
        let poses = motion;
        let poses = poses.map_or_else(Vec::new, |motion| motion.poses_at(at, &motion::count(&set)));
        let origin = text_origin(content, &set, frame);
        let motion = motion::Motion::new(&set, &poses, whole, frame_middle(origin, frame));
        let [left, top] = origin;
        let letters = set.glyphs.iter().flat_map(|glyph| {
            let corners = [
                [glyph.left, glyph.baseline - glyph.size],
                [glyph.right, glyph.baseline],
            ];
            let rows = motion.letter(glyph).rows;
            corners.map(|[x, y]| {
                let side = |row: [f32; 3]| f64::from(row[0] * x + row[1] * y + row[2]);
                [left + side(rows[0]), top + side(rows[1])]
            })
        });
        letters.collect()
    }

    fn follow_fonts(&mut self) {
        let fonts = Fonts::shared().generation();
        if self.fonts != fonts {
            // Шрифт, которого не было, мог появиться: замена больше не нужна.
            self.sets.clear();
            self.clear();
            self.fonts = fonts;
        }
    }

    fn set(&mut self, block: &TextBlock) -> Rc<Typeset> {
        let known = self.sets.iter().position(|(known, _)| known == block);
        let entry = match known {
            Some(index) => self.sets.remove(index),
            None => (block.clone(), Rc::new(Fonts::shared().typeset(block))),
        };
        if self.sets.len() >= CACHE_LIMIT {
            self.sets.remove(0);
        }
        let set = entry.1.clone();
        // Нужное сейчас уходит в конец: с начала забывается самое давнее.
        self.sets.push(entry);
        set
    }

    /// Номер картинки в запасе; новая записывается туда пока без текстуры.
    fn picture_index(&mut self, key: &PictureKey) -> usize {
        let frame = self.frame;
        let known = self.pictures.iter().position(|kept| kept.value.key == *key);
        let index = known.unwrap_or_else(|| {
            self.pictures.push(Kept {
                value: Picture {
                    key: key.clone(),
                    seen: 0,
                    texture: None,
                },
                used_at: frame,
            });
            self.pictures.len() - 1
        });
        let kept = &mut self.pictures[index];
        kept.used_at = frame;
        kept.value.seen += 1;
        index
    }

    /// Лист, на котором есть все буквы набора. Прежний годится, даже если титр подрос.
    fn sheet(
        &mut self,
        passes: &mut Passes,
        graph: &mut Graph,
        set: &Typeset,
        demand: Demand,
    ) -> Result<Rc<Sheet>> {
        let needs = Needs::of(set, demand);
        let frame = self.frame;
        if let Some(kept) = self
            .sheets
            .iter_mut()
            .find(|kept| kept.value.covers(&needs))
        {
            kept.used_at = frame;
            return Ok(kept.value.clone());
        }
        let sheet = Rc::new(Sheet::draw(passes, graph, &mut self.outlines, &needs)?);
        self.sheets.push(Kept {
            value: sheet.clone(),
            used_at: frame,
        });
        Ok(sheet)
    }
}

/// Тени и свечения размываются на холсте поменьше, чем картинки: на него ещё надо заново
/// нарисовать все буквы, а мелких деталей в тени нет.
const MAX_BLUR_PIXELS: f64 = 12.0;

/// Сетки согнутых букв и где начинается сетка каждого знака.
#[derive(Default)]
struct Bent {
    knots: Vec<[f32; 4]>,
    heads: Vec<Option<usize>>,
}

impl Bent {
    /// `middle` — середина кадра в отсчёте набора: от неё меряют сетки.
    fn of(bends: Option<&UnitBends>, set: &Typeset, middle: [f32; 2]) -> Self {
        let bends = bends.filter(|bends| bends.fits(&motion::count(set)));
        let Some(bends) = bends else {
            return Self::default();
        };
        let mut knots = Knots::default();
        let meshes = bends.meshes.iter();
        let heads: Vec<Option<usize>> = meshes
            .map(|mesh| knots.add(mesh.as_ref()?, middle))
            .collect();
        let of_glyph = |glyph: &PlacedGlyph| {
            let unit = match bends.unit {
                TextUnit::Letter => glyph.letter,
                TextUnit::Word => glyph.word,
                TextUnit::Line => glyph.line,
                TextUnit::Whole => 0,
            };
            heads.get(unit).copied().flatten()
        };
        Self {
            heads: set.glyphs.iter().map(of_glyph).collect(),
            knots: knots.0,
        }
    }
}

/// Холст титра и всё, чем на нём рисуют.
struct Easel<'a> {
    passes: &'a mut Passes,
    graph: &'a mut Graph,
    sheet: &'a Sheet,
    emoji: &'a Emojis,
    target: Image,
    size: PixelSize,
    /// Сетки согнутых букв. Пусто — все твёрдые.
    knots: Vec<[f32; 4]>,
}

impl Easel<'_> {
    /// Кладёт слой на холст. `first` — на холсте ещё ничего нет.
    fn lay(&mut self, layer: &Layer, first: bool) -> Result<()> {
        let blurred = layer.blur >= 0.25;
        // Объединение букв стёрло бы то, что под ними, поэтому ему нужен свой холст.
        if !blurred && (first || !layer.united) {
            return self.draw(layer, self.target);
        }
        // Буквы сразу рисуются на том холсте, на котором их размоют.
        let shrink = catalog::shrink_within(f64::from(layer.blur), MAX_BLUR_PIXELS);
        let size = catalog::shrunk(self.size, shrink);
        let canvas = passes::canvas(self.graph, size);
        self.graph.clear(canvas, TRANSPARENT);
        self.draw(layer, canvas)?;
        let mut chain = Chain::over(colour::Picture::on_screen(canvas), size);
        if blurred {
            let radius = f64::from(layer.blur) / f64::from(shrink);
            catalog::blur(&mut chain, self.passes, self.graph, radius)?;
        }
        let (picture, errors) = chain.finish(self.passes, self.graph)?;
        if let Some(error) = errors.into_iter().next() {
            return Err(error);
        }
        self.passes.add(
            self.graph,
            PassRequest {
                label: layer.label,
                shader: Shader::Composite,
                target: self.target,
                load: Load::Keep,
                first: picture,
                second: None,
                slots: &geometry::full_canvas_slots(),
            },
        )
    }

    fn draw(&mut self, layer: &Layer, target: Image) -> Result<()> {
        if !layer.shapes.is_empty() {
            let (input, input_size) = match self.sheet.image(self.graph) {
                Some(image) => (image, self.sheet.size),
                // Подложка лист не читает, но вход шейдера обязан быть занят.
                None => (self.nothing(), [1.0; 2]),
            };
            self.draw_list(layer, target, &layer.shapes, input, input_size)?;
        }
        // Рисунки одного вида ложатся одним проходом.
        let mut kinds: Vec<usize> = layer.pictures.iter().map(|(kind, _)| *kind).collect();
        kinds.sort_unstable();
        kinds.dedup();
        for kind in kinds {
            let Some(texture) = self.emoji.texture(kind) else {
                continue;
            };
            let same = layer.pictures.iter().filter(|(own, _)| *own == kind);
            let shapes: Vec<Shape> = same.map(|(_, shape)| *shape).collect();
            let size = [texture.width() as f32, texture.height() as f32];
            let input = self.graph.external(texture);
            self.draw_list(layer, target, &shapes, input, size)?;
        }
        Ok(())
    }

    fn nothing(&mut self) -> Image {
        let nothing = self.graph.canvas(gpu::Size::new(1, 1), WORKING_FORMAT);
        self.graph.clear(nothing, TRANSPARENT);
        nothing
    }

    fn draw_list(
        &mut self,
        layer: &Layer,
        target: Image,
        shapes: &[Shape],
        input: Image,
        input_size: [f32; 2],
    ) -> Result<()> {
        // Места фигур заданы в пикселях полного холста, даже если рисуем на меньшем.
        let sizes = [
            self.size.width as f32,
            self.size.height as f32,
            input_size[0],
            input_size[1],
        ];
        let mut parameters = bytemuck::bytes_of(&sizes).to_vec();
        parameters.extend_from_slice(bytemuck::cast_slice(shapes));
        let is_bent = !self.knots.is_empty();
        self.passes.add_list(
            self.graph,
            ListRequest {
                label: layer.label,
                shader: match (layer.united, is_bent) {
                    (true, false) => Shader::LettersUnited,
                    (false, false) => Shader::Letters,
                    (true, true) => Shader::LettersBentUnited,
                    (false, true) => Shader::LettersBent,
                },
                target,
                load: Load::Keep,
                inputs: vec![input],
                count: shapes.len()
                    * if is_bent {
                        QUADS_IN_A_LETTER as usize
                    } else {
                        1
                    },
                knots: is_bent.then(|| Knots(self.knots.clone())),
                parameters,
            },
        )
    }
}
