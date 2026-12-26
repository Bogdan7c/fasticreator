//! Видимая часть одного монтажа: дорожки снизу вверх и картинки, которыми вырезаны их клипы.
use super::{
    ClipLook, Materials, Transitions, copies, pins, simulations::ClipDust, to_media_range,
    to_media_time,
};
use crate::engine::{
    effects, masks, motion,
    plan::{MontagePlan, PlaybackTrack, particle::CardPicture, track::PlaybackClip},
    shapes::shape_content,
    titles,
};
use crate::model::{
    creative,
    ids::ClipId,
    matte,
    media::MediaKind,
    project::{ClipContent, LaidArea},
};
use media_engine::{
    time::{MediaRange, MediaTime},
    timeline::{
        DustContent, DustPicture, LayerMatte, LayerShutter, MatteReading, Sides, Transition, Veil,
        VeilFrame, VisualClip, VisualContent, VisualTrack,
    },
};
use std::{collections::HashSet, sync::Arc};

pub(super) struct MontagePicture<'plan> {
    montage: &'plan MontagePlan,
    materials: &'plan Materials<'plan>,
    transitions: &'plan Transitions<'plan>,
    /// Клипы, которые нужны только своей формой: сами они не видны.
    hidden: HashSet<ClipId>,
}

impl<'plan> MontagePicture<'plan> {
    pub fn new(
        montage: &'plan MontagePlan,
        materials: &'plan Materials<'plan>,
        transitions: &'plan Transitions<'plan>,
    ) -> Self {
        let tracks = montage.visual().tracks().iter();
        let clips = tracks.flat_map(PlaybackTrack::clips);
        Self {
            montage,
            materials,
            transitions,
            hidden: hidden_sources(clips),
        }
    }

    /// Дорожки, которые видно.
    pub fn tracks(&self) -> Vec<VisualTrack> {
        let shown = |clip: &PlaybackClip| !self.hidden.contains(&clip.id());
        self.tracks_from_below()
            .filter(|track| track.contributes_to_output())
            .map(|track| self.track(track, &shown))
            .collect()
    }

