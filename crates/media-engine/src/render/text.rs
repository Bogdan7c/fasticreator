//! Титры. FFmpeg (`drawtext`) рисует буквы один раз, дальше титр живёт в видеопамяти
//! и двигается, вращается и тает так же, как видео.
use super::{source::SourcePicture, text_wrap::LineWrapper};
use crate::{
    error::{EngineError, Result},
    ff::graph::{FilterGraph, Pulled},
    gpu::GpuContext,
    timeline::{PixelSize, TextAlignment, TextContent, TextPlacement},
};
use std::collections::HashMap;

/// Поля по краям рамки: вплотную к краю экрана текст плохо читается.
const SAFE_MARGIN: f64 = 0.05;
/// Сколько разных картинок с текстом помнить. При превышении кэш начинается заново.
const CACHE_LIMIT: usize = 64;

#[derive(Clone, PartialEq, Eq, Hash)]
struct TextKey {
    text: String,
    /// Кегль в сотых долях пикселя готовой картинки.
    font_size: u64,
    color: [u8; 4],
    alignment: &'static str,
    at_bottom: bool,
    size: PixelSize,
}

#[derive(Default)]
pub(super) struct TextCache {
    pictures: HashMap<TextKey, SourcePicture>,
    wrapper: LineWrapper,
}

impl TextCache {
    /// Картинка титра размера `size`; `pixels_per_unit` переводит кегль проекта в пиксели.
    pub(super) fn picture(
        &mut self,
        gpu: &GpuContext,
        content: &TextContent,
        size: PixelSize,
        pixels_per_unit: f64,
    ) -> Result<SourcePicture> {
        let color = content.color;
        let key = TextKey {
            text: content.text.clone(),
            font_size: (content.font_size * pixels_per_unit * 100.0).max(100.0) as u64,
            color: [color.red, color.green, color.blue, color.alpha],
            alignment: match content.alignment {
                TextAlignment::Left => "L",
                TextAlignment::Center => "C",
                TextAlignment::Right => "R",
            },
            at_bottom: content.placement == TextPlacement::Bottom,
            size,
        };
        if let Some(picture) = self.pictures.get(&key) {
            return Ok(picture.clone());
        }
        // Меряем в единицах проекта, а не в пикселях картинки: в уменьшенном предпросмотре
        // и в готовом файле строки обязаны переноситься в одних и тех же местах.
        let line_width = f64::from(size.width) / pixels_per_unit * (1.0 - 2.0 * SAFE_MARGIN);
        let lines = self.wrapper.wrap(
            &content.text,
            content.font_size,
            (line_width.round() as u32).max(1),
        )?;
        let picture = SourcePicture::from_rgba(gpu, &rasterize(&key, &lines)?);
        if self.pictures.len() >= CACHE_LIMIT {
            self.pictures.clear();
        }
        self.pictures.insert(key, picture.clone());
        Ok(picture)
    }
}

fn rasterize(key: &TextKey, lines: &str) -> Result<ffmpeg_next::frame::Video> {
    let PixelSize { width, height } = key.size;
    let [red, green, blue, alpha] = key.color;
    let rgb = format!("0x{red:02x}{green:02x}{blue:02x}");
    let margin = (f64::from(width) * SAFE_MARGIN) as u32;
    let mut graph = FilterGraph::new()?;
    // Фон того же цвета, что и буквы, но прозрачный: сглаженные края не темнеют.
    let background = graph.add(
        "color",
        &[
            ("color", format!("{rgb}@0")),
            ("size", format!("{width}x{height}")),
        ],
    )?;
    let rgba = graph.add("format", &[("pix_fmts", "rgba".into())])?;
    let letters = graph.add(
        "drawtext",
        &[
            ("text", lines.to_owned()),
            // Текст пользователя выводится как есть, без подстановок FFmpeg.
            ("expansion", "none".into()),
            ("fontsize", format!("{:.2}", key.font_size as f64 / 100.0)),
            (
                "fontcolor",
                format!("{rgb}@{:.4}", f64::from(alpha) / 255.0),
            ),
            ("text_align", key.alignment.into()),
            ("boxw", (width - 2 * margin).to_string()),
            ("x", margin.to_string()),
            (
                "y",
                if key.at_bottom {
                    format!("h*{}-text_h", 1.0 - SAFE_MARGIN * 1.5)
                } else {
                    "(h-text_h)/2".into()
                },
            ),
        ],
    )?;
    let output = graph.add("buffersink", &[])?;
    graph.link(background, rgba, 0)?;
    graph.link(rgba, letters, 0)?;
    graph.link(letters, output, 0)?;
    graph.configure()?;
    match graph.pull_video(output)? {
        Pulled::Frame(frame) => Ok(frame),
        Pulled::NeedsInput | Pulled::Finished => {
            Err(EngineError::filter("drawtext", "титр не нарисован"))
        }
    }
}
