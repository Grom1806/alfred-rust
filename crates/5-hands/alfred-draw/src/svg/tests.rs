//! Тесты разбора SVG.

use super::*;

const SAMPLE: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 50">
  <rect width="100" height="50" fill="#87ceeb"/>
  <g transform="translate(10,5) scale(2)" fill="red" stroke="#000" stroke-width="1">
    <circle cx="10" cy="10" r="5"/>
    <path d="M0 0 L10 0 H20 V10 Q25 15 20 20 C15 25 5 25 0 20 z"/>
  </g>
  <defs><rect width="5" height="5"/></defs>
</svg>"##;

#[test]
fn parses_shapes_styles_and_transforms() {
    let s = parse_svg(SAMPLE).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!((s.w, s.h), (100.0, 50.0));
    // Фон, круг и путь; `defs` не рисуется.
    assert_eq!(s.shapes.len(), 3);
    assert_eq!(s.shapes[0].fill, Some(Rgb(0x87, 0xce, 0xeb)));
    let circle = &s.shapes[1];
    assert_eq!(circle.fill, Some(Rgb(255, 0, 0)));
    assert_eq!(circle.stroke, Some(Rgb(0, 0, 0)));
    assert!((circle.stroke_w - 2.0).abs() < 1.0e-4);
    // Центр круга (10,10) -> translate(10,5) scale(2) -> (30,25).
    let (sx, sy) = circle.subs[0]
        .pts
        .iter()
        .fold((0.0, 0.0), |a, p| (a.0 + p.x, a.1 + p.y));
    let n = circle.subs[0].pts.len() as f32;
    assert!((sx / n - 30.0).abs() < 0.5 && (sy / n - 25.0).abs() < 0.5);
    // Кривые разложены в несколько точек.
    assert!(s.shapes[2].subs[0].pts.len() > 8);
    assert!(s.shapes[2].subs[0].closed);
}

#[test]
fn refuses_oversized_unsupported_and_runaway_input() {
    let big = format!(
        "<svg viewBox=\"0 0 1 1\">{}</svg>",
        " ".repeat(MAX_SVG_BYTES)
    );
    assert_eq!(parse_svg(&big), Err(SvgError::TooBig(MAX_SVG_BYTES)));
    let rot = r#"<svg viewBox="0 0 9 9"><rect width="3" height="3" transform="rotate(5)"/></svg>"#;
    assert!(matches!(parse_svg(rot), Err(SvgError::Unsupported(_))));
    let many = format!(
        "<svg viewBox=\"0 0 9 9\">{}</svg>",
        "<rect width=\"1\" height=\"1\"/>".repeat(MAX_SHAPES + 1)
    );
    assert!(parse_svg(&many).is_err());
    // Один путь из ломаной на сотни тысяч точек упирается в предел точек.
    let pts = "1,1 ".repeat(MAX_POINTS + 10);
    let poly =
        format!("<svg viewBox=\"0 0 9 9\"><polyline points=\"{pts}\" stroke=\"red\"/></svg>");
    assert!(poly.len() > MAX_SVG_BYTES || parse_svg(&poly) == Err(SvgError::TooManyPoints));
    assert_eq!(
        parse_svg("<svg viewBox=\"0 0 9 9\"></svg>"),
        Err(SvgError::Empty)
    );
    assert!(parse_svg("hello").is_err());
}