    /// В документе верхняя дорожка первая, движок рисует снизу вверх.
    fn tracks_from_below(&self) -> impl Iterator<Item = &'plan PlaybackTrack> {
        self.montage.visual().tracks().iter().rev()
    }

    /// Чем вырезан клип. «Глаз» дорожки маску не выключает: она и так нужна только формой. А вот
    /// выключенный клип не вырезает ничего, и без других клип снова виден целиком.
    fn matte(&self, clip: &PlaybackClip) -> Option<Arc<LayerMatte>> {
        let own = clip.matte()?;
        let is_piece = |clip: &PlaybackClip| own.pieces.contains(&clip.id());
        let tracks = self.tracks_from_below().filter(|track| {
            let mut clips = track.clips().iter();
            clips.any(|clip| clip.enabled() && is_piece(clip))
        });
        let tracks: Vec<_> = tracks.map(|track| self.track(track, &is_piece)).collect();
        (!tracks.is_empty()).then(|| {
            Arc::new(LayerMatte {
                tracks,
                reading: match own.reading {
                    matte::MatteReading::Shape => MatteReading::Shape,
                    matte::MatteReading::Brightness => MatteReading::Brightness,
                },
                is_inverted: own.is_inverted,
            })
        })
    }

    /// Частицы клипа вместе с картинкой, если она у них своя.
    fn dust(&self, clip: &PlaybackClip) -> DustContent {
        let card = clip.particle_card();
        let place = card.map(|card| {
            let LaidArea { center, size } = card.place;
            [center.x, center.y, size.x, size.y].map(f64::from)
        });
        let range = to_media_range(clip.timeline());
        let tracks = match card.map(|card| &card.picture) {
            None => Vec::new(),
            Some(CardPicture::File(file)) => vec![VisualTrack {
                clips: self.clip(file).into_iter().collect(),
                transitions: Vec::new(),
            }],
            Some(CardPicture::Clips(pieces)) => {
                let shown = |clip: &&PlaybackClip| clip.enabled() && pieces.contains(&clip.id());
                let tracks = self.tracks_from_below().map(|track| VisualTrack {
                    // Без чужой маски: ею могли бы оказаться сами эти частицы.
                    clips: track
                        .clips()
                        .iter()
                        .filter(shown)
                        .filter_map(|clip| self.uncut_clip(clip))
                        .collect(),
                    transitions: Vec::new(),
                });
                let mut tracks: Vec<_> = tracks.filter(|track| !track.clips.is_empty()).collect();
                // Частицы летят и до, и после самой картинки: на краях она стоит.
                for track in &mut tracks {
                    if let Some(first) = track.clips.first_mut() {
                        first.range.start = first.range.start.min(range.start);
                    }
                    if let Some(last) = track.clips.last_mut() {
                        last.range.end = last.range.end.max(range.end);
                    }
                }
                tracks
            }
        };
        DustContent::new(ClipDust::new(clip, place), DustPicture { tracks })
    }

    /// Дорожка из тех её включённых клипов, которые отобрал `is_shown`.
    fn track(
        &self,
        track: &PlaybackTrack,
        is_shown: &dyn Fn(&PlaybackClip) -> bool,
    ) -> VisualTrack {
        let is_shown = |clip: &&PlaybackClip| clip.enabled() && is_shown(clip);
        VisualTrack {
            clips: track
                .clips()
                .iter()
                .filter(is_shown)
                .filter_map(|clip| self.clip(clip))
                .collect(),
            transitions: self
                .transitions
                .all
                .iter()
                .filter_map(|transition| {
                    // Без одной из сторон соединять нечего: остаётся обычная склейка.
                    let shown = |id| {
                        let mut clips = track.clips().iter().filter(is_shown);
                        clips.find(|clip| clip.id() == id)
                    };
                    // На свободном краю клипа переход — движение самого клипа: его ставит `motion`.
                    let creative::Joint::Cut { outgoing, incoming } = transition.joint() else {
                        return None;
                    };
                    let half = MediaTime::from_ticks(transition.duration().ticks() / 2);
                    shown(incoming)?;
                    let cut = to_media_time(shown(outgoing)?.timeline().end());
                    let sides = Sides::Both {
                        outgoing: outgoing.value(),
                        incoming: incoming.value(),
                    };
                    let range = [cut.saturating_sub(half), cut.saturating_add(half)];
                    // Отсутствующий или ещё не проверенный переход хранится в проекте, но здесь его
                    // нет: видны сами клипы.
                    let (settings, cost) =
                        effects::transition(transition.kind(), self.materials.permits)?;
                    Some(Transition {
                        sides,
                        range: MediaRange::new(range[0], range[1]),
                        settings,
                        cost,
                    })
                })
                .chain(motion::edge_transitions(
                    track,
                    &is_shown,
                    self.materials.permits,
                ))
                .collect(),
        }
    }

    fn clip(&self, clip: &PlaybackClip) -> Option<VisualClip> {
        let matte = self.matte(clip);
        let own = self.uncut_clip(clip)?;
        Some(VisualClip { matte, ..own })
    }

    /// Клип без маски из другого клипа.
    fn uncut_clip(&self, clip: &PlaybackClip) -> Option<VisualClip> {
        let materials = self.materials;
        let content = match clip.content() {
            ClipContent::Text { text } => {
                VisualContent::Text(Box::new(titles::text_content(text, clip)))
            }
            ClipContent::Shape(shape) => VisualContent::Shape(shape_content(shape, clip)),
            ClipContent::Simulation(_) => VisualContent::Dust(self.dust(clip)),
            ClipContent::Adjustment => VisualContent::Adjustment,
            // Снимок монтажа групп не берёт: рисовать у них нечего.
            ClipContent::Group { .. } => return None,
            ClipContent::Media(_) | ClipContent::Compound(_) => {
                // Звуковой поток на видимой дорожке картинки не даёт.
                if clip.selected_stream().of_material() != Some(MediaKind::Video) {
                    return None;
                }
                materials
                    .segment(clip)
                    .map_or(VisualContent::Missing, VisualContent::Media)
            }
        };
        let footage = materials.footage(clip);
        Some(VisualClip {
            id: clip.id().value(),
            range: to_media_range(clip.timeline()),
            content,
            style: Arc::new(ClipLook(clip.clone())),
            effects: motion::with_blur(
                materials
                    .look
                    .effects(clip, footage.clone(), materials.permits),
                clip,
                materials.permits,
            ),
            masks: masks::clip_masks(clip, footage),
            veil: veil_of(clip, materials),
            matte: None,
            pins: clip.pins().is_some().then(|| pins::source_of(clip)),
            copies: clip.copies().is_some().then(|| copies::source_of(clip)),
            steady: clip
                .steady_order()
                .and_then(|order| materials.shelves.steadied.get(&order).cloned()),
            blend: masks::blend_mode(clip.style().blend),
            shutter: clip.shutter().map(|shutter| LayerShutter {
                share: shutter.angle.share(),
                most_samples: u32::from(shutter.samples.count()),
            }),
        })
    }
}

/// Клипы, которые сами не видны: ими вырезаны другие, или они стали картинками частиц.
fn hidden_sources<'a>(clips: impl Iterator<Item = &'a PlaybackClip>) -> HashSet<ClipId> {
    let clips: Vec<_> = clips.collect();
    let mattes = clips.iter().filter_map(|clip| clip.matte());
    let mut hidden = matte::Matte::hidden_sources(mattes);
    let cards = clips.iter().filter_map(|clip| clip.particle_card());
    hidden.extend(cards.flat_map(|card| match &card.picture {
        CardPicture::Clips(pieces) => pieces.as_slice(),
        CardPicture::File(_) => &[],
    }));
    hidden
}

/// Что проходит перед поверхностью, на которой клип лежит. Файл с ней мог пропасть: тогда закрывать
/// клипу нечем.
fn veil_of(clip: &PlaybackClip, materials: &Materials<'_>) -> Option<Arc<Veil>> {
    let watched = clip.surface_to_watch()?;
    let file = materials.files.get(&watched.source)?;
    let frames = watched.frames.iter().map(|frame| VeilFrame {
        from: to_media_time(frame.from),
        surface: frame.corners.into(),
        is_sure: frame.is_sure,
    });
    Some(Arc::new(Veil {
        source: file.path.clone(),
        profile: file.color.profile(),
        frames: frames.collect(),
        shelf: materials.shelves.veils.clone(),
    }))
}
