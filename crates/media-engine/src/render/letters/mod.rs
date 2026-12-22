//! Титры: буквы рисует видеокарта прямо по контурам шрифта.
//!
//! Набор ([`lettering`]) считается в единицах проекта, поэтому в уменьшенном предпросмотре и в
//! готовом файле строки переносятся одинаково. Картинка титра размером с кадр: рамка, маски,
//! кадрирование и переходы работают с ним так же, как с видео.
mod emoji;
mod motion;
mod shapes;
mod sheet;
#[cfg(test)]
mod tests;

use super::{
    effects,
    fusion::Chain,
    geometry,
    passes::{self, ListRequest, PassRequest, Passes, Shader, TRANSPARENT, WORKING_FORMAT},
};
use crate::{
    error::Result,
    time::MediaTime,
    timeline::{
        PixelSize, TextAlignment, TextContent, TextFont, TextLook, TextPlacement, UnitPoses,
    },
};
use emoji::Emojis;
use gpu::{Graph, Image, Load, Purpose, Texture};
use lettering::{Alignment, Fonts, LetterStyle, Outlines, StyledRange, TextBlock, Typeset};
use shapes::{Ground, Ink, Layer, Shape};
use sheet::{Demand, Sheet};
use std::rc::Rc;

/// Поля по краям рамки: вплотную к краю экрана текст плохо читается.
pub(crate) const SAFE_MARGIN: f64 = 0.05;
/// Низ субтитра в долях высоты кадра.
const SUBTITLE_BOTTOM: f64 = 1.0 - SAFE_MARGIN * 1.5;
/// Сколько наборов, листов и готовых картинок помнить.
const CACHE_LIMIT: usize = 32;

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
    [f64::from(frame.width) * SAFE_MARGIN, top]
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
        width: (f64::from(frame.width) * (1.0 - 2.0 * SAFE_MARGIN)).max(1.0) as f32,
    }
}

/// Последние `CACHE_LIMIT` значений. Искать приходится по дробным числам, поэтому список, а не
/// таблица.
struct Recent<K, V>(Vec<(K, V)>);

impl<K, V> Default for Recent<K, V> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

impl<K: PartialEq, V> Recent<K, V> {
    fn find(&mut self, wanted: impl Fn(&K) -> bool) -> Option<&mut V> {
        let index = self.0.iter().position(|(key, _)| wanted(key))?;
        // Нужное сейчас уходит в конец: с начала забывается самое давнее.
        let entry = self.0.remove(index);
        self.0.push(entry);
        self.0.last_mut().map(|(_, value)| value)
    }

    fn remember(&mut self, key: K, value: V) {
        if self.0.len() >= CACHE_LIMIT {
            self.0.remove(0);
        }
        self.0.push((key, value));
    }
}

/// Всё, от чего зависит готовая картинка.
#[derive(Clone, Debug, PartialEq)]
struct PictureKey {
    block: TextBlock,
    colors: Vec<Option<crate::timeline::Rgba>>,
    placement: TextPlacement,
    look: TextLook,
    poses: Vec<UnitPoses>,
    frame: PixelSize,
    size: PixelSize,
}

/// Наборы, листы и картинки титров.
#[derive(Default)]
pub(super) struct TextCache {
    outlines: Outlines,
    emoji: Emojis,
    sets: Recent<TextBlock, Rc<Typeset>>,
    sheets: Recent<(TextBlock, [f32; 2]), Option<Rc<Sheet>>>,
    /// Текстура появляется со второго раза: титр, который меняется каждый кадр, её не копит.
    pictures: Recent<PictureKey, Option<Texture>>,
    /// С каким набором шрифтов это сделано.
    fonts: u64,
}

/// Готовый титр: картинка с кадр проекта и число её пикселей на единицу проекта.
pub(super) struct TextPicture {
    pub(super) image: Image,
    pub(super) size: PixelSize,
    pub(super) pixels_per_unit: f64,
}

impl TextCache {
    /// Забывает всё, что лежит в видеопамяти.
    pub(super) fn clear(&mut self) {
        self.sheets = Recent::default();
        self.pictures = Recent::default();
        self.emoji = Emojis::default();
    }

