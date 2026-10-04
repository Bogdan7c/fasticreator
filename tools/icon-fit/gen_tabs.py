import os
import sys, pickle
S=os.path.dirname(os.path.abspath(__file__))
REPO=os.path.dirname(os.path.dirname(S))
OUT=os.path.join(REPO,'.local','icon-fit')
os.makedirs(OUT,exist_ok=True)
sys.path.insert(0,S)
import fit
g3=pickle.load(open(OUT+'/g3.pkl','rb')); g6=pickle.load(open(OUT+'/g6.pkl','rb'))
REST=[
 ('MEDIA','Вкладка Media в покое: контурная рамка с треугольником «play».',g6['tab_media_rest'],'Media'),
 ('AUDIO','Вкладка Audio: круг с нотой, разомкнутый справа сверху.',g3['tab_audio'],'Audio'),
 ('TEXT','Вкладка Text: буквы «TI» с засечками.',g3['tab_text'],'Text'),
 ('STICKERS','Вкладка Stickers: круг с отогнутым уголком.',g3['tab_stickers'],'Stickers'),
 ('EFFECTS','Вкладка Effects: контур звезды с искрой.',g3['tab_effects'],'Effects'),
 ('TRANSITIONS','Вкладка Transitions: два треугольника остриями друг к другу.',g3['tab_transitions'],'Transitions'),
 ('CAPTIONS','Вкладка Captions: рамка экрана со строками субтитров.',g3['tab_captions'],'Captions'),
]
ACTIVE=[
 ('MEDIA_ACTIVE','Вкладка Media выбрана: залитая рамка с вырезом-треугольником.',g3['tab_media'],'Media'),
 ('TEXT_ACTIVE','Вкладка Text выбрана: жирные буквы «TI».',g6['tab_text_active'],'Text'),
 ('EFFECTS_ACTIVE','Вкладка Effects выбрана: залитая звезда.',g6['tab_effects_active'],'Effects'),
 ('TRANSITIONS_ACTIVE','Вкладка Transitions выбрана: каждая половина «бабочки» залита наполовину.',g6['tab_transitions_active'],'Transitions'),
 ('CAPTIONS_ACTIVE','Вкладка Captions выбрана: залитая рамка с вырезами-строками.',g6['tab_captions_active'],'Captions'),
]
head='''//! Значки вкладок библиотеки, измеренные по эталону 9.5.0.4050 (см. `docs/ui-parity-measurements.md`).
//!
//! У вкладки два вида: контурный в покое и залитый, когда вкладка выбрана. У Audio и Stickers
//! выбранное состояние в эталоне не снято, поэтому они остаются контурными (см. `docs/icon-parity.md`).
//! Получены подгонкой штрихов под пиксели настоящего окна (`tools/icon-fit`).
//! Координаты — в точках внутри рамки значка.

use crate::glyph::{Glyph, Part};
use crate::icons::{IconKind, IconState};

'''
E=REST+ACTIVE
body=''.join(fit.rust(c,doc,e['parts'],e['stroke'],e['bbox'])+'\n' for c,doc,e,k in E)
match='''/// Значок вкладки для заданного состояния: выбранная вкладка берёт залитый вид, если он измерен.
pub fn for_kind(kind: IconKind, state: IconState) -> Option<&'static Glyph> {
    if state == IconState::Active {
        let active = match kind {
'''+''.join(f'            IconKind::{k} => Some(&{c}),\n' for c,doc,e,k in ACTIVE)+'''            _ => None,
        };
        if active.is_some() {
            return active;
        }
    }
    match kind {
'''+''.join(f'        IconKind::{k} => Some(&{c}),\n' for c,doc,e,k in REST)+'''        _ => None,
    }
}

/// Все значки этого модуля по именам: по ним строится лист сверки с эталоном.
pub const ALL: &[(&str, &Glyph)] = &[
'''+''.join(f'    ("{c.lower()}", &{c}),\n' for c,doc,e,k in E)+'];\n'
open(REPO+'/crates/fasticut-ui/src/glyphs/library_tabs.rs','w').write(head+body+match)
