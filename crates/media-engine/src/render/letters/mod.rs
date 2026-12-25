//! Титры: буквы рисует видеокарта прямо по контурам шрифта.
//!
//! Набор ([`lettering`]) считается в единицах проекта, поэтому в уменьшенном предпросмотре и в
//! готовом файле строки переносятся одинаково. Картинка титра размером с кадр: рамка, маски,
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
    geometry,
    passes::{self, ListRequest, PassRequest, Passes, Shader, TRANSPARENT, WORKING_FORMAT},
};
use crate::{
    error::Result,
    time::MediaTime,
    timeline::{
        Moment, PixelSize, TextAlignment, TextContent, TextFont, TextLook, TextPlacement, UnitPoses,
    },
};
use emoji::Emojis;
use gpu::{Graph, Image, Load, Purpose, Texture};
use lettering::{Alignment, Fonts, LetterStyle, Outlines, StyledRange, TextBlock, Typeset};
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

/// Левый верхний угол полосы набора в кадре проекта.
pub fn text_origin(content: &TextContent, set: &Typeset, frame: PixelSize) -> [f64; 2] {
    let height = f64::from(frame.height);
    let top = match content.placement {
        TextPlacement::Middle => (height - f64::from(set.height())) / 2.0,
        TextPlacement::Bottom => height * SUBTITLE_BOTTOM - f64::from(set.height()),
    };
    let margin = f64::from(frame.width) * SAFE_MARGIN;
    let left = match content.placement {
        TextPlacement::Middle => margin + to_middle(content.alignment, set, column_width(frame)),
        TextPlacement::Bottom => margin,
    };
    [left, top]
}

/// Титр держится за середину своих строк, а выравнивание ставит их друг относительно друга. Без этого
/// титр посередине кадра от одного нажатия Left улетал бы к левому краю.
///
/// Отдаёт сдвиг полосы набора, при котором середина строк приходится на середину полосы.
fn to_middle(alignment: TextAlignment, set: &Typeset, column: f64) -> f64 {
    let middle = match (alignment, set.bounds()) {
        (TextAlignment::Center, _) => return 0.0,
        (_, Some(bounds)) => f64::from(bounds.left + bounds.right) / 2.0,
        // Букв ещё нет: курсор стоит там, где появится первая.
        (TextAlignment::Left, None) => 0.0,
        (TextAlignment::Right, None) => column,
    };
    column / 2.0 - middle
}

/// Ширина, на которой строка титра переносится.
fn column_width(frame: PixelSize) -> f64 {
    (f64::from(frame.width) * (1.0 - 2.0 * SAFE_MARGIN)).max(1.0)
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
        width: column_width(frame) as f32,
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
    frame: PixelSize,
    size: PixelSize,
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

/// Готовый титр: картинка с кадр проекта и число её пикселей на единицу проекта.
pub(super) struct TextPicture {
    pub(super) image: Image,
    pub(super) size: PixelSize,
    pub(super) pixels_per_unit: f64,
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

    pub(super) fn picture(
        &mut self,
        passes: &mut Passes,
        graph: &mut Graph,
        content: &TextContent,
        at: TextMoment<'_>,
        frame: PixelSize,
        raster: (PixelSize, f64),
    ) -> Result<TextPicture> {
        let (size, pixels_per_unit) = raster;
        let ready = |image| TextPicture {
            image,
            size,
            pixels_per_unit,
        };
        self.follow_fonts();
        let TextMoment { at, spoken_at } = at;
        let look = *content.look.at(at);
        let block = text_block(content, &look, frame);
        let set = self.set(&block);
        let motion = content.motion.as_deref();
        let key = PictureKey {
            block,
            colors: content.parts.iter().map(|part| part.color).collect(),
            placement: content.placement,
            look,
            spoken: look.spoken.and_then(|_| content.spoken_word(spoken_at)),
            poses: motion.map_or_else(Vec::new, |motion| motion.poses_at(at, &motion::count(&set))),
            frame,
            size,
        };
        let index = self.picture_index(&key);
        if let Some(texture) = &self.pictures[index].value.texture {
            return Ok(ready(graph.external(texture)));
        }
        let demand = Demand {
            pixels_per_unit: pixels_per_unit as f32,
            // Мягкий край уходит от буквы на половину своей ширины.
            reach: shapes::reach(&look)
                + motion.map_or(0.0, |motion| motion.most_blur(at).max(0.0) as f32) / 2.0,
        };
        let demand = demand.stepped();
        let sheet = self.sheet(passes, graph, &set, demand)?;
        let ground = Ground {
            origin: text_origin(content, &set, frame).map(|side| side as f32),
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
        let layers = shapes::layers(
            content,
            &shapes::Moment {
                look: &key.look,
                spoken: key.spoken,
                poses: &key.poses,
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
        };
        for (index, layer) in layers.iter().enumerate() {
            easel.lay(layer, index == 0)?;
        }
        // В запас идёт только дорисованное: при ошибке выше титр начнётся заново.
        self.pictures[index].value.texture = texture;
        Ok(ready(target))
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
        let set = self.set(&text_block(content, &content.look.at(at), frame));
        let Some(whole) = set.bounds() else {
            return Vec::new();
        };
        let poses = content.motion.as_deref();
        let poses = poses.map_or_else(Vec::new, |motion| motion.poses_at(at, &motion::count(&set)));
        let motion = motion::Motion::new(&set, &poses, whole);
        let [left, top] = text_origin(content, &set, frame);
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

/// Холст титра и всё, чем на нём рисуют.
struct Easel<'a> {
    passes: &'a mut Passes,
    graph: &'a mut Graph,
    sheet: &'a Sheet,
    emoji: &'a Emojis,
    target: Image,
    size: PixelSize,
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
        self.passes.add_list(
            self.graph,
            ListRequest {
                label: layer.label,
                shader: if layer.united {
                    Shader::LettersUnited
                } else {
                    Shader::Letters
                },
                target,
                load: Load::Keep,
                inputs: vec![input],
                count: shapes.len(),
                parameters,
            },
        )
    }
}
