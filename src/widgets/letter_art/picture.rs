//! Приблизительный вид стиля на плитке: те же слои, что рисует видеокарта, но маленькие.
use crate::model::text::{PlateShape, SpokenShape, TextColor, TextLayer, TextStyle};
use egui::{Color32, ColorImage};
use lettering::{
    Alignment, Coverage, Fonts, LetterStyle, Outlines, Rect, Room, TextBlock, Typeset,
};

/// Кегль относительно ширины плитки.
const LETTERS: f32 = 0.2;
/// Какую долю ширины плитки вправе занять образец.
const WIDEST_SAMPLE: f32 = 0.86;
/// Не уже этого обводка на плитке: тоньше её просто не видно.
const THINNEST_OUTLINE: f32 = 0.8;
/// Свечение набирает яркость быстрее, чем размытие её теряет.
const GLOW_GAIN: f32 = 2.2;
/// Плитка не показывает размытие шире этой доли своей высоты: от него осталась бы пустота.
const WIDEST_BLUR: f32 = 0.25;

/// Картинка с прозрачностью, цвета уже умножены на неё.
struct Canvas {
    size: [usize; 2],
    pixels: Vec<[f32; 4]>,
}

impl Canvas {
    /// Кладёт поверх цвет, взятый для каждого пикселя, с покрытием `mask`.
    fn fill(&mut self, mask: &[f32], color: impl Fn(f32, f32) -> [f32; 4]) {
        let width = self.size[0];
        for (index, (pixel, level)) in self.pixels.iter_mut().zip(mask).enumerate() {
            if *level <= 0.0 {
                continue;
            }
            let (x, y) = ((index % width) as f32 + 0.5, (index / width) as f32 + 0.5);
            let [red, green, blue, alpha] = color(x, y);
            let alpha = alpha * level.min(1.0);
            let above = [red * alpha, green * alpha, blue * alpha, alpha];
            for (under, above) in pixel.iter_mut().zip(above) {
                *under = above + *under * (1.0 - alpha);
            }
        }
    }

    fn finish(self) -> ColorImage {
        let pixels = self.pixels.iter().map(|pixel| {
            let [red, green, blue, alpha] = pixel.map(|part| (part * 255.0).round() as u8);
            Color32::from_rgba_premultiplied(red, green, blue, alpha)
        });
        ColorImage::new(self.size, pixels.collect())
    }
}

fn parts(color: TextColor) -> [f32; 4] {
    [color.red(), color.green(), color.blue(), color.alpha()]
        .map(|part| f32::from(part) / f32::from(u8::MAX))
}

