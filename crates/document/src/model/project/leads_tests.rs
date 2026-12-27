use super::*;
use crate::model::knowledge::Knowledge;
use crate::model::mask::MaskVector;
use crate::model::{
    keyframe::{Bend, EasingPreset},
    project::{ClipSpec, LinkPolicy, TrackId, TrackKind},
    time::TimeRange,
};

const SCALE: KeyframeParameter = KeyframeParameter::Style(StyleParameter::Scale);
const OPACITY: KeyframeParameter = KeyframeParameter::Style(StyleParameter::Opacity);
const ROTATION: KeyframeParameter = KeyframeParameter::Style(StyleParameter::Rotation);
const POSITION: KeyframeParameter = KeyframeParameter::Position;

fn seconds(value: f64) -> Time {
    Time::try_from_secs_f64(value).unwrap()
}

/// Два титра на своих дорожках: первый с нулевой секунды по восьмую, второй — со второй по десятую.
struct Scene {
    project: Project,
    first: ClipId,
    second: ClipId,
    track: TrackId,
}

fn scene() -> Scene {
    let mut project = Project::new(Default::default());
    let mut title = |name: &str, from: f64, to: f64| {
        let track = project.add_track(TrackKind::Text, name);
        let range = TimeRange::new(seconds(from), seconds(to)).unwrap();
        let clip = ClipSpec::text(name, name, range);
        (track, project.add_clip(track, clip).unwrap())
    };
    let (track, first) = title("first", 0.0, 8.0);
    let (_, second) = title("second", 2.0, 10.0);
    Scene {
        project,
        first,
        second,
        track,
    }
}

fn at(clip: ClipId, knob: KeyframeParameter) -> KnobAddress {
    KnobAddress { clip, knob }
}

impl Scene {
    /// Первый титр растёт от 100 до 200 % с первой секунды по третью.
    fn growing() -> Self {
        let mut scene = scene();
        for (at, value) in [(1.0, 100.0), (3.0, 200.0)] {
            scene
                .project
                .set_clip_keyframe(scene.first, SCALE, seconds(at), value)
                .unwrap();
        }
        let easing = EasingPreset::SmoothBoth.easing();
        scene
            .project
            .set_clip_keyframe_easing(scene.first, SCALE, seconds(1.0), easing)
            .unwrap();
        scene
    }

    fn lead(&mut self, source: KnobAddress, reader: KnobAddress, tune: impl FnOnce(&mut Lead)) {
        let mut lead = self.project.usual_lead(source, reader).unwrap();
        tune(&mut lead);
        self.project
            .lead_clip_knob(reader.clip, reader.knob, Some(lead))
            .unwrap();
        self.project.tie_together(&Knowledge::default());
    }

    fn number(&self, clip: ClipId, knob: KeyframeParameter, moment: f64) -> f32 {
        let clip = self.project.clip(clip).unwrap();
        let value = clip.parameter_at(knob, seconds(moment)).unwrap();
        value.number().unwrap()
    }

    /// Значения ручки на каждом кадре клипа.
    fn course(&self, clip: ClipId, knob: KeyframeParameter) -> Vec<KnobValue> {
        let clip = self.project.clip(clip).unwrap();
        let frame = self.project.settings().frame_rate().frame_duration();
        let count = clip.duration().ticks() / frame.ticks();
        let moments = (0..count).map(|index| clip.start().ticks() + index * frame.ticks());
        moments
            .map(|at| clip.parameter_at(knob, Time::from_ticks(at)).unwrap())
            .collect()
    }
}

fn close(one: &[KnobValue], another: &[KnobValue], gap: f32) {
    assert_eq!(one.len(), another.len());
    for (index, (one, another)) in one.iter().zip(another).enumerate() {
        let far = match (one.number(), another.number()) {
            (Some(one), Some(another)) => (one - another).abs(),
            _ => {
                let parts = one.vector().unwrap().iter().zip(another.vector().unwrap());
                parts
                    .map(|(one, another)| (one - another).abs())
                    .fold(0.0, f32::max)
            }
        };
        assert!(far <= gap, "кадр {index}: {one:?} и {another:?}");
    }
}