    pub(super) fn picture(
        &mut self,
        passes: &mut Passes,
        graph: &mut Graph,
        content: &TextContent,
        at: MediaTime,
        frame: PixelSize,
        raster: (PixelSize, f64),
    ) -> Result<TextPicture> {
        let (size, pixels_per_unit) = raster;
        let ready = |image| TextPicture {
            image,
            size,
            pixels_per_unit,
        };
        let fonts = Fonts::shared().generation();
        if self.fonts != fonts {
            // Шрифт, которого не было, мог появиться: замена больше не нужна.
            self.sets = Recent::default();
            self.clear();
            self.fonts = fonts;
        }
        let look = *content.look.at(at);
        let block = text_block(content, &look, frame);
        let set = self.set(&block);
        let motion = content.motion.as_deref();
        let key = PictureKey {
            block,
            colors: content.parts.iter().map(|part| part.color).collect(),
            placement: content.placement,
            look,
            poses: motion.map_or_else(Vec::new, |motion| motion.poses_at(at, &motion::count(&set))),
            frame,
            size,
        };
        let known = self.pictures.find(|known| *known == key).cloned();
        if let Some(Some(texture)) = known {
            return Ok(ready(graph.external(&texture)));
        }
        let demand = Demand {
            pixels_per_unit: pixels_per_unit as f32,
            // Мягкий край уходит от буквы на половину своей ширины.
            reach: shapes::reach(&look)
                + motion.map_or(0.0, |motion| motion.most_blur(at).max(0.0) as f32) / 2.0,
        };
        let sheet = self.sheet(passes, graph, &key.block, &set, demand.stepped())?;
        let ground = Ground {
            origin: text_origin(content, &set, frame).map(|side| side as f32),
            pixels_per_unit: pixels_per_unit as f32,
        };
        let target = if known.is_some() {
            let texture =
                passes
                    .gpu()
                    .create_texture(Purpose::Picture, size.into(), WORKING_FORMAT)?;
            let image = graph.external(&texture);
            if let Some(place) = self.pictures.find(|known| *known == key) {
                *place = Some(texture);
            }
            image
        } else {
            self.pictures.remember(key.clone(), None);
            passes::canvas(graph, size)
        };
        graph.clear(target, TRANSPARENT);
        let emoji = self.emoji.of(passes.gpu(), &set)?;
        let ink = Ink {
            sheet: sheet.as_deref(),
            pictures: &emoji,
        };
        let layers = shapes::layers(content, &key.look, &key.poses, &set, &ink, &ground);
        let mut easel = Easel {
            passes,
            graph,
            sheet: sheet.as_deref(),
            emoji: &self.emoji,
            target,
            size,
        };
        for (index, layer) in layers.iter().enumerate() {
            easel.lay(layer, index == 0)?;
        }
        Ok(ready(target))
    }

    fn set(&mut self, block: &TextBlock) -> Rc<Typeset> {
        if let Some(set) = self.sets.find(|known| known == block) {
            return set.clone();
        }
        let set = Rc::new(Fonts::shared().typeset(block));
        self.sets.remember(block.clone(), set.clone());
        set
    }

    fn sheet(
        &mut self,
        passes: &mut Passes,
        graph: &mut Graph,
        block: &TextBlock,
        set: &Typeset,
        demand: Demand,
    ) -> Result<Option<Rc<Sheet>>> {
        let wanted = [demand.pixels_per_unit, demand.reach];
        let known = self
            .sheets
            .find(|(known, demand)| known == block && *demand == wanted);
        if let Some(sheet) = known {
            return Ok(sheet.clone());
        }
        let sheet = Sheet::draw(passes, graph, &mut self.outlines, set, demand)?.map(Rc::new);
        self.sheets.remember((block.clone(), wanted), sheet.clone());
        Ok(sheet)
    }
}

/// Размывать сильнее в полном размере незачем: на холсте поменьше вид тот же, а работы меньше.
const MAX_BLUR_PIXELS: f32 = 12.0;

/// Холст титра и всё, чем на нём рисуют.
struct Easel<'a> {
    passes: &'a mut Passes,
    graph: &'a mut Graph,
    sheet: Option<&'a Sheet>,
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
        let mut shrink = 1;
        while layer.blur / shrink as f32 > MAX_BLUR_PIXELS {
            shrink *= 2;
        }
        let size = PixelSize {
            width: self.size.width.div_ceil(shrink),
            height: self.size.height.div_ceil(shrink),
        };
        let canvas = passes::canvas(self.graph, size);
        self.graph.clear(canvas, TRANSPARENT);
        self.draw(layer, canvas)?;
        let mut chain = Chain::over(canvas, size);
        if blurred {
            for step in effects::blur(size, f64::from(layer.blur) / f64::from(shrink)) {
                chain.push(self.passes, self.graph, step)?;
            }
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
            let (input, input_size) = match self.sheet {
                Some(sheet) => (sheet.image(self.graph), sheet.size),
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
                input: Some(input),
                count: shapes.len(),
                parameters,
            },
        )
    }
}
