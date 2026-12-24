//! Выправленный кадр: картинка файла сдвигается, поворачивается и гнётся по сетке раньше эффектов и
//! масок, поэтому для всего остального она такая и была снята.
use super::{
    colour::{Picture, Space},
    fusion::Chain,
    geometry::shader_rows,
    passes::{EMPTY_SLOTS, PassRequest, Passes, Shader, TRANSPARENT, canvas},
    rim::surround,
    source::SourcePicture,
};
use crate::{
    error::Result,
    steady::{COLUMNS, MOST_BEND, ROWS, Steadied, SteadyFrame},
    timeline::PixelSize,
};
use gpu::{Format, Gpu, Graph, Load, Purpose, Size, Texture};

/// Проявляет кадр и сразу выправляет его. `size` — размер готовой картинки, `rim` — достроенные
/// края этого же кадра, если они есть.
pub(super) fn develop(
    passes: &mut Passes,
    graph: &mut Graph,
    source: &SourcePicture,
    steadied: &Steadied,
    rim: Option<&SourcePicture>,
    size: PixelSize,
) -> Result<Chain> {
    let from_source = |graph: &mut Graph, size| {
        Chain::from_source(source.develop(graph, size), size, source.tone())
    };
    let Some(frame) = steadied.frame_at(source.from()) else {
        return Ok(from_source(graph, size));
    };
    // Приближённую картинку проявляем крупнее: подробности в файле есть.
    let larger = closer(size, source.display_size(), steadied.zoom());
    // Шкала глаза: в свете резкость оставила бы тёмную кайму вокруг ярких мест.
    let picture = from_source(graph, larger).settle_as(passes, graph, Space::Grade)?;
    let edges = rim.zip(frame.rim.as_ref());
    let (picture, growth) = match edges {
        Some((rim, about)) => {
            let around = surround(passes, graph, picture, larger, rim, about.ladder)?;
            (around.picture, around.growth)
        }
        None => (picture, [1.0; 2]),
    };
    let table = bends_texture(passes.gpu(), frame)?;
    let second = Some(graph.external(&table));
    let target = canvas(graph, size);
    let mut slots = EMPTY_SLOTS;
    // Кадр, сжатый в точку, выправить нельзя; путь такого не строит.
    if let Some(back) = frame.turn.back() {
        slots[..3].copy_from_slice(&shader_rows(&back.projection()));
    }
    let aspect = steadied.aspect();
    slots[3] = [aspect, MOST_BEND, growth[0], growth[1]].map(|number| number as f32);
    let request = PassRequest {
        label: "Steady",
        shader: Shader::Steady,
        target,
        load: Load::Clear(TRANSPARENT),
        first: picture.image,
        second,
        slots: &slots,
    };
    passes.add(graph, request)?;
    let steady = Picture {
        image: target,
        ..picture
    };
    Ok(Chain::over(steady, size))
}

/// Размер, в котором проявить приближённую картинку. Крупнее исходника подробностей нет.
fn closer(size: PixelSize, source: (f64, f64), zoom: f64) -> PixelSize {
    let width = f64::from(size.width.max(1));
    let growth = zoom.min(source.0 / width).max(1.0);
    PixelSize {
        width: (width * growth).round() as u32,
        height: (f64::from(size.height) * growth).round() as u32,
    }
}

/// Изгибы узлов картой: ноль стоит посередине шкалы.
fn bends_texture(gpu: &Gpu, frame: &SteadyFrame) -> Result<Texture> {
    let side = Size {
        width: COLUMNS as u32,
        height: ROWS as u32,
    };
    let code = |bend: f32| {
        let share = (f64::from(bend) / MOST_BEND).clamp(-1.0, 1.0);
        // Середина шкалы — целое число, и ровный узел остаётся ровным.
        (32767.0 + share * 32767.0).round() as u16
    };
    let nodes = frame.bends.iter();
    let bytes: Vec<u8> = nodes
        .flat_map(|[x, y]| [code(*x), code(*y), 0, 0])
        .flat_map(u16::to_le_bytes)
        .collect();
    Ok(gpu.upload_texture(Purpose::Table, side, Format::Rgba16, &bytes, COLUMNS * 8)?)
}