/// Непрозрачность одного титра идёт за размером другого, хоть единицы и пределы у них свои.
#[test]
fn one_knob_leads_another_through_its_own_range() {
    let mut scene = Scene::growing();
    let (first, second) = (scene.first, scene.second);
    scene.lead(at(first, SCALE), at(second, OPACITY), |lead| {
        assert_eq!(
            lead.scale,
            LeadScale::Numbers {
                from: [100.0, 200.0],
                to: [100.0, 50.0]
            },
            "ход ведущей взят с её ключей, а своё значение — начало хода ведомой"
        );
    });
    assert_eq!(scene.number(second, OPACITY, 2.0), 75.0);
    assert_eq!(
        scene.number(second, OPACITY, 9.0),
        50.0,
        "ведущая кончилась на полном размере"
    );
    // Растянули ведущую — ведомая узнаёт об этом сразу.
    scene
        .project
        .set_clip_keyframe(first, SCALE, seconds(3.0), 150.0)
        .unwrap();
    scene.project.tie_together(&Knowledge::default());
    assert_eq!(scene.number(second, OPACITY, 9.0), 75.0);
}

#[test]
fn a_delay_makes_the_knob_late() {
    let mut scene = Scene::growing();
    let (first, second) = (scene.first, scene.second);
    let late = TimeShift::between(Time::ZERO, seconds(1.5));
    scene.lead(at(first, SCALE), at(second, SCALE), |lead| {
        let LeadSource::Knob { delay, .. } = &mut lead.source else {
            unreachable!()
        };
        *delay = late;
    });
    for moment in [2.5, 3.0, 4.0] {
        let own = scene.number(first, SCALE, moment - 1.5);
        assert!((scene.number(second, SCALE, moment) - own).abs() < 1e-3);
    }
}

/// Титр едет рядом с другим: своё место сохраняется, рука двигает его как обычно.
#[test]
fn a_place_on_top_rides_along() {
    let mut scene = scene();
    let (first, second) = (scene.first, scene.second);
    for (moment, x) in [(0.0, 50.0), (4.0, 450.0)] {
        scene
            .project
            .set_clip_path_point(
                first,
                seconds(moment),
                MaskVector::new(x, 0.0),
                Bend::Corner,
            )
            .unwrap();
    }
    scene.lead(at(first, POSITION), at(second, POSITION), |_| {});
    let place = |scene: &Scene, moment| {
        let clip = scene.project.clip(second).unwrap();
        let place = clip.parameter_at(POSITION, seconds(moment)).unwrap();
        place.vector().unwrap().to_vec()
    };
    assert_eq!(
        place(&scene, 3.0),
        [300.0, 0.0],
        "сдвиг ведущей, а не её место"
    );
    let clip = scene.project.clip(second).unwrap();
    let wanted = MaskVector::new(310.0, 40.0);
    let own = clip.own_for_shown(POSITION, wanted.into(), seconds(3.0));
    assert_eq!(own, Some(MaskVector::new(10.0, 40.0).into()));
}

/// Цепочка из трёх: правка первой доходит до последней.
#[test]
fn a_chain_passes_the_change_on() {
    let mut scene = Scene::growing();
    let (first, second) = (scene.first, scene.second);
    scene.lead(at(second, SCALE), at(second, ROTATION), |lead| {
        lead.scale = LeadScale::Numbers {
            from: [100.0, 200.0],
            to: [0.0, 90.0],
        };
    });
    scene.lead(at(first, SCALE), at(second, SCALE), |_| {});
    assert_eq!(scene.number(second, ROTATION, 2.0), 45.0);
    scene
        .project
        .move_clip(first, scene.track, seconds(3.0))
        .unwrap();
    scene.project.tie_together(&Knowledge::default());
    assert_eq!(scene.number(second, ROTATION, 4.0), 0.0);
    assert_eq!(scene.number(second, ROTATION, 5.0), 45.0);
}

#[test]
fn nobody_leads_itself() {
    let mut scene = scene();
    let (first, second) = (scene.first, scene.second);
    scene.lead(at(first, SCALE), at(second, SCALE), |_| {});
    let back = at(second, SCALE);
    assert!(!scene.project.can_lead(back, at(first, SCALE)));
    let lead = scene.project.usual_lead(back, at(first, SCALE)).unwrap();
    let refused = scene.project.lead_clip_knob(first, SCALE, Some(lead));
    assert_eq!(refused, Err(ClipOpError::LeadRejected));
    assert!(!scene.project.can_lead(back, back));
    assert!(
        !scene
            .project
            .can_lead(at(first, POSITION), at(second, SCALE)),
        "разного вида"
    );
    // Поворот того же клипа ни за кем не идёт: его размеру за ним идти можно.
    assert!(
        scene
            .project
            .can_lead(at(first, ROTATION), at(first, SCALE))
    );
}

