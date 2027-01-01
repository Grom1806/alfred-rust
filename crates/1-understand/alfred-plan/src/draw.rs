//! Рисование: строка плана `draw <тема> [@ программа]` и разовая просьба к мозгу «верни только SVG».
//!
//! Это не план из строк, а отдельный запрос: ответ мозга проверяет `alfred-draw` (безопасность и
//! рендер), при отказе просьба повторяется один раз с причиной (`draw_user`).

use alfred_domain::{ActionKind, Target};
use alfred_intent::AppCatalog;

use crate::PlanLine;

/// Сколько килобайт SVG принимается в обычном пути (проверка пропускает до 120).
pub const DRAW_MAX_KB: usize = 120;
/// Предел для мазков мышью.
const HAND_MAX_KB: usize = 24;
/// Самая длинная тема в строке плана, символов: протокол просит описывать документ подробно.
const MAX_TOPIC_CHARS: usize = 4000;

/// `draw <тема> [@ <программа>]`. `None` — слово не `draw`. Неизвестная программа — `Unknown`:
/// при сомнении лучше ничего не вставлять.
pub(crate) fn draw_line(word: &str, rest: &str, catalog: &AppCatalog) -> Option<PlanLine> {
    if !word.eq_ignore_ascii_case("draw") {
        return None;
    }
    let (topic, app) = match rest.rsplit_once(" @ ") {
        Some((topic, name)) => match alfred_intent::draw_app(name.trim(), catalog) {
            Some(app) => (topic, Some(app)),
            None => return Some(PlanLine::Unknown),
        },
        None => (rest, None),
    };
    let topic = topic.trim();
    Some(
        if topic.is_empty() || topic.chars().count() > MAX_TOPIC_CHARS {
            PlanLine::Unknown
        } else {
            PlanLine::Act(ActionKind::Draw {
                app,
                by_hand: false,
                topic: Target::new(topic),
            })
        },
    )
}

/// Системная часть просьбы. `by_hand` — мазки мышью в Paint (плоско и просто), иначе рисунок
/// уровня профессионального дизайнера, который рендерится локально.
#[must_use]
pub fn draw_system(by_hand: bool) -> String {
    if by_hand {
        return format!(
            "You are an illustrator. Reply with exactly one SVG element and nothing else: no prose, no markdown fences. \
Use viewBox=\"0 0 800 600\". At most {HAND_MAX_KB} KB. It is drawn with a mouse pencil: flat solid fills, at most 12 colors, \
no gradients, filters, masks, clip paths, images or text. Allowed: svg, g (translate and scale only), path (M L H V C Q S T Z), \
circle, ellipse, rect, line, polyline, polygon; fill, stroke, stroke-width. Background first, then large shapes, then details."
        );
    }
    format!(
        "You are a senior illustrator and information designer. Reply with exactly one SVG element and nothing else: \
no prose, no markdown fences. Use xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 1600 1000\" (tall infographic or poster: \
0 0 1200 1600; logo: 0 0 1200 1200), usually 10-40 KB, never over {DRAW_MAX_KB} KB.\n\
Make finished, professional work, not a child's drawing:\n\
- Composition first: one focal point, foreground, middle ground and background, balanced negative space, a harmonious palette.\n\
- Depth: linearGradient and radialGradient on sky, ground and objects; opacity for haze, light and reflections; \
soft shadows and glows built from radial gradients or a few layered translucent shapes; light from one direction.\n\
- Organic forms with cubic curves, many small varied details (texture, highlights, rim light), no uniform black outlines.\n\
- Infographic, banner, logo: strict grid, 64-80 px margins, clear hierarchy (title 56-72, numbers 48-64, body not under 20), \
cards with soft shadows, simple consistent icons made of shapes, real and accurate facts only, readable Russian text \
unless asked otherwise. Text never overflows or overlaps: a Cyrillic character is about 0.6 of font-size wide; \
break long lines into separate text elements. font-family=\"Segoe UI, Arial, sans-serif\".\n\
Allowed: svg, g, defs, path, rect, circle, ellipse, line, polyline, polygon, text, tspan, linearGradient, radialGradient, \
stop, clipPath, use (never pointing at something that contains another use). Presentation attributes or style=\"\". \
No script, style element, filter, mask, pattern, marker, image, foreignObject, animation or external links."
    )
}

