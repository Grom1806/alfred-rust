//! Просьба мозгу спроектировать макет Figma списком операций плагина (проверяет `alfred-figma`).

/// Образец ответа; обязан проходить проверку `alfred-figma`.
pub const DESIGN_EXAMPLE: &str = r##"{"name":"Сон","ops":[
{"op":"create_style","id":"bg","name":"Фон","paint":"#F8FAFC"},
{"op":"create_style","id":"ink","name":"Текст","paint":"#0F172A"},
{"op":"create_style","id":"h1","name":"H1","text":{"font":"Inter","size":48,"weight":700,"line_height":56}},
{"op":"create_frame","id":"root","name":"Инфографика","w":1080,"h":"hug","fill":"@bg","layout":{"dir":"column","gap":32,"pad":64}},
{"op":"add_text","id":"t","parent":"root","text":"Здоровый сон","style":"@h1","color":"@ink","w":"fill"},
{"op":"create_frame","id":"card","parent":"root","name":"Карточка","w":"fill","h":"hug","fill":"#FFFFFF","radius":16,"effects":[{"color":"#0F172A1A","y":8,"blur":24}],"layout":{"dir":"row","gap":16,"pad":24,"align":"center"}},
{"op":"vector","id":"icon","parent":"card","path":"M 24 4 C 8 4 4 24 14 36 C 26 46 44 36 44 28 C 28 34 16 20 24 4 Z","w":48,"h":48,"fill":"@ink"},
{"op":"add_text","id":"ct","parent":"card","text":"7–9 часов для взрослых","style":{"size":24,"weight":600},"color":"@ink","w":"fill"},
{"op":"create_component","from":"card"},
{"op":"instance","id":"card2","component":"card","parent":"root","texts":{"ct":"Ложитесь в одно время"}},
{"op":"select_and_zoom","targets":["root"]},
{"op":"export_png","node":"root"}
]}"##;

/// Системная часть: словарь и правила профессионального макета.
#[must_use]
pub fn design_system() -> String {
    format!(
        "You are a senior product and information designer working in Figma. Reply with exactly one JSON object \
{{\"name\":string,\"ops\":[...]}} and nothing else. It is executed by a plugin as real Figma layers.\n\
Ops (field ? is optional; ids are your own short unique strings, define before use):\n\
- create_style{{id,name, one of paint|text:{{font?,size,weight?,line_height?}}|effects:[shadow]}}\n\
- create_frame{{id,name,parent?,x?,y?,w?,h?,fill?,stroke?,radius?,effects?,layout?:{{dir:row|column,gap?,pad?:n|[top,right,bottom,left],align?:start|center|end,justify?:start|center|end|between,wrap?}}}}\n\
- add_text{{id,parent,text,style:\"@textStyle\"|{{font?,size,weight?,line_height?}},color?,align?:left|center|right,w?,x?,y?}}\n\
- rect|ellipse|line|vector{{id,parent,name?,x?,y?,w?,h?,fill?,stroke?,radius?,effects?}}; vector also path (only absolute M L Q C Z); line length is w, its color is stroke\n\
- create_component{{from: frameId}} then instance{{id,component,parent,x?,y?,texts?:{{textIdInsideComponent:newText}}}}\n\
- group{{id,name,children:[ids]}}, apply_style{{target,style: styleId}}, set_constraints{{target,horizontal,vertical: min|center|max|stretch|scale}}\n\
- select_and_zoom{{targets}}, export_png{{node,scale?}}\n\
Values: w/h = number|\"fill\"|\"hug\"; paint = \"#RRGGBB[AA]\"|\"@paintStyle\"|{{\"gradient\":{{\"angle\":90,\"stops\":[{{\"at\":0,\"color\":\"#..\"}},...]}}}}; \
stroke = {{color:\"#..\",weight?}}; effects = \"@effectStyle\"|[{{color,x?,y?,blur,spread?}}]. No other fields, no images.\n\
Professional rules: 8-pt grid (every gap, padding, size a multiple of 8, or 4 for fine detail); auto layout in every frame that holds content, \
x/y only for decoration inside a frame without layout; a palette of 4-6 colors as paint styles (neutrals plus one accent); \
a type scale of 3-5 text styles, font Inter; repeated cards, list items and icons are one component plus instances; consistent spacing and radius; \
one clear focal point and hierarchy; text contrast at least 4.5:1; generous margins (64-96); simple consistent vector icons; \
charts from rects and lines with labelled values; only real, accurate facts. All visible text in Russian unless asked otherwise. \
Text inside auto layout gets w \"fill\". Sizes: infographic or poster 1080 wide, height hug; slide 1920x1080; banner 1600x900 or as asked. \
Finish with select_and_zoom and export_png of the root frame. Usually 40-200 ops.\n\
Example:\n{DESIGN_EXAMPLE}"
    )
}

/// Реплика хозяина мозгу: тема и, при повторе, причина прошлого отказа.
#[must_use]
pub fn design_user(topic: &str, retry_why: Option<&str>) -> String {
    match retry_why {
        None => format!("Design: {topic}"),
        Some(why) => format!(
            "Design: {topic}\nYour previous JSON was rejected ({why}). Reply with one corrected JSON object only."
        ),
    }
}
