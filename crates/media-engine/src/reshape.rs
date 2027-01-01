//! Монтаж в файле других пропорций.
//!
//! Картинку при этом не сплющивают: монтаж целиком становится одним слоем на холсте нужной формы. Поэтому
//! всё, что лежало за краем кадра, за ним и остаётся.
use crate::{
    time::{MediaRange, MediaTime},
    timeline::{
        BlendMode, Effects, Material, MediaSegment, Moment, PixelSize, StyleSource, Timeline,
        VisualClip, VisualContent, VisualStyle, VisualTrack,
    },
};
use std::sync::Arc;

/// Чем занять место, когда пропорции разные.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SpareSpace {
    /// Кадр виден целиком, по краям чёрные полосы.
    #[default]
    Bars,
    /// Кадр закрывает файл целиком, лишнее обрезано.
    Crop,
}

/// Слой, который стоит на месте.
#[derive(Debug)]
struct Still(VisualStyle);

impl StyleSource for Still {
    fn visual_at(&self, _: Moment<'_>) -> VisualStyle {
        self.0
    }

    fn gain_at(&self, _: MediaTime) -> f32 {
        1.0
    }
}

/// Чётные стороны файла дают расхождение до пикселя: это ещё те же пропорции.
const SAME_SHAPE: f64 = 1.0;

impl Timeline {
    /// Этот же монтаж для файла размером `output`.
    #[must_use]
    pub fn in_shape_of(self, output: PixelSize, spare: SpareSpace) -> Self {
        let sides = |size: PixelSize| (f64::from(size.width), f64::from(size.height));
        let ((width, height), (wide, tall)) = (sides(self.canvas), sides(output));
        if width <= 0.0 || height <= 0.0 || (wide * height / width - tall).abs() <= SAME_SHAPE {
            return self;
        }
        let ratios = (wide / width, tall / height);
        let scale = match spare {
            SpareSpace::Bars => ratios.0.min(ratios.1),
            SpareSpace::Crop => ratios.0.max(ratios.1),
        };
        let whole = MediaRange::new(MediaTime::ZERO, self.duration);
        let style = VisualStyle {
            scale_x: scale,
            scale_y: scale,
            ..VisualStyle::default()
        };
        let outer = Self {
            canvas: output,
            material_frame: self.canvas,
            visual_tracks: Vec::new(),
            // Звук остаётся снаружи: у вложенного монтажа его никто не слушает.
            ..self.clone()
        };
        let layer = VisualClip {
            id: 0,
            range: whole,
            content: VisualContent::Media(MediaSegment::new(
                Material::Montage(Arc::new(self)),
                MediaTime::ZERO,
            )),
            style: Arc::new(Still(style)),
            effects: Effects::default(),
            masks: Effects::default(),
            veil: None,
            pins: None,
            fall: None,
            copies: None,
            matte: None,
            steady: Default::default(),
            blend: BlendMode::Normal,
            shutter: None,
            reckoning: None,
        };
        Self {
            visual_tracks: vec![VisualTrack {
                clips: vec![layer],
                ..VisualTrack::default()
            }],
            ..outer
        }
    }
}
