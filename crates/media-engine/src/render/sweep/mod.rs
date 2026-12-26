//! Смаз движения: слой, который за время кадра успел сдвинуться, выглядит снятым на камеру.
//!
//! Слой рисуется во всех местах, где он побывал, пока затвор был открыт. Эффекты, маски и
//! непрозрачность берутся на момент самого кадра: смаз — про движение, а не про смену вида.
mod pass;
mod travel;

#[cfg(test)]
mod tests;

use super::{
    Assembly, ClipPicture, FrameRenderer, Scene,
    colour::Picture,
    copies, effects,
    fusion::Chain,
    geometry::{self, Extent, MaskSpace, Placement, Stand},
    layers::Blending,
    letters::TextMoment,
    mask,
    pins::Rubber,
    posture, shape_room, title_room,
};
use crate::{
    error::Result,
    time::MediaTime,
    timeline::{
        CopiesLook, Fall, FallLook, LayerShutter, Mask, MaskAnchor, Moment, PinsSource, Posture,
        ShapeContent, TextContent, TextCount, VisualClip, VisualContent, VisualStyle,
    },
};
use gpu::Image;
use pass::{Sweeping, SweptLook, SweptRide};
use std::sync::Arc;
use travel::travel;

/// Через сколько пикселей пути ставить следующее место слоя: чаще глаз не различит.
const STEP: f64 = 1.5;
/// У титра с летящими буквами и у растущей фигуры каждое место — это заново нарисованная картинка, а
/// не одно чтение.
const REDRAWN_STEP: f64 = 2.5;
const MOST_REDRAWN_SAMPLES: usize = 48;

/// Что делал слой, пока затвор был открыт.
pub(super) struct Exposure {
    /// Моменты, в которые слой складывается; каждый — середина своей доли выдержки.
    times: Vec<MediaTime>,
    /// Движутся и сами буквы титра или края фигуры: картинка на каждом месте своя.
    redrawn: bool,
}

/// Готовый слой, которому осталось лечь на холст.
pub(super) struct Finished<'a> {
    pub(super) picture: Image,
    /// Картинка на булавках: на каждом месте она согнута по-своему.
    pub(super) rubber: Option<Rubber>,
    pub(super) extent: Extent,
    pub(super) style: &'a VisualStyle,
    /// Тот же вид, но в размере, в котором готовят картинку: копии бывают крупнее самого клипа.
    pub(super) drawn: &'a VisualStyle,
    /// Точек картинки на пиксель проекта.
    pub(super) pixels_per_unit: f64,
    pub(super) ground: &'a effects::Ground,
    /// Чего касаться накидке: маска во весь холст, если она есть.
    pub(super) canvas_mask: Option<Image>,
    pub(super) own_mask: Option<Image>,
}

/// Картинка, которую для каждого места рисуют заново.
#[derive(Clone, Copy)]
enum Redrawn<'a> {
    Title(&'a TextContent),
    Shape(&'a ShapeContent),
}

fn redrawn_content(clip: &VisualClip) -> Option<Redrawn<'_>> {
    match &clip.content {
        VisualContent::Text(content) => Some(Redrawn::Title(content)),
        VisualContent::Shape(content) => Some(Redrawn::Shape(content)),
        _ => None,
    }
}

/// Углы копий с номерами `outposts`, от середины клипа.
fn copied_points(copies: &CopiesLook, outposts: &[u32], extent: Extent) -> Vec<[f64; 2]> {
    let (width, height) = extent.laid();
    let corners = [[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]];
    let corners = corners.map(|[x, y]| [x * width / 2.0, y * height / 2.0]);
    let copies = outposts.iter().map(|index| copies.copy(*index));
    copies
        .flat_map(|copy| corners.map(|corner| copy.place(corner)))
        .collect()
}

/// Какая маска движется с клипом, а какая стоит в кадре.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MaskRide {
    WithPicture,
    /// Стоит в кадре. Сюда же попадает список, где есть и те и другие: разнять его нельзя, фигуры
    /// складываются и вычитаются по порядку.
    OnCanvas,
}

fn ride(masks: &[Mask]) -> MaskRide {
    if masks.iter().all(|mask| mask.anchor == MaskAnchor::Clip) {
        MaskRide::WithPicture
    } else {
        MaskRide::OnCanvas
    }
}