/// Вертикаль идёт за горизонталью того же клипа: это разные узлы, и круга здесь нет.
#[test]
fn one_axis_leads_the_other() {
    let mut scene = scene();
    let first = scene.first;
    let [x, y] = StyleParameter::PLACE.map(KeyframeParameter::Style);
    scene
        .project
        .set_clip_place_axes(first, crate::model::project::PlaceAxes::Apart)
        .unwrap();
    scene
        .project
        .set_clip_keyframe(first, x, seconds(0.0), 80.0)
        .unwrap();
    scene.lead(at(first, x), at(first, y), |lead| {
        lead.scale = LeadScale::Numbers {
            from: [0.0, 100.0],
            to: [0.0, 50.0],
        };
    });
    assert_eq!(scene.number(first, y, 1.0), 40.0);
    assert!(!scene.project.can_lead(at(first, y), at(first, x)));
}

/// Разрезали ведущую или ведомую — на экране ничего не изменилось.
#[test]
fn a_cut_does_not_show() {
    let mut scene = Scene::growing();
    let (first, second) = (scene.first, scene.second);
    scene.lead(at(first, SCALE), at(second, OPACITY), |_| {});
    let before = scene.course(second, OPACITY);
    let halves = scene
        .project
        .split_clips(&[first], seconds(2.4), LinkPolicy::IgnoreLinks)
        .unwrap();
    scene.project.tie_together(&Knowledge::default());
    close(&scene.course(second, OPACITY), &before, 0.2);

    let right = scene
        .project
        .split_clips(&[second], seconds(2.6), LinkPolicy::IgnoreLinks)
        .unwrap()[0];
    scene.project.tie_together(&Knowledge::default());
    let mut both = scene.course(second, OPACITY);
    both.extend(scene.course(right, OPACITY));
    close(&both, &before, 0.2);
    // Один из кусков ведущей удалили: вторым связь ещё жива.
    scene
        .project
        .delete_clip(first, &Knowledge::default())
        .unwrap();
    scene.project.tie_together(&Knowledge::default());
    let lead = scene.project.clip(second).unwrap().lead(OPACITY).unwrap();
    assert_eq!(lead.pieces(), [at(halves[0], SCALE)]);
}

/// Ведущей больше нет: движение осталось, только теперь это ключи, и их немного.
#[test]
fn a_lost_leader_leaves_keys_behind() {
    let mut scene = Scene::growing();
    let (first, second) = (scene.first, scene.second);
    scene.lead(at(first, SCALE), at(second, OPACITY), |_| {});
    scene.lead(at(first, POSITION), at(second, POSITION), |_| {});
    let before = scene.course(second, OPACITY);
    scene
        .project
        .delete_clip(first, &Knowledge::default())
        .unwrap();
    scene.project.tie_together(&Knowledge::default());
    let clip = scene.project.clip(second).unwrap();
    assert_eq!(clip.leads().count(), 0);
    let keys = clip.keyframe_track(OPACITY).unwrap().keys().len();
    assert!((2..=4).contains(&keys), "{keys}");
    assert!(
        clip.keyframe_track(POSITION).is_none(),
        "стоявшему ключи ни к чему"
    );
    close(&scene.course(second, OPACITY), &before, 0.11);
}

#[test]
fn copies_follow_copies() {
    let mut scene = Scene::growing();
    let (first, second) = (scene.first, scene.second);
    scene.lead(at(first, SCALE), at(second, OPACITY), |_| {});
    let fragment = scene.project.copy_clip_fragment(&[first, second]).unwrap();
    let pasted = scene
        .project
        .paste_clip_fragment(&fragment, seconds(20.0), LinkPolicy::IgnoreLinks)
        .unwrap();
    scene.project.tie_together(&Knowledge::default());
    let copy = pasted.iter().find_map(|id| {
        let clip = scene.project.clip(*id)?;
        Some((clip.id(), clip.lead(OPACITY)?.pieces().to_vec()))
    });
    let (copy, pieces) = copy.unwrap();
    assert!(pasted.contains(&pieces[0].clip) && pieces.len() == 1);
    assert_eq!(scene.number(copy, OPACITY, 22.0), 75.0);
    // Копия одного ведомого по-прежнему идёт за оригиналом.
    let alone = scene.project.copy_clip_fragment(&[second]).unwrap();
    let alone = scene
        .project
        .paste_clip_fragment(&alone, seconds(40.0), LinkPolicy::IgnoreLinks)
        .unwrap();
    let lead = scene.project.clip(alone[0]).unwrap().lead(OPACITY).unwrap();
    assert_eq!(lead.pieces(), [at(first, SCALE)]);
}

