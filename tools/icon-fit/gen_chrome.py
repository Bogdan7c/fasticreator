import os
import sys, pickle
S=os.path.dirname(os.path.abspath(__file__))
REPO=os.path.dirname(os.path.dirname(S))
OUT=os.path.join(REPO,'.local','icon-fit')
os.makedirs(OUT,exist_ok=True)
sys.path.insert(0,S)
import fit
g4=pickle.load(open(OUT+'/g4.pkl','rb'))
E=[
 ('LAYOUT','Макет окна: рамка с горизонтальным и коротким вертикальным разделителями.',g4['layout'],'Layout'),
 ('KEYBOARD','Клавиатура: рамка с двумя рядами клавиш.',g4['keyboard'],'Keyboard'),
 ('MINIMIZE','Свернуть окно: плоская полоса.',g4['minimize'],'Minimize'),
 ('MAXIMIZE','Развернуть окно: квадрат с тонкой линией.',g4['maximize'],'Maximize'),
 ('CLOSE','Закрыть окно: две диагонали.',g4['close'],'Close'),
 ('MENU_BARS','Меню: три горизонтальные полосы.',g4['menu_bars'],'Menu'),
 ('PLAY','Воспроизведение: закрашенный треугольник.',g4['play'],'Play'),
 ('FIT_FRAME','Вписать кадр: четыре угла рамки и лупа.',g4['fit_frame'],'FitFrame'),
]
head='''//! Значки верхней панели, окна и транспорта превью, измеренные по эталону 9.5.0.4050
//! (см. `docs/ui-parity-measurements.md`).
//!
//! Получены подгонкой штрихов под пиксели настоящего окна (`tools/icon-fit`); ошибка каждого
//! значка записана в `docs/icon-parity.md`. Координаты — в точках внутри рамки значка.

use crate::glyph::{Glyph, Part};
use crate::icons::IconKind;

'''
body=''.join(fit.rust(c,doc,e['parts'],e['stroke'],e['bbox'])+'\n' for c,doc,e,k in E)
match='''/// Значок для вида кнопки, если он уже описан таблицей.
pub fn for_kind(kind: IconKind) -> Option<&'static Glyph> {
    match kind {
'''+''.join(f'        IconKind::{k} => Some(&{c}),\n' for c,doc,e,k in E)+'''        _ => None,
    }
}

/// Все значки этого модуля по именам: по ним строится лист сверки с эталоном.
pub const ALL: &[(&str, &Glyph)] = &[
'''+''.join(f'    ("{c.lower()}", &{c}),\n' for c,doc,e,k in E)+'];\n'
open(REPO+'/crates/fasticut-ui/src/glyphs/window_chrome.rs','w').write(head+body+match)