/// Быстрее этого, в пикселях проекта в секунду, клип не движется. `None` — физика его не ведёт.
fn flight_pace(clip: &VisualClip, at: Moment<'_>) -> Option<f64> {
    let of_letters = || {
        let VisualContent::Text(content) = &clip.content else {
            return None;
        };
        // Счёт частей нужен позам, а темп один на весь титр.
        let nothing = TextCount {
            letters: 0,
            words: 0,
            lines: 0,
            scale: 1.0,
        };
        let motion = content.motion.as_ref()?;
        Some(motion.fall_at(at, &nothing)?.pace)
    };
    let of_guide = || {
        let copies = clip.copies.as_ref()?.copies_at(at);
        let guide = copies.arrangement.guide()?;
        Some(guide.lead()?.pace)
    };
    let own = clip.fall_at(at).map(|fall| fall.pace).or_else(of_letters);
    // Копии едут и сами, и вместе с фигурой, по которой стоят.
    [own, of_guide()].into_iter().flatten().reduce(|a, b| a + b)
}

/// Уносит ли физика клип целиком: картинка у такого одна на все места.
fn rides_whole(clip: &VisualClip, at: Moment<'_>) -> bool {
    let fall = clip.fall_at(at).map(|fall| fall.look);
    matches!(fall, Some(FallLook::Rigid { .. })) || clip.fall.is_some() && fall.is_none()
}

impl FrameRenderer {
    /// `None` — слой стоит, прыгнул или смаз ему не нужен: рисовать его обычным путём.
    pub(super) fn exposure(
        &mut self,
        scene: &Scene<'_>,
        clip: &VisualClip,
        source: &ClipPicture<'_>,
        extent: Extent,
    ) -> Option<Exposure> {
        let LayerShutter { most_samples, .. } = clip.shutter?;
        let open = clip.open_shutter(scene.at, scene.frame)?;
        let (project, output) = (scene.timeline.canvas, scene.output);
        let middle = [project.width, project.height].map(|side| f64::from(side) / 2.0);
        // Точки самой картинки от середины клипа. `None` — картинка у клипа одна на все места.
        let bent_points = |pins: &Arc<dyn PinsSource>, at| {
            let (width, height) = extent.laid();
            let corners = [[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]];
            let corners = corners.map(|[x, y]| [x * width / 2.0, y * height / 2.0]);
            let places = pins
                .pins_at(scene.near(at))
                .pins
                .into_iter()
                .map(|pin| pin.place);
            places.chain(corners).collect::<Vec<_>>()
        };
        let mut own_points = |at| match source {
            _ if clip.copies.is_some() => clip.copies.as_ref().map(|copies| {
                let outposts = copies.copies_at(scene.near(scene.at)).outposts();
                copied_points(&copies.copies_at(scene.near(at)), &outposts, extent)
            }),
            _ if clip.pins.is_some() => clip.pins.as_ref().map(|pins| bent_points(pins, at)),
            ClipPicture::Text(content, _) => {
                let letters = self
                    .texts
                    .letters_at(content, scene.near(at), project)
                    .into_iter();
                Some(
                    letters
                        .map(|[x, y]| [x - middle[0], y - middle[1]])
                        .collect::<Vec<_>>(),
                )
            }
            ClipPicture::Shape(content, _) => Some(content.at(scene.near(at)).corners().to_vec()),
            _ => None,
        };
        let found = travel(open, scene.at, |at| {
            let style = clip.style.visual_at(scene.near(at));
            let Some(places) = own_points(at) else {
                let stand = Stand::of(extent, &style, project, output);
                return stand.corners().map(Vec::from);
            };
            // От титра видны одни буквы, а от фигуры она сама: по пустым углам картинки судить нельзя.
            let onto = geometry::onto_canvas(&style, project, output);
            places.into_iter().map(|place| onto.apply(place)).collect()
        });
        // Путь, который прошла физика, процессор не видит: он знает только, что быстрее ничего не двигалось.
        let moments = [open.start, scene.at, open.end];
        let paces = moments.map(|at| flight_pace(clip, scene.near(at)));
        let carried = paces.iter().copied().flatten().reduce(f64::max);
        let found = match carried {
            None => found?,
            Some(pace) => {
                let on_screen = f64::from(output.width) / f64::from(project.width.max(1));
                let way = pace * open.duration().as_secs_f64() * on_screen;
                let own = found.map_or(0.0, |found| found.pixels);
                travel::flight(open, own + way)?
            }
        };
        // Согнутую и повторённую картинку на каждое место кладут заново, даже если сама она стоит.
        let redrawn = clip.pins.is_some()
            || carried.is_some() && !rides_whole(clip, scene.now())
            || clip.copies.is_some()
            || travel(found.open, scene.at, own_points).is_some();
        let (step, most) = if redrawn {
            (
                REDRAWN_STEP,
                MOST_REDRAWN_SAMPLES.min(most_samples as usize),
            )
        } else {
            (STEP, most_samples as usize)
        };
        let count = ((found.pixels / step).ceil() as usize).clamp(2, most.max(2));
        Some(Exposure {
            times: travel::middles(found.open, count),
            redrawn,
        })
    }