/// Вид ведомого вставили на его ведущую: она пошла бы сама за собой. Связь становится ключами.
#[test]
fn pasted_looks_cannot_close_a_circle() {
    let mut scene = Scene::growing();
    let (first, second) = (scene.first, scene.second);
    scene.lead(at(first, SCALE), at(second, SCALE), |_| {});
    let fragment = scene.project.copy_clip_fragment(&[second]).unwrap();
    scene
        .project
        .paste_clip_attributes(&fragment, &[first])
        .unwrap();
    scene.project.tie_together(&Knowledge::default());
    let clip = scene.project.clip(first).unwrap();
    assert_eq!(clip.leads().count(), 0);
    assert!(clip.keyframe_track(SCALE).is_some());
}

/// Ведомого унесли в составной клип, а ведущая осталась снаружи: картинка прежняя.
#[test]
fn a_folded_follower_keeps_its_movement() {
    let mut scene = Scene::growing();
    let (first, second) = (scene.first, scene.second);
    scene.lead(at(first, SCALE), at(second, OPACITY), |_| {});
    let before = scene.course(second, OPACITY);
    let folded = scene
        .project
        .fold_into_compound(&[second], LinkPolicy::IgnoreLinks, &Knowledge::default())
        .unwrap();
    scene.project.tie_together(&Knowledge::default());
    let inside = SequenceId::Compound(folded.compound);
    scene.project.enter_sequence(inside).unwrap();
    assert_eq!(scene.project.clip(second).unwrap().leads().count(), 0);
    close(&scene.course(second, OPACITY), &before, 0.11);
}

/// Свернули обоих: связь жива и внутри.
#[test]
fn a_folded_pair_stays_connected() {
    let mut scene = Scene::growing();
    let (first, second) = (scene.first, scene.second);
    scene.lead(at(first, SCALE), at(second, OPACITY), |_| {});
    let folded = scene
        .project
        .fold_into_compound(
            &[first, second],
            LinkPolicy::IgnoreLinks,
            &Knowledge::default(),
        )
        .unwrap();
    scene.project.tie_together(&Knowledge::default());
    let clip = scene
        .project
        .clip_in(SequenceId::Compound(folded.compound), second)
        .unwrap();
    assert!(clip.lead(OPACITY).is_some());
    let shown = clip.parameter_at(OPACITY, seconds(2.0)).unwrap();
    assert_eq!(shown.number(), Some(75.0));
}

/// Два клипа ведут друг друга разными ручками. Копии внутри копий не копятся от правки к правке.
#[test]
fn mutual_leads_do_not_grow() {
    let mut scene = Scene::growing();
    let (first, second) = (scene.first, scene.second);
    scene.lead(at(first, SCALE), at(second, SCALE), |_| {});
    scene.lead(at(second, ROTATION), at(first, ROTATION), |_| {});
    let size = |scene: &Scene| format!("{:?}", scene.project.clip(first).unwrap()).len();
    let usual = size(&scene);
    for step in 0..30 {
        let angle = f64::from(step) as f32;
        scene
            .project
            .set_clip_keyframe(second, ROTATION, seconds(1.0), angle)
            .unwrap();
        scene.project.tie_together(&Knowledge::default());
        assert!((scene.number(first, ROTATION, 5.0) - angle).abs() < 1e-3);
    }
    assert!(size(&scene) < usual * 2, "{} и {usual}", size(&scene));
}

/// Своё значение под связью «поверх» правится так, чтобы на экране вышло то, чего просили.
#[test]
fn a_knob_on_top_is_edited_by_what_is_seen() {
    let mut scene = Scene::growing();
    let (first, second) = (scene.first, scene.second);
    scene.lead(at(first, SCALE), at(second, ROTATION), |lead| {
        lead.way = LeadWay::OnTop;
        lead.scale = LeadScale::Numbers {
            from: [100.0, 200.0],
            to: [0.0, 30.0],
        };
    });
    let clip = scene.project.clip(second).unwrap();
    let own = clip.own_for_shown(ROTATION, 50.0.into(), seconds(9.0));
    assert_eq!(own, Some(20.0.into()));
    assert!(!clip.lead(ROTATION).unwrap().decides());
    let edited = scene
        .project
        .set_clip_keyframe(second, ROTATION, seconds(7.0), 20.0);
    edited.unwrap();
    scene.project.tie_together(&Knowledge::default());
    assert_eq!(scene.number(second, ROTATION, 9.0), 50.0);
}

