//! Правка под мышью: просмотр показывает её до щелчка. В документ и историю она не попадает.
use super::blend::BlendPreview;
use crate::model::{ids::ClipId, project::Project, text::TextEdit};

#[derive(Debug, Clone, PartialEq)]
pub enum LivePreview {
    Blend(BlendPreview),
    /// Шрифт или стиль титров.
    Titles(Vec<(ClipId, TextEdit)>),
}

impl LivePreview {
    /// Документ, каким он станет после щелчка.
    pub fn applied_to(&self, project: &Project) -> Project {
        let mut project = project.clone();
        match self {
            Self::Blend(preview) => {
                for id in &preview.clips {
                    let Some(clip) = project.clip(*id) else {
                        continue;
                    };
                    let mut style = clip.style().clone();
                    style.blend = preview.mode;
                    // Запертый клип останется прежним: у него и список закрыт.
                    if let Err(error) = project.set_clip_style(*id, style) {
                        eprintln!("Blend preview: {error:?}");
                    }
                }
            }
            Self::Titles(edits) => {
                for (clip, edit) in edits {
                    if let Err(error) = project.edit_clip_text(*clip, edit.clone()) {
                        eprintln!("Title preview: {error:?}");
                    }
                }
            }
        }
        project
    }
}