pub(super) fn style_image(
    outlines: &mut Outlines,
    style: &TextStyle,
    sample: &str,
    [width, height]: [usize; 2],
) -> ColorImage {
    let format = &style.format;
    let typeset = |letters: f32, width: f32| {
        Fonts::shared().typeset(&TextBlock {
            text: sample.to_owned(),
            style: LetterStyle {
                family: format.font.family.clone(),
                weight: format.font.weight,
                italic: format.font.italic,
                size: letters,
                spacing: format.letter_spacing / 100.0 * letters,
            },
            parts: Vec::new(),
            alignment: Alignment::Center,
            line_spacing: format.line_spacing / 100.0,
            room: Room::Wrap(width),
            digits: Default::default(),
        })
    };
    // Широкий набор уменьшается, чтобы встать в плитку одной строкой.
    let wanted = width as f32 * LETTERS;
    let natural = typeset(wanted, f32::MAX.sqrt())
        .bounds()
        .unwrap_or_default();
    let fits = (width as f32 * WIDEST_SAMPLE / natural.width().max(1.0)).min(1.0);
    let letters = wanted * fits;
    let share = |percent: f32| percent / 100.0 * letters;
    let set = typeset(letters, width as f32);
    let top = (height as f32 - set.height()) / 2.0;
    let shot = Coverage::of(&set, outlines, (width, height), 1.0, [0.0, top]);
    let mask = &shot.levels;
    let blur =
        |mask: &[f32], radius: f32| blurred(mask, width, radius.min(height as f32 * WIDEST_BLUR));
    let mut canvas = Canvas {
        size: [width, height],
        pixels: vec![[0.0; 4]; width * height],
    };
    let look = &style.look;
    let layer = |layer| look.is_on(layer);
    if layer(TextLayer::Plate) {
        let plates = plates(&set, look.plate.shape, share(look.plate.padding), top);
        let color = parts(look.plate.color);
        canvas.fill(
            &plate_mask(&plates, look.plate.roundness / 100.0, [width, height]),
            |_, _| color,
        );
    }
    if layer(TextLayer::Shadow) {
        let turn = look.shadow.angle.to_radians();
        let away = share(look.shadow.distance);
        let moved = shifted(mask, width, [turn.cos() * away, turn.sin() * away]);
        let color = parts(look.shadow.color);
        canvas.fill(&blur(&moved, share(look.shadow.blur)), |_, _| color);
    }
    if layer(TextLayer::Glow) {
        let mut glow = blur(mask, share(look.glow.radius) / 2.0);
        glow.iter_mut().for_each(|level| *level *= GLOW_GAIN);
        let color = parts(look.glow.color);
        canvas.fill(&glow, |_, _| color);
    }
    if layer(TextLayer::Outline) {
        let color = parts(look.outline.color);
        let thickness = share(look.outline.width).max(THINNEST_OUTLINE);
        canvas.fill(&grown(mask, width, thickness), |_, _| color);
    }
    let first = parts(look.color);
    let second = if layer(TextLayer::Gradient) {
        parts(look.gradient.color)
    } else {
        first
    };
    // Плитка неподвижна, поэтому выделено одно слово образца.
    let spoken = layer(TextLayer::Spoken).then(|| spoken_place(&set, look.spoken.shape, top));
    let spoken_color = parts(look.spoken.color);
    if let Some(place) = spoken.filter(|_| look.spoken.shape == SpokenShape::Plate) {
        let plate = [padded(place, share(look.spoken.padding))];
        let mask = plate_mask(&plate, look.spoken.roundness / 100.0, [width, height]);
        canvas.fill(&mask, |_, _| spoken_color);
    }
    let bounds = set.bounds().unwrap_or_default();
    let turn = look.gradient.angle.to_radians();
    let (dx, dy) = (turn.cos(), turn.sin());
    let reach = ((bounds.width() * dx).abs() + (bounds.height() * dy).abs()).max(1.0);
    let middle = [
        (bounds.left + bounds.right) / 2.0,
        (bounds.top + bounds.bottom) / 2.0 + top,
    ];
    let is_painted = |x: f32| {
        look.spoken.shape != SpokenShape::Plate
            && spoken.is_some_and(|place| (place.left..place.right).contains(&x))
    };
    let fill = |x: f32, y: f32| {
        if is_painted(x) {
            return spoken_color;
        }
        let along = ((x - middle[0]) * dx + (y - middle[1]) * dy) / reach + 0.5;
        let along = along.clamp(0.0, 1.0);
        std::array::from_fn(|part| first[part] + (second[part] - first[part]) * along)
    };
    if look.blur > 0.0 {
        canvas.fill(&blur(mask, share(look.blur)), fill);
    } else {
        canvas.fill(mask, fill);
    }
    canvas.finish()
}

/// Прямоугольники подложки в пикселях картинки.
fn plates(set: &Typeset, shape: PlateShape, padding: f32, top: f32) -> Vec<Rect> {
    let bare = bare_plates(set, shape);
    let on_tile = bare.into_iter().map(|place| lowered(place, top));
    on_tile.map(|place| padded(place, padding)).collect()
}

/// Место выделенного слова: сказанное тянется от начала, прочее выделение стоит на последнем
/// слове.
fn spoken_place(set: &Typeset, shape: SpokenShape, top: f32) -> Rect {
    let words = bare_plates(set, PlateShape::Word);
    let word = match shape {
        SpokenShape::Said => words.first(),
        SpokenShape::Letters | SpokenShape::Plate => words.last(),
    };
    lowered(word.copied().unwrap_or_default(), top)
}

/// Строка набора на своём месте в плитке.
fn lowered(place: Rect, top: f32) -> Rect {
    Rect {
        top: place.top + top,
        bottom: place.bottom + top,
        ..place
    }
}

fn padded(place: Rect, padding: f32) -> Rect {
    Rect {
        left: place.left - padding,
        top: place.top - padding / 2.0,
        right: place.right + padding,
        bottom: place.bottom + padding / 2.0,
    }
}

/// Подложки без полей, в координатах набора.
fn bare_plates(set: &Typeset, shape: PlateShape) -> Vec<Rect> {
    match shape {
        PlateShape::Block => set.bounds().into_iter().collect(),
        PlateShape::Line => set.lines.iter().map(|line| line.bounds).collect(),
        PlateShape::Word => (0..set.word_count)
            .filter_map(|word| {
                let glyphs = set.glyphs.iter().filter(|glyph| glyph.word == word);
                glyphs
                    .map(|glyph| Rect {
                        left: glyph.left,
                        right: glyph.right,
                        ..set.lines[glyph.line].bounds
                    })
                    .reduce(|all, next| Rect {
                        left: all.left.min(next.left),
                        right: all.right.max(next.right),
                        ..all
                    })
            })
            .collect(),
    }
}

