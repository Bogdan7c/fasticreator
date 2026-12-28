//! Узлы графа звука глазами документа: какие из них играют ноты, а какие ложатся в список эффектов клипа.
//!
//! Описывает узлы крейт `sound`. Инструмент клип ставит сам, а обработка — такой же эффект, как остальные: ключи, формулы,
//! связи и запись в проект у неё общие с ними.
use effect_catalog::{Effect, EffectFiles, SoundEffect, built_in};
use property::Id;
use sound::{Node, NodeFiles, NodeKind, ReachFrom};
use std::sync::{Arc, LazyLock};

/// Чьи это узлы: под этим именем поставщика инструмент записан в проекте.
pub const OUR_PROVIDER: &str = "fasticreator";

/// Инструменты в том порядке, в каком их предлагает библиотека. Остальные генераторы годятся для проверок и графов, и по
/// имени проект их принимает.
const OFFERED_INSTRUMENTS: [&str; 6] = ["pad", "bell", "bass", "wind", "drum", "impact"];
/// То же с обработками.
const OFFERED_EFFECTS: [&str; 6] = ["reverb", "echo", "filter", "chorus", "saturate", "stereo"];

/// Инструмент по имени узла. `None` — такого здесь нет, или этот узел сам не звучит.
pub fn instrument(kind: &str) -> Option<&'static Node> {
    sound::built_in_node(Id::new(kind)?).filter(|node| node.kind() == NodeKind::Generator)
}

/// Инструменты, которые предлагают человеку.
pub fn offered_instruments() -> impl Iterator<Item = &'static Node> {
    OFFERED_INSTRUMENTS.into_iter().filter_map(instrument)
}

/// Чем инструмент начинает звучать.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Wakes {
    /// Звучит всё время, пока идёт клип: ветер.
    Itself,
    /// Нотами или ударами.
    WhenPlayed,
}

pub fn wakes(node: &Node) -> Wakes {
    if node.notes().is_none() && node.hits().is_none() {
        Wakes::Itself
    } else {
        Wakes::WhenPlayed
    }
}

/// Держится ли нота, пока её не отпустят. У колокола и барабана звук отмерен от удара, и длина ноты на него не влияет.
pub fn holds_notes(node: &Node) -> bool {
    let port = node.notes();
    port.is_some_and(|port| port.reach_from == ReachFrom::Release)
}

/// Обработки: узлы, которым хватает одного входа. Узлу, которому нужен ещё и чужой звук, в списке клипа взять его негде.
static EFFECTS: LazyLock<Vec<Arc<Effect>>> = LazyLock::new(|| {
    let nodes = sound::built_in().iter();
    let fits = |node: &&Node| {
        let mut inputs = node.inputs().iter();
        node.kind() == NodeKind::Effect
            && inputs.next().is_some()
            && inputs.all(|input| !input.is_required)
    };
    nodes.filter(fits).map(effect_of).map(Arc::new).collect()
});

fn effect_of(node: &Node) -> Effect {
    let NodeFiles {
        description,
        shader,
    } = node.files();
    Effect::of_sound(SoundEffect {
        id: node.id(),
        version: node.version(),
        name: node.name(),
        about: node.about(),
        author: node.author(),
        license: node.license(),
        knobs: node.knobs(),
        files: EffectFiles::new(description, [(NodeFiles::SHADER, &**shader)]),
    })
}

/// Обработка звука, которую считает граф. `None` — такой нет.
pub fn effect(id: Id) -> Option<&'static Arc<Effect>> {
    EFFECTS.iter().find(|effect| effect.id() == id)
}

/// Узел, которым считается эффект. `None` — его считает не граф.
pub fn node_of(effect: &Effect) -> Option<&'static Node> {
    self::effect(effect.id())?;
    sound::built_in_node(effect.id())
}

/// Все обработки, сначала те, что предлагают человеку.
pub fn effects() -> impl Iterator<Item = &'static Arc<Effect>> {
    let offered = offered_effects();
    let is_other = |effect: &&Arc<Effect>| !OFFERED_EFFECTS.contains(&effect.id().as_str());
    offered.chain(EFFECTS.iter().filter(is_other))
}

pub fn offered_effects() -> impl Iterator<Item = &'static Arc<Effect>> {
    let named = OFFERED_EFFECTS.into_iter().filter_map(Id::new);
    named.filter_map(effect)
}

/// Эффект, который приходит с программой: из каталога или из узлов звука. Имена у них общие.
pub fn known_effect(id: Id) -> Option<&'static Arc<Effect>> {
    built_in::effect(id).or_else(|| effect(id))
}

#[cfg(test)]
mod tests {
    use super::*;
    use effect_catalog::EffectTarget;

    #[test]
    fn nodes_become_instruments_and_effects() {
        assert_eq!(offered_instruments().count(), OFFERED_INSTRUMENTS.len());
        assert_eq!(offered_effects().count(), OFFERED_EFFECTS.len());
        assert!(instrument("reverb").is_none() && instrument("nothing").is_none());
        for effect in effects() {
            assert!(
                built_in::effect(effect.id()).is_none(),
                "имена не повторяются"
            );
            assert_eq!(effect.target(), EffectTarget::Sound);
            let node = node_of(effect).unwrap();
            assert_eq!(node.knobs(), effect.knobs());
        }
        // Приглушению нужен чужой звук, а складывать клипу нечего.
        for other in ["duck", "mixer", "pad"] {
            assert!(effect(Id::new(other).unwrap()).is_none(), "{other}");
        }
    }

    #[test]
    fn wind_blows_by_itself_and_a_bell_is_not_held() {
        let of = |kind: &str| instrument(kind).unwrap();
        assert_eq!(wakes(of("wind")), Wakes::Itself);
        assert_eq!(wakes(of("drum")), Wakes::WhenPlayed);
        let held: Vec<_> = offered_instruments()
            .filter(|node| holds_notes(node))
            .collect();
        let held: Vec<_> = held.iter().map(|node| node.id().as_str()).collect();
        assert_eq!(held, ["pad", "bass"]);
    }
}