/// Системная часть просьбы нарисовать сцену объектами: её исполняют инструменты программы с листом.
/// `ready` — подписи готовых фигур, которые эта программа умеет (данные из опытов).
#[must_use]
pub fn scene_system(ready: &[&str]) -> String {
    let mut out = String::from(
        "You are a master illustrator. Your picture is drawn by hand in a paint program: flat solid colors, \
later lines cover earlier ones. Someone who does not know the request must recognise the subject at once.\n\
Reply only with lines of this language, no prose, no fences. Sheet 1000 wide, 560 high, y grows down. \
Points are x,y without spaces inside. Colors #rrggbb.\n\
light left|right|top\n\
layer NAME\n\
band x y w h TOPCOLOR BOTTOMCOLOR STEPS  (sky, water, ground in 4-9 even strips)\n\
rect x y w h COLOR\n\
oval cx cy rx ry COLOR\n\
poly COLOR x,y x,y x,y ...  (filled, straight edges)\n\
blob COLOR x,y x,y x,y ...  (filled, smooth edge through the points)\n\
line COLOR WIDTH x,y x,y ...\n\
curve COLOR WIDTH x,y x,y ...  (smooth)\n\
thing NAME x y w h color1=#rrggbb color2=#rrggbb  then its parts, then: end\n\
Inside a thing coordinates and widths run 0..1000 inside its own box and COLOR is one of its color names. \
Put every object that has parts (tree, house, person, animal, boat, car) into a thing.\n\
again NAME x y w h [flip] [color1=#rrggbb]  repeats a finished thing elsewhere, smaller, mirrored or recolored.\n\
How to make it good:\n\
- Decide the focal point, make it large (a third to two thirds of the sheet) and give it the most detail. \
Get its silhouette and proportions right first: 8-25 points per main contour.\n\
- Order: background, far shapes, middle, focal object, foreground, then details and highlights. \
Far things are smaller, paler and closer to the horizon.\n\
- Every solid object gets a shade shape on the side away from the light, a highlight on the lit side and a cast \
shadow on the ground. Shade is a darker shape inside the contour, not an outline.\n\
- Neighbouring shapes differ clearly in lightness. No black outlines around everything.\n\
- At most 26 colors in the whole picture, bands included: reuse them. 60-160 lines. \
Shapes smaller than 6 units are invisible.\n\
- No text.\n",
    );
    if !ready.is_empty() {
        out.push_str(
            "- The program also has these ready shapes, names are data, use only where one fits exactly: \
ready \"NAME\" x y w h COLOR. Names: ",
        );
        for (i, name) in ready.iter().take(24).enumerate() {
            if i > 0 {
                out.push_str("; ");
            }
            out.extend(
                name.chars()
                    .filter(|c| !c.is_control() && *c != '"')
                    .take(40),
            );
        }
        out.push('\n');
    }
    out
}

/// Системная часть просьбы посмотреть на снимок своего рисунка и поправить его.
#[must_use]
pub fn scene_review_system() -> String {
    format!(
        "{}\nNOW YOU REVIEW YOUR OWN PICTURE. You get a photo of the sheet and the lines that were painted. \
Look at the photo as a stranger who was told nothing: what is it? If the subject is unmistakable and nothing looks \
broken, or if no photo is attached, reply with the single word ok.\n\
Otherwise reply only with lines of the same language that are painted ON TOP of the photo and fix the two or three \
worst problems: a wrong silhouette or proportion, a part that is detached, missing or hidden, the subject melting \
into the background, an empty main area. To erase, first paint the surroundings over the bad part, then paint the \
part anew. New lines cover whatever is under them, so do not repaint what is already good. Finished things may be \
repeated with: again NAME ... Use only colors from the painted lines. At most 50 lines.",
        scene_system(&[])
    )
}

/// Реплика к снимку рисунка: тема и нарисованные строки.
#[must_use]
pub fn scene_review_user(topic: &str, painted: &str) -> String {
    format!("The request was: {topic}\nPainted lines:\n{painted}")
}

/// Реплика хозяина мозгу: тема и, при повторе, причина прошлого отказа.
#[must_use]
pub fn draw_user(topic: &str, retry_why: Option<&str>) -> String {
    match retry_why {
        None => format!("Draw: {topic}"),
        Some(why) => format!(
            "Draw: {topic}\nYour previous SVG was rejected ({why}). Reply with one corrected SVG only."
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alfred_domain::AppId;

    fn p(line: &str) -> PlanLine {
        crate::parse_line(line, &AppCatalog::builtin())
    }

    fn draw(app: Option<&str>, topic: &str) -> PlanLine {
        PlanLine::Act(ActionKind::Draw {
            app: app.and_then(AppId::new),
            by_hand: false,
            topic: Target::new(topic),
        })
    }

    #[test]
    fn draw_line_takes_any_known_app() {
        assert_eq!(p("draw red fox"), draw(None, "red fox"));
        assert_eq!(
            p("DRAW infographic about sleep @ Figma"),
            draw(Some("figma"), "infographic about sleep")
        );
        assert_eq!(p("draw fox @ notepad"), draw(Some("notepad"), "fox"));
        let long = "столбцы и формулы, ".repeat(60);
        assert_eq!(
            p(&format!("draw {long} @ excel")),
            draw(Some("excel"), long.trim())
        );
        assert_eq!(p("draw"), PlanLine::Unknown);
        assert_eq!(p("draw fox @ no such program"), PlanLine::Unknown);
    }
}
