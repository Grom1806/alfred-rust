//! Пробные задания для `alfred --office-test`.

use crate::ops::{App, OpsError, Spec, parse_reply};

const DECK: &str = r##"{"name":"Проверка PowerPoint","ops":[
{"op":"add_slide","layout":"title","title":"Здоровый сон","subtitle":"Как спать и высыпаться"},
{"op":"set_background","color":"#F8FAFC"},
{"op":"add_slide","layout":"title_only","title":"Сон в цифрах"},
{"op":"shape","id":"c1","kind":"rounded","x":48,"y":130,"w":272,"h":120,"fill":"#1E3A8A","shadow":true,"radius":0.1,"text":"7–9 ч\nнорма для взрослых","size":24,"bold":true,"color":"#FFFFFF","align":"center"},
{"op":"shape","id":"c2","kind":"rounded","x":344,"y":130,"w":272,"h":120,"fill":"#0F766E","shadow":true,"radius":0.1,"text":"90 мин\nодин цикл сна","size":24,"bold":true,"color":"#FFFFFF","align":"center"},
{"op":"shape","id":"c3","kind":"rounded","x":640,"y":130,"w":272,"h":120,"fill":"#9A3412","shadow":true,"radius":0.1,"text":"18 °C\nкомфорт в спальне","size":24,"bold":true,"color":"#FFFFFF","align":"center"},
{"op":"align","ids":["c1","c2","c3"],"how":"top"},
{"op":"distribute","ids":["c1","c2","c3"],"dir":"horizontal"},
{"op":"animation","id":"c1","entrance":"fade"},
{"op":"animation","id":"c2","entrance":"fade"},
{"op":"animation","id":"c3","entrance":"fade"},
{"op":"chart","type":"column","x":48,"y":280,"w":864,"h":230,"categories":["Пн","Вт","Ср","Чт","Пт"],"series":[{"name":"Часы сна","values":[6.5,7,7.5,6,8]}],"colors":["#1E3A8A"],"labels":true}
]}"##;

const DOCUMENT: &str = r##"{"name":"Проверка Word","ops":[
{"op":"styles","font":"Calibri","size":11,"heading_color":"#1E3A8A"},
{"op":"page_setup","margin_cm":2},
{"op":"paragraph","text":"Отчёт о сне","style":"title"},
{"op":"toc"},
{"op":"heading","level":1,"text":"Итоги недели"},
{"op":"paragraph","text":"Средняя продолжительность сна — 7 часов."},
{"op":"bullets","items":["Ложиться в одно время","Без телефона за час до сна"]},
{"op":"table","data":[["День","Часы"],["Пн","6,5"],["Вт","7"]]},
{"op":"heading","level":1,"text":"График"},
{"op":"chart","type":"line","categories":["Пн","Вт","Ср"],"series":[{"name":"Часы","values":[6.5,7,7.5]}],"colors":["#0F766E"],"title":"Сон по дням"}
]}"##;

const BOOK: &str = r##"{"name":"Проверка Excel","ops":[
{"op":"range","at":"A1","values":[["Месяц","Доход","Расход","Остаток"],["Январь",1200,900,"=B2-C2"],["Февраль",1350,1000,"=B3-C3"],["Март",1500,1100,"=B4-C4"]]},
{"op":"list_object","range":"A1:D4","style":"medium"},
{"op":"number_format","range":"B2:D4","format":"#,##0"},
{"op":"conditional","range":"D2:D4","rule":"data_bar"},
{"op":"chart","type":"column","range":"A1:C4","title":"Доход и расход","colors":["#1E3A8A","#9A3412"],"x":360,"y":20},
{"op":"freeze","rows":1},
{"op":"autofit","range":"A1:D4"}
]}"##;

/// Пробное задание; проходит ту же проверку, что и ответ мозга.
pub fn sample(app: App) -> Result<Spec, OpsError> {
    let json = match app {
        App::PowerPoint => DECK,
        App::Word => DOCUMENT,
        App::Excel => BOOK,
    };
    parse_reply(app, json)
}
