//! Пробное задание: заголовок с авто-раскладкой и три карточки-экземпляра одного компонента.

use crate::ops::{OpsError, Spec, parse_reply};

const SAMPLE: &str = r##"{"name":"Проба Альфреда","ops":[
{"op":"create_style","id":"bg","name":"Фон","paint":"#0F172A"},
{"op":"create_style","id":"card","name":"Карточка","paint":"#1E293B"},
{"op":"create_style","id":"ink","name":"Текст","paint":"#F8FAFC"},
{"op":"create_style","id":"accent","name":"Акцент","paint":"#38BDF8"},
{"op":"create_style","id":"h1","name":"Заголовок","text":{"font":"Inter","size":48,"weight":700,"line_height":56}},
{"op":"create_style","id":"num","name":"Цифра","text":{"font":"Inter","size":40,"weight":700,"line_height":48}},
{"op":"create_style","id":"body","name":"Основной","text":{"font":"Inter","size":20,"weight":400,"line_height":32}},
{"op":"create_style","id":"soft","name":"Тень","effects":[{"color":"#00000040","y":8,"blur":24}]},
{"op":"create_frame","id":"root","name":"Обложка","w":1200,"h":"hug","fill":"@bg","layout":{"dir":"column","gap":40,"pad":64}},
{"op":"add_text","id":"title","parent":"root","text":"Альфред работает в Figma","style":"@h1","color":"@ink","w":"fill"},
{"op":"add_text","id":"sub","parent":"root","text":"Настоящие фреймы, стили и компоненты, а не картинка","style":"@body","color":"@ink","w":"fill"},
{"op":"create_frame","id":"row","parent":"root","name":"Показатели","w":"fill","h":"hug","layout":{"dir":"row","gap":24}},
{"op":"create_frame","id":"stat","parent":"row","name":"Карточка показателя","w":"fill","h":"hug","fill":"@card","radius":16,"effects":"@soft","layout":{"dir":"column","gap":8,"pad":32}},
{"op":"add_text","id":"value","parent":"stat","text":"8 pt","style":"@num","color":"@accent","w":"fill"},
{"op":"add_text","id":"label","parent":"stat","text":"Сетка отступов","style":"@body","color":"@ink","w":"fill"},
{"op":"create_component","from":"stat"},
{"op":"instance","id":"stat2","component":"stat","parent":"row","texts":{"value":"4 стиля","label":"Цвета из палитры"}},
{"op":"instance","id":"stat3","component":"stat","parent":"row","texts":{"value":"3 шт.","label":"Одинаковые карточки"}},
{"op":"select_and_zoom","targets":["root"]},
{"op":"export_png","node":"root"}
]}"##;

/// Пробное задание, прошедшее ту же проверку, что и ответы мозга.
///
/// # Errors
/// [`OpsError`], если образец разошёлся со словарём.
pub fn sample() -> Result<Spec, OpsError> {
    parse_reply(SAMPLE)
}