fn plate_mask(plates: &[Rect], roundness: f32, [width, height]: [usize; 2]) -> Vec<f32> {
    let level = |x: f32, y: f32| {
        plates
            .iter()
            .map(|place| {
                let half = [place.width() / 2.0, place.height() / 2.0];
                let radius = roundness * half[0].min(half[1]);
                // Расстояние до скруглённого прямоугольника: внутри отрицательное.
                let from = |at: f32, low: f32, half: f32| (at - low - half).abs() - half + radius;
                let (dx, dy) = (from(x, place.left, half[0]), from(y, place.top, half[1]));
                let outside = dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - radius;
                (0.5 - outside).clamp(0.0, 1.0)
            })
            .fold(0.0, f32::max)
    };
    (0..width * height)
        .map(|index| level((index % width) as f32 + 0.5, (index / width) as f32 + 0.5))
        .collect()
}

fn shifted(mask: &[f32], width: usize, by: [f32; 2]) -> Vec<f32> {
    let height = mask.len() / width;
    let [dx, dy] = by.map(|part| part.round() as isize);
    let at = |x: isize, y: isize| {
        let inside = (0..width as isize).contains(&x) && (0..height as isize).contains(&y);
        if inside {
            mask[y as usize * width + x as usize]
        } else {
            0.0
        }
    };
    (0..mask.len())
        .map(|index| {
            let (x, y) = ((index % width) as isize, (index / width) as isize);
            at(x - dx, y - dy)
        })
        .collect()
}

/// Буквы, ставшие толще на `by` пикселей во все стороны.
fn grown(mask: &[f32], width: usize, by: f32) -> Vec<f32> {
    let reach = by.ceil() as isize;
    let mut result = mask.to_vec();
    for dy in -reach..=reach {
        for dx in -reach..=reach {
            let share = (by + 0.5 - (dx as f32).hypot(dy as f32)).clamp(0.0, 1.0);
            if share > 0.0 {
                let moved = shifted(mask, width, [dx as f32, dy as f32]);
                for (level, near) in result.iter_mut().zip(moved) {
                    *level = level.max(near * share);
                }
            }
        }
    }
    result
}

/// Три прохода средним по строкам и столбцам: на глаз не отличить от гауссова размытия.
fn blurred(mask: &[f32], width: usize, radius: f32) -> Vec<f32> {
    let half = (radius / 2.0).round() as usize;
    let mut levels = mask.to_vec();
    if half == 0 {
        return levels;
    }
    let height = mask.len() / width;
    for _ in 0..3 {
        for row in 0..height {
            average(&mut levels, row * width, 1, width, half);
        }
        for column in 0..width {
            average(&mut levels, column, width, height, half);
        }
    }
    levels
}

/// Скользящее среднее вдоль строки или столбца; за краем картинки пусто.
fn average(levels: &mut [f32], start: usize, step: usize, count: usize, half: usize) {
    let line: Vec<f32> = (0..count).map(|at| levels[start + at * step]).collect();
    let mut sum: f32 = line.iter().take(half).sum();
    for at in 0..count {
        sum += line.get(at + half).copied().unwrap_or(0.0);
        if let Some(gone) = at.checked_sub(half + 1) {
            sum -= line[gone];
        }
        levels[start + at * step] = (sum / (2 * half + 1) as f32).max(0.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::text::ready_templates;

    const SIZE: [usize; 2] = [120, 60];

    fn image(style: &TextStyle) -> ColorImage {
        style_image(&mut Outlines::default(), style, "My title", SIZE)
    }

    #[test]
    fn every_ready_style_looks_different_on_its_tile() {
        // У стилей с одинаковым видом различается только движение, а на плитке его не видно.
        let mut seen: Vec<(TextStyle, ColorImage)> = Vec::new();
        for template in ready_templates() {
            let shot = image(&template.style);
            assert!(shot.pixels.iter().any(|pixel| pixel.a() > 200));
            for (style, other) in &seen {
                assert_eq!(
                    *style == template.style,
                    *other == shot,
                    "{}",
                    template.name
                );
            }
            seen.push((template.style, shot));
        }
    }

    #[test]
    fn blur_keeps_the_amount_of_light() {
        let mut mask = vec![0.0; 40 * 40];
        mask[20 * 40 + 20] = 1.0;
        let soft = blurred(&mask, 40, 6.0);
        assert!((soft.iter().sum::<f32>() - 1.0).abs() < 1e-3);
        assert!(soft[20 * 40 + 20] < 0.1);
    }
}
