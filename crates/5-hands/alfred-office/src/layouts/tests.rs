use crate::contrast;
use crate::ops::{App, Op, parse_reply};

/// Все макеты разом, в каждой теме: принимаются проверкой и не выходят за слайд.
#[test]
fn every_layout_fits_the_slide_in_every_theme() {
    for theme in ["midnight", "paper", "forest", "sand"] {
        let reply = format!(
            r#"{{"name":"т","theme":"{theme}","slides":[
{{"layout":"title","title":"а","subtitle":"б"}},
{{"layout":"section","title":"а","text":"б"}},
{{"layout":"bullets","title":"а","items":["1","2","3","4","5","6"]}},
{{"layout":"cards","title":"а","cards":[{{"heading":"1","text":"т"}},{{"heading":"2"}},{{"heading":"3"}},{{"heading":"4"}}]}},
{{"layout":"stats","title":"а","stats":[{{"value":"8","label":"планет"}},{{"value":"1","label":"звезда"}}],"note":"н"}},
{{"layout":"compare","title":"а","left":{{"heading":"л","items":["1","2","3","4","5"]}},"right":{{"heading":"п","items":["1"]}}}},
{{"layout":"steps","title":"а","steps":[{{"heading":"1"}},{{"heading":"2"}},{{"heading":"3"}},{{"heading":"4"}},{{"heading":"5"}}]}},
{{"layout":"timeline","title":"а","events":[{{"when":"1","what":"а"}},{{"when":"2","what":"б"}},{{"when":"3","what":"в"}},{{"when":"4","what":"г"}},{{"when":"5","what":"д"}},{{"when":"6","what":"е"}}]}},
{{"layout":"table","title":"а","rows":[["а","б"],["1","2"]],"note":"н"}},
{{"layout":"chart","title":"а","kind":"column","categories":["x","y"],"series":[{{"name":"р","values":[1,2]}}],"takeaway":"в"}},
{{"layout":"quote","text":"а","author":"б"}}]}}"#
        );
        let spec = parse_reply(App::PowerPoint, &reply).unwrap();
        for op in &spec.ops {
            let (x, y, w, h) = match op {
                Op::Shape(s) => (s.x, s.y, s.w, s.h),
                Op::Textbox(t) => (t.x, t.y, t.w, t.h),
                _ => continue,
            };
            assert!(
                x >= 0.0 && y >= 0.0 && x + w <= 960.1 && y + h <= 540.1,
                "{op:?}"
            );
        }
    }
    for theme in [
        super::Theme::Midnight,
        super::Theme::Paper,
        super::Theme::Forest,
        super::Theme::Sand,
    ] {
        let p = theme.palette();
        let pairs = [
            (p.text, p.back),
            (p.text, p.card),
            (p.muted, p.card),
            (p.on_accent, p.accent),
        ];
        for (ink, back) in pairs {
            let ratio = contrast::worst(contrast::parse(ink), &[contrast::parse(back)]);
            assert!(ratio >= contrast::NORMAL_TEXT, "{ink} on {back}: {ratio}");
        }
        for back in [p.back, p.card] {
            let ratio = contrast::worst(contrast::parse(p.accent), &[contrast::parse(back)]);
            assert!(
                ratio >= contrast::LARGE_TEXT,
                "{} on {back}: {ratio}",
                p.accent
            );
        }
    }
    let crowded = r#"{"name":"т","slides":[{"layout":"cards","title":"а","cards":[]}]}"#;
    assert!(parse_reply(App::PowerPoint, crowded).is_err());
}

#[test]
fn readable_things_are_pulled_back_onto_the_slide() {
    let reply = r#"{"name":"т","ops":[{"op":"add_slide"},{"op":"textbox","x":900,"y":500,"w":300,"h":100,"text":"а"}]}"#;
    let spec = parse_reply(App::PowerPoint, reply).unwrap();
    let Some(Op::Textbox(t)) = spec.ops.last() else {
        panic!("{spec:?}");
    };
    assert!((t.x - 660.0).abs() < 0.1 && (t.y - 440.0).abs() < 0.1);
}
