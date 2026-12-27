//! Эффект, брошенный на картинку: на лице он едет за лицом, на предмете обрезан по его силуэту, а мимо них достаётся
//! всему клипу.
use super::{
    EditorApp,
    aim_desk::{Dropped, Pending, Quarry},
};
use crate::{
    editor::EditorCommand,
    library::CreativeEntry,
    model::{
        ids::{ClipId, EffectId},
        mask::{
            ClueSide, MaskObject, MaskOwner, MaskParameter, MaskShape, MaskTemplate, MaskValues,
            ObjectClue, ObjectEdge,
        },
        project::{Follower, MaskEdit, PictureSpot},
        tracking::{Pose, WhenHidden},
    },
    state::{
        aim::{Aim, FoundFace, Hand},
        object_search::PickedObject,
        surface_search::SurfacePhase,
    },
    ui::timeline::CreativeDrop,
    workspace::HiddenFace,
};

const NO_CLIP: &str = "Drop it on a clip.";

impl EditorApp {
    /// Кладёт эффект на клип под рукой. Чем его ограничить, решится, когда о точке всё узнают.
    pub(super) fn drop_effect(&mut self, entry: CreativeEntry, hand: Hand) {
        let moment = self.shown_moment();
        let under =
            self.controller
                .document()
                .picture_under(moment, hand.at, self.controller.knowledge());
        let Some(clip) = under else {
            self.state.notify(NO_CLIP);
            return;
        };
        let before = self.effects_on(clip);
        let at = moment;
        self.apply_creative_drop(CreativeDrop::OnClip { entry, clip, at });
        let added = self
            .effects_on(clip)
            .into_iter()
            .find(|id| !before.contains(id));
        // На запертую дорожку или из пропавшего файла эффект не встал, и об этом уже сказано.
        let Some(effect) = added else { return };
        // Ручки брошенного — сразу в инспекторе.
        self.state.select_clip(clip);
        if hand.aim != Aim::Nothing {
            self.wait_for_target(Pending {
                dropped: Dropped::Effect { clip, effect },
                hand,
                moment,
                since: self.controller.revision(),
                sequence: self.controller.place().sequence,
            });
        }
    }

    fn effects_on(&self, clip: ClipId) -> Vec<EffectId> {
        let clip = self.controller.document().clip(clip);
        let effects = clip.into_iter().flat_map(|clip| clip.effects().instances());
        effects.map(|effect| effect.id()).collect()
    }

    /// Ограничивает брошенный эффект тем, что под рукой. Пока ответа нет, ничего не делает.
    pub(super) fn settle_effect(
        &mut self,
        clip: ClipId,
        effect: EffectId,
        pending: &Pending,
        spot: &PictureSpot,
    ) {
        let owner = MaskOwner::Effect(effect);
        let aim = &mut self.state.aim;
        if matches!(aim.faces_phase, SurfacePhase::Looking { .. }) {
            return;
        }
        if let Some(face) = aim.face_at(pending.hand.at).copied() {
            self.aim.pending = None;
            self.limit_to_face(clip, owner, &face, pending, spot);
            return;
        }
        let search = &mut aim.objects;
        if matches!(search.phase, SurfacePhase::Off | SurfacePhase::Failed) {
            self.aim.pending = None;
            return;
        }
        let Some(picked) = search.take_picked() else {
            return;
        };
        self.aim.pending = None;
        let place = spot.share_at(pending.hand.at);
        // Ничего не нашлось: эффект остаётся на всём клипе.
        let (PickedObject::Point(_, reading), Some(at)) = (picked, place) else {
            return;
        };
        let template = MaskTemplate::cut_out(MaskObject {
            shown_at: spot.moment,
            frame: None,
            clues: vec![ObjectClue {
                at,
                side: ClueSide::Object,
            }],
            reading,
            edge: ObjectEdge::default(),
            fixes: Vec::new(),
        });
        let edit = MaskEdit::Add { owner, template };
        self.complete(pending.since, EditorCommand::EditClipMask { clip, edit });
    }

    fn limit_to_face(
        &mut self,
        clip: ClipId,
        owner: MaskOwner,
        face: &FoundFace,
        pending: &Pending,
        spot: &PictureSpot,
    ) {
        let settings = &self.workspace.settings().tracking;
        let when_hidden = match settings.effect_on_hidden_face {
            HiddenFace::Keep => WhenHidden::Continue,
            HiddenFace::Wait => WhenHidden::Wait,
            HiddenFace::Fade => WhenHidden::Fade,
        };
        let template = oval_over(face, spot, settings.cover(), settings.feather());
        let edit = MaskEdit::Add { owner, template };
        let since = self.complete(pending.since, EditorCommand::EditClipMask { clip, edit });
        // Ручки маски поверх лица мешали бы смотреть, а поправлять тут обычно нечего.
        self.state.mask_tool.close();
        self.state.pin_tool.close();
        let document = self.controller.document();
        let masks = document.clip(clip).and_then(|clip| clip.masks_of(owner));
        let mask = masks.and_then(|stack| stack.masks().last().map(|mask| mask.id()));
        // Маска не встала: о причине уже сказано.
        let (Some(mask), Some(outline)) = (mask, spot.outline_of(face.on_picture)) else {
            return;
        };
        let quarry = Quarry {
            follower: Follower::Mask { clip, mask },
            name: "Face",
            outline,
            surface: None,
            when_hidden,
        };
        self.chase(quarry, spot, pending.moment, since);
    }
}

/// Овал на лице. `cover` — во сколько раз он больше рамки лица, `feather` — мягкость края в долях её ширины.
fn oval_over(face: &FoundFace, spot: &PictureSpot, cover: f32, feather: f32) -> MaskTemplate {
    let [first, second, third, fourth] = face.on_frame.0;
    let across = second.minus(first);
    // Маска приклеена к клипу и растёт вместе с ним: на увеличенном клипе её собственный размер меньше.
    let own = spot.on_clip(&Pose {
        place: first.plus(third).times(0.5),
        scale: 1.0,
        rotation: across.y.atan2(across.x).to_degrees(),
    });
    let width = across.length() * own.scale;
    let height = fourth.minus(first).length() * own.scale;
    let values = MaskValues::default()
        .with(MaskParameter::PositionX, own.place.x)
        .with(MaskParameter::PositionY, own.place.y)
        .with(MaskParameter::Width, width * cover)
        .with(MaskParameter::Height, height * cover)
        .with(MaskParameter::Rotation, own.rotation)
        .with(MaskParameter::Feather, width * feather);
    MaskTemplate {
        values,
        ..MaskTemplate::centered(MaskShape::Ellipse, (1.0, 1.0))
    }
}

#[cfg(test)]
#[path = "aim_effect_tests.rs"]
mod tests;