#[test]
fn a_switched_off_lead_waits() {
    let mut scene = Scene::growing();
    let (first, second) = (scene.first, scene.second);
    scene.lead(at(first, SCALE), at(second, OPACITY), |lead| {
        lead.is_on = false
    });
    assert_eq!(scene.number(second, OPACITY, 2.5), 100.0);
}

/// Громкость и форму контура не ведут: первую правят своей линией.
#[test]
fn some_knobs_are_not_led() {
    let scene = scene();
    let clip = scene.project.clip(scene.first).unwrap();
    let volume = KeyframeParameter::Style(StyleParameter::Volume);
    assert!(!clip.takes_lead(volume) && !clip.leading_knobs().contains(&volume));
    let crop = KeyframeParameter::Style(StyleParameter::CropLeft);
    assert!(!clip.takes_lead(crop), "титр не обрезают");
    let axis = KeyframeParameter::Style(StyleParameter::PositionX);
    assert!(clip.leading_knobs().contains(&POSITION) && !clip.takes_lead(axis));
}

/// Предлагают только то, что человек видит у клипа: у песни вести нечему, у слоя — одна сила.
#[test]
fn each_kind_of_clip_offers_its_own_knobs() {
    use crate::model::{creative::EffectKind, effects::BuiltInEffect, fixtures::FixtureId};
    use crate::{model::media::MediaKind, test_support::fixture_project};
    let mut project = fixture_project(FixtureId::Demo);
    let blur = EffectKind::from(BuiltInEffect::GaussianBlur);
    let range = TimeRange::new(Time::ZERO, seconds(1.0)).unwrap();
    let place = project.layer_place(MediaKind::Video, range, None).unwrap();
    let layer = project.insert_effect_layer(blur, range, place).unwrap();
    let layer = layer.main.clip;
    for clip in project.tracks().iter().flat_map(|track| track.clips()) {
        let knobs = clip.leading_knobs();
        if clip.id() == layer {
            assert_eq!(knobs[0], OPACITY);
            let effects =
                |knob: &KeyframeParameter| matches!(knob, KeyframeParameter::Effect { .. });
            assert!(knobs[1..].iter().all(effects));
        } else if clip.has_material() && clip.stream() == MediaKind::Audio {
            assert_eq!(knobs, []);
        } else {
            assert!(knobs.contains(&POSITION));
        }
    }
}

/// Ведущую саму ведут: её ход берётся с того, что видно, а не с ползунка.
#[test]
fn the_course_of_a_led_leader_is_what_is_seen() {
    let mut scene = Scene::growing();
    let (first, second) = (scene.first, scene.second);
    scene.lead(at(first, SCALE), at(second, ROTATION), |_| {});
    let lead = scene
        .project
        .usual_lead(at(second, ROTATION), at(second, OPACITY));
    let LeadScale::Numbers { from, .. } = lead.unwrap().scale else {
        unreachable!()
    };
    assert_eq!(
        from,
        [45.0, 90.0],
        "второй титр начинается, когда первый уже вырос наполовину"
    );
}

/// Клип постоял, проехал и снова стоит: ключи встали там, где он едет, а не на краях.
#[test]
fn a_baked_path_has_no_idle_keys() {
    let mut scene = scene();
    let (first, second) = (scene.first, scene.second);
    for (moment, x) in [(4.0, 0.0), (6.0, 400.0)] {
        scene
            .project
            .set_clip_path_point(
                first,
                seconds(moment),
                MaskVector::new(x, 0.0),
                Bend::Corner,
            )
            .unwrap();
    }
    scene.lead(at(first, POSITION), at(second, POSITION), |_| {});
    let before = scene.course(second, POSITION);
    scene.project.bake_clip_lead(second, POSITION).unwrap();
    scene.project.tie_together(&Knowledge::default());
    let clip = scene.project.clip(second).unwrap();
    let keys = clip.keyframes().path().track().keys().iter();
    let at: Vec<_> = keys.map(|key| key.at.as_secs_f64()).collect();
    assert_eq!(at.len(), 2, "{at:?}");
    assert!(
        (at[0] - 2.0).abs() < 0.05 && (at[1] - 4.0).abs() < 0.05,
        "{at:?}"
    );
    close(&scene.course(second, POSITION), &before, 0.6);
}