    /// Маски клипа для смазанного слоя: на картинке и на холсте.
    pub(super) fn swept_masks(
        &mut self,
        assembly: &mut Assembly<'_>,
        clip: &VisualClip,
        style: &VisualStyle,
        ground: &effects::Ground,
        placement: &Placement,
    ) -> Result<[Option<Image>; 2]> {
        let masks = clip.masks.at(assembly.scene.now());
        if ride(&masks) == MaskRide::OnCanvas {
            let space = MaskSpace::on_canvas(style, assembly.scene.timeline.canvas);
            let mask = self.clip_mask(assembly, clip, &space, &ground.objects)?;
            return Ok([None, mask]);
        }
        // Пока предмет не вырезан, клип виден целиком.
        if ground.objects.awaits(&masks) {
            return Ok([None, None]);
        }
        let size = placement.screen_size;
        let place = mask::Place {
            space: &ground.space,
            size,
            source: None,
            pixels_per_unit: placement.pixels_per_unit * f64::from(size.width)
                / f64::from(placement.picture_size.width),
            objects: &ground.objects,
        };
        let (passes, graph) = (&mut self.passes, &mut assembly.graph);
        Ok([self.masks.picture(passes, graph, &masks, &place)?, None])
    }

    pub(super) fn lay_swept(
        &mut self,
        assembly: &mut Assembly<'_>,
        canvas: Image,
        clip: &VisualClip,
        layer: &Finished<'_>,
        exposure: &Exposure,
        blending: Blending,
    ) -> Result<Image> {
        let (project, output) = (assembly.scene.timeline.canvas, assembly.scene.output);
        let falls: Vec<Option<FallLook>> = exposure
            .times
            .iter()
            .map(|at| Some(clip.fall_at(assembly.scene.near(*at))?.look))
            .collect();
        let is_bent = falls
            .iter()
            .flatten()
            .any(|fall| matches!(fall, FallLook::Bent { .. }));
        let is_carried = falls
            .iter()
            .flatten()
            .any(|fall| matches!(fall, FallLook::Rigid { .. }));
        // Растущую фигуру и летящие буквы на каждом месте рисуют заново: такую увозит уже свой холст.
        let is_redrawn = exposure.redrawn && redrawn_content(clip).is_some();
        if layer.rubber.is_some() || clip.copies.is_some() || is_bent || is_carried && is_redrawn {
            let look = SweptLook {
                opacity: layer.style.opacity,
                backdrop: assembly.scene.backdrop,
                // Своя маска уже согнута и повторена вместе с картинкой.
                on_picture: None,
                on_canvas: layer.canvas_mask,
            };
            let stand = [Stand::whole_canvas(project, output)];
            let stands = stand.repeat(exposure.times.len());
            let mut sweeping = Sweeping::new((canvas, output), &stands, look, blending);
            for (at, fall) in exposure.times.iter().zip(&falls) {
                let moment = assembly.scene.near(*at);
                let style = clip.style.visual_at(moment);
                let pinned = clip.pins.as_ref().map(|pins| pins.pins_at(moment));
                let copies = clip.copies.as_ref();
                let copies = copies.map(|copies| copies.copies_at(moment));
                let picture = match redrawn_content(clip) {
                    // Летящие буквы и растущая фигура на каждой копии такие же, как у самого клипа.
                    Some(content) if (copies.is_some() || is_redrawn) && layer.rubber.is_none() => {
                        self.drawn_at(assembly, clip, content, layer, *at)?
                    }
                    _ => layer.picture,
                };
                let finished = copies::Finished {
                    picture,
                    mask: layer.own_mask,
                    rubber: layer.rubber.as_ref(),
                    extent: layer.extent,
                    pixels_per_unit: layer.pixels_per_unit,
                };
                let changes = copies::Changes {
                    pinned: pinned.as_ref(),
                    fall: fall.as_ref(),
                    copies: copies.as_ref(),
                };
                let sizes = (project, output);
                let alone =
                    self.on_own_canvas(&mut assembly.graph, finished, &style, changes, sizes)?;
                sweeping.add(&mut self.passes, &mut assembly.graph, alone, &stand)?;
            }
            return Ok(sweeping.finish());
        }
        let stands: Vec<Stand> = exposure
            .times
            .iter()
            .map(|at| {
                let style = clip.style.visual_at(assembly.scene.near(*at));
                Stand::of(layer.extent, &style, project, output)
            })
            .collect();
        let look = SweptLook {
            opacity: layer.style.opacity,
            backdrop: assembly.scene.backdrop,
            on_picture: layer.own_mask,
            on_canvas: layer.canvas_mask,
        };
        let mut sweeping = Sweeping::new((canvas, output), &stands, look, blending);
        if is_carried && let Some(ride) = self.swept_ride(assembly, &falls)? {
            sweeping = sweeping.carried_by(ride);
        }
        match redrawn_content(clip).filter(|_| exposure.redrawn) {
            Some(content) => {
                for (at, stand) in exposure.times.iter().zip(&stands) {
                    let picture = self.drawn_at(assembly, clip, content, layer, *at)?;
                    let stand = std::slice::from_ref(stand);
                    sweeping.add(&mut self.passes, &mut assembly.graph, picture, stand)?;
                }
            }
            None => {
                let (passes, graph) = (&mut self.passes, &mut assembly.graph);
                sweeping.add(passes, graph, layer.picture, &stands)?;
            }
        }
        Ok(sweeping.finish())
    }

