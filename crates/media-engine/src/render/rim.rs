//! Края кадра, достроенные из соседних: как их свет ложится в ролик и как потом встаёт вокруг кадра.
use super::{
    Assembly, FrameRenderer,
    colour::{Picture, Space},
    fusion::Chain,
    passes::{EMPTY_SLOTS, PassRequest, Passes, Shader, TRANSPARENT, canvas},
    readers::Reading,
    source::SourcePicture,
};
use crate::{
    decode::stream::Footage,
    error::Result,
    steady::RIM_MARGIN,
    time::MediaTime,
    timeline::{PixelSize, VisualClip},
};
use color::Profile;
use gpu::{Format, Graph, Load, Purpose, Texture};
use std::path::Path;

/// На какой ширине кадр переходит в достроенное, в ширинах картинки. Соседи заходят под кадр чуть
/// дальше, поэтому переход всегда идёт между двумя настоящими картинками.
const BLEND: f64 = 0.012;

/// Кривая, которой свет укладывается в ролик.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Ladder {
    /// Самый яркий свет в шкале глаза.
    pub(crate) white: f64,
    pub(crate) bend: f64,
}

impl Ladder {
    /// Обычное видео ложится как есть.
    const SCREEN: Self = Self {
        white: 1.0,
        bend: 1.0,
    };
    /// HDR и съёмка в Log: в 469 раз ярче белого листа у LogC4 — это 13 в шкале глаза. Корень
    /// отдаёт больше чисел теням, где глаз видит ступеньки.
    const BRIGHT: Self = Self {
        white: 13.0,
        bend: 0.5,
    };
}

impl FrameRenderer {
    /// Кадр файла, уложенный для ролика: без сжатия светов и до всякой обработки.
    pub(super) fn coded_picture(
        &mut self,
        clip: &[u64],
        file: &Path,
        profile: Option<Profile>,
        at: MediaTime,
        reading: Reading,
        size: PixelSize,
    ) -> Result<Option<(Texture, Ladder)>> {
        let Some((source, _)) = self.source_picture(clip, file, at, reading)? else {
            return Ok(None);
        };
        let source = source.recorded_as(profile);
        let ladder = if source.is_screen_signal() {
            Ladder::SCREEN
        } else {
            Ladder::BRIGHT
        };
        let mut graph = Graph::default();
        let mut chain = Chain::from_source(source.develop(&mut graph, size), size, source.tone());
        let picture = chain.settle_as(&mut self.passes, &mut graph, Space::Grade)?;
        let gpu = self.passes.gpu().clone();
        let coded = gpu.create_texture(Purpose::Canvas, size.into(), Format::Rgba16Float)?;
        let mut slots = EMPTY_SLOTS;
        slots[0] = [ladder.white as f32, ladder.bend as f32, 0.0, 0.0];
        let target = graph.external(&coded);
        self.passes.add(
            &mut graph,
            PassRequest {
                label: "Edge source",
                shader: Shader::RimCode,
                target,
                load: Load::Clear(TRANSPARENT),
                first: picture.image,
                second: None,
                slots: &slots,
            },
        )?;
        graph.run(&gpu, &mut self.canvases, |_| {})?;
        Ok(Some((coded, ladder)))
    }
}

/// Читатель краёв стоит рядом с читателем клипа: номера клипов до таких чисел не доходят. Куски
/// чередуются, поэтому следующий открывается, пока прежний ещё показан.
const RIM_READERS: [u64; 2] = [u64::MAX, u64::MAX - 1];

impl FrameRenderer {
    /// Края кадра, который начался в момент файла `from`. Ролик могли удалить вместе с кешем: тогда
    /// кадр рисуется без них, а тот, кто их готовит, сделает их снова.
    pub(super) fn rim_picture(
        &mut self,
        assembly: &Assembly<'_>,
        clip: &VisualClip,
        from: MediaTime,
        blended: bool,
    ) -> Option<SourcePicture> {
        let frame = clip.steady.as_ref()?.frame_at(from)?;
        let rim = frame.rim.as_ref()?;
        let mut path = assembly.path_to(clip.id);
        path.push(RIM_READERS[rim.part as usize % RIM_READERS.len()]);
        let reading = Reading {
            backward: false,
            blended,
            footage: Footage::Prepared,
        };
        match self.source_picture(&path, &rim.film, rim.moment, reading) {
            Ok(picture) => picture.map(|(picture, _)| picture),
            Err(error) => {
                if self.lost_rims.insert(rim.film.to_path_buf()) {
                    eprintln!("Края кадра не показаны: {error}");
                }
                None
            }
        }
    }
}

/// Холст с кадром посередине и достроенными краями вокруг.
pub(super) struct Around {
    pub(super) picture: Picture,
    /// Во сколько раз холст шире и выше кадра.
    pub(super) growth: [f64; 2],
}

/// Ставит кадр размера `size` посреди краёв. `picture` — свет в шкале глаза.
pub(super) fn surround(
    passes: &mut Passes,
    graph: &mut Graph,
    picture: Picture,
    size: PixelSize,
    rim: &SourcePicture,
    ladder: Ladder,
) -> Result<Around> {
    // Поля кратны точкам кадра: он ложится на холст ровно, без пересчёта.
    let margin = |side: u32| (f64::from(side) * RIM_MARGIN).floor() as u32;
    let larger = PixelSize {
        width: size.width + 2 * margin(size.width),
        height: size.height + 2 * margin(size.height),
    };
    let own = rim.display_size();
    let film_size = PixelSize {
        width: own.0.round().max(1.0) as u32,
        height: own.1.round().max(1.0) as u32,
    };
    let film = Chain::from_source(rim.develop(graph, film_size), film_size, rim.tone()).settle_as(
        passes,
        graph,
        Space::Grade,
    )?;
    let target = canvas(graph, larger);
    let sides = [size.width, size.height].map(f64::from);
    let whole = [larger.width, larger.height].map(f64::from);
    let mut slots = EMPTY_SLOTS;
    let numbers = [ladder.white, ladder.bend, BLEND, sides[1] / sides[0]];
    slots[0] = numbers.map(|number| number as f32);
    slots[1] = [whole[0], whole[1], sides[0], sides[1]].map(|number| number as f32);
    slots[2][0] = (1.0 + 2.0 * RIM_MARGIN) as f32;
    passes.add(
        graph,
        PassRequest {
            label: "Edges",
            shader: Shader::RimAround,
            target,
            load: Load::Clear(TRANSPARENT),
            first: picture.image,
            second: Some(film.image),
            slots: &slots,
        },
    )?;
    Ok(Around {
        picture: Picture {
            image: target,
            ..picture
        },
        growth: [0, 1].map(|axis| whole[axis] / sides[axis]),
    })
}
