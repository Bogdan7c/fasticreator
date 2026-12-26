//! Укладка слоя на холст: маска клипа и режим наложения.
use super::{
    geometry::{Placement, full_canvas_slots},
    passes::{self, EMPTY_SLOTS, PassRequest, Passes, Shader, Slots, TRANSPARENT},
};
use crate::{
    error::Result,
    timeline::{BlendMode, PixelSize},
};
use gpu::{Buffer, Graph, Image, Load};

/// Номер режима в `common.wgsl`.
pub(super) const fn blend_number(mode: BlendMode) -> f32 {
    match mode {
        BlendMode::Normal => 0.0,
        BlendMode::Darken => 1.0,
        BlendMode::Multiply => 2.0,
        BlendMode::ColorBurn => 3.0,
        BlendMode::Lighten => 4.0,
        BlendMode::Screen => 5.0,
        BlendMode::Add => 6.0,
        BlendMode::ColorDodge => 7.0,
        BlendMode::Overlay => 8.0,
        BlendMode::SoftLight => 9.0,
        BlendMode::HardLight => 10.0,
        BlendMode::Difference => 11.0,
    }
}

/// Как слой смешивается с холстом.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Blending {
    One(BlendMode),
    /// Переход между клипами с разными режимами: один плавно сменяется другим.
    Between {
        outgoing: BlendMode,
        incoming: BlendMode,
        progress: f32,
    },
}

impl Blending {
    /// Обычную укладку видеокарта делает сама, читать холст для неё не нужно.
    fn is_plain(self) -> bool {
        match self {
            Self::One(mode) => mode == BlendMode::Normal,
            Self::Between {
                outgoing, incoming, ..
            } => outgoing == BlendMode::Normal && incoming == BlendMode::Normal,
        }
    }

    /// Режим, режим, в который он переходит, и доля второго — в таком виде их ждут шейдеры.
    pub(super) fn numbers(self) -> [f32; 3] {
        match self {
            Self::One(mode) => [blend_number(mode), 0.0, 0.0],
            Self::Between {
                outgoing,
                incoming,
                progress,
            } => [blend_number(outgoing), blend_number(incoming), progress],
        }
    }

    fn slots(self) -> Slots {
        let mut slots = EMPTY_SLOTS;
        slots[0][..3].copy_from_slice(&self.numbers());
        slots
    }
}

/// Готовая картинка слоя и её место.
pub(super) struct Layer {
    pub(super) picture: Image,
    /// Маска во весь холст.
    pub(super) mask: Option<Image>,
    pub(super) slots: Slots,
    /// Поза тела, с которым слой уехал. Маски у такого слоя не бывает: она бы осталась на месте.
    ride: Option<Buffer>,
}

impl Layer {
    pub(super) fn placed(
        picture: Image,
        placement: &Placement,
        opacity: f64,
        mask: Option<Image>,
        output: PixelSize,
    ) -> Self {
        let mut slots = placement.slots(opacity);
        slots[3][1] = output.width as f32;
        slots[3][2] = output.height as f32;
        Self {
            picture,
            mask,
            slots,
            ride: None,
        }
    }

    /// Слой уехал вместе с телом, поза которого начинается в `head`.
    pub(super) fn carried(mut self, places: Buffer, head: usize, project: PixelSize) -> Self {
        let half = [project.width, project.height].map(|side| side as f32 / 2.0);
        self.slots[5] = [half[0], half[1], head as f32, 0.0];
        self.ride = Some(places);
        self
    }

    /// Холст, на котором уже нарисован один этот слой.
    pub(super) fn whole(picture: Image, output: PixelSize) -> Self {
        let mut slots = full_canvas_slots();
        slots[3][1] = output.width as f32;
        slots[3][2] = output.height as f32;
        Self {
            picture,
            mask: None,
            slots,
            ride: None,
        }
    }

    pub(super) fn with_opacity(mut self, opacity: f64) -> Self {
        self.slots[3][0] = opacity.clamp(0.0, 1.0) as f32;
        self
    }

    /// Кладёт слой на `canvas` и отдаёт холст с ним: прежний или новый.
    pub(super) fn lay(
        &self,
        passes: &mut Passes,
        graph: &mut Graph,
        canvas: Image,
        output: PixelSize,
        blending: Blending,
    ) -> Result<Image> {
        if blending.is_plain() {
            self.draw(passes, graph, canvas)?;
            return Ok(canvas);
        }
        // Режиму нужен цвет под слоем, а читать холст, в который рисуешь, нельзя.
        let layer = passes::canvas(graph, output);
        graph.clear(layer, TRANSPARENT);
        self.draw(passes, graph, layer)?;
        let mixed = passes::canvas(graph, output);
        let request = PassRequest {
            label: "Blend layer",
            shader: Shader::Blend,
            target: mixed,
            load: Load::Clear(TRANSPARENT),
            first: canvas,
            second: Some(layer),
            slots: &blending.slots(),
        };
        passes.add(graph, request)?;
        Ok(mixed)
    }

    fn draw(&self, passes: &mut Passes, graph: &mut Graph, target: Image) -> Result<()> {
        let request = PassRequest {
            label: "Place layer",
            shader: if self.ride.is_some() {
                Shader::CompositeRidden
            } else if self.mask.is_some() {
                Shader::CompositeMasked
            } else {
                Shader::Composite
            },
            target,
            load: Load::Keep,
            first: self.picture,
            second: self.mask,
            slots: &self.slots,
        };
        passes.add_carried(graph, request, self.ride.clone())
    }
}