    /// Позы тела, которое везёт слой, на каждый миг выдержки. До отпускания место занимает ближайшая поза: её не читают.
    fn swept_ride(
        &mut self,
        assembly: &mut Assembly<'_>,
        falls: &[Option<FallLook>],
    ) -> Result<Option<SweptRide>> {
        let riding = |fall: &Option<FallLook>| match fall {
            Some(FallLook::Rigid { posture, part }) => Some((posture.clone(), *part)),
            _ => None,
        };
        let Some((nearest, part)) = falls.iter().find_map(riding) else {
            return Ok(None);
        };
        let Some(head) = nearest.skeleton.heads.get(part).copied().flatten() else {
            return Ok(None);
        };
        let postures: Vec<_> = falls.iter().map(riding).collect();
        let is_carried = postures.iter().map(Option::is_some).collect();
        let postures: Vec<&Posture> = postures
            .iter()
            .map(|own| own.as_ref().map_or(&nearest, |(posture, _)| posture))
            .collect();
        let (project, output) = (assembly.scene.timeline.canvas, assembly.scene.output);
        let (passes, graph) = (&mut self.passes, &mut assembly.graph);
        let standing = posture::stand(passes, graph, &postures, [0.0; 2])?;
        Ok(Some(SweptRide {
            places: standing.places,
            length: standing.length,
            head,
            pixels_per_unit: f64::from(output.width) / f64::from(project.width.max(1)),
            is_carried,
        }))
    }

    /// Картинка клипа в момент `at`, вместе с его эффектами.
    fn drawn_at(
        &mut self,
        assembly: &mut Assembly<'_>,
        clip: &VisualClip,
        content: Redrawn<'_>,
        layer: &Finished<'_>,
        at: MediaTime,
    ) -> Result<Image> {
        let project = assembly.scene.timeline.canvas;
        let (picture, size) = match content {
            Redrawn::Title(content) => {
                let content = assembly.scene.parts.text(content, assembly.scene.near(at));
                // Холст у всех мест один, по тому виду, какой у титра сейчас.
                let now = assembly.scene.now();
                let reach = self.texts.reach(&content, now, project);
                let room = title_room(&assembly.scene, clip, &content, reach, layer.drawn);
                let title = self.texts.picture(
                    &mut self.passes,
                    &mut assembly.graph,
                    &content,
                    TextMoment {
                        at: assembly.scene.near(at),
                        spoken_at: assembly.scene.at,
                    },
                    project,
                    &room,
                )?;
                (Picture::on_screen(title), room.size)
            }
            Redrawn::Shape(content) => {
                // Холст у всех мест один: в нём хватает места на всю выдержку.
                let room = shape_room(&assembly.scene, clip, content, layer.drawn);
                let look = assembly
                    .scene
                    .parts
                    .shape(clip.id, content.at(assembly.scene.near(at)));
                let fall = clip.fall_at(assembly.scene.near(at));
                let bent = fall.as_ref().and_then(Fall::line);
                let picture = self.shape_picture(assembly, (&look, bent), &room)?;
                (picture, room.size)
            }
        };
        let mut chain = Chain::over(picture, size);
        self.apply_effects(assembly, &mut chain, clip, layer.ground)?;
        // Об эффекте, который не получился, уже сказала картинка самого кадра.
        let (picture, _) = chain.finish(&mut self.passes, &mut assembly.graph)?;
        Ok(picture)
    }
}
