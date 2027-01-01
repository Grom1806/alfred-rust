//! Тесты словаря операций.

use super::*;

fn job(ops: &str) -> Result<Spec, OpsError> {
    parse_reply(&format!(r#"{{"name":"t","ops":[{ops}]}}"#))
}

const FRAME: &str = r#"{"op":"create_frame","id":"f","name":"F","w":100,"h":100}"#;

#[test]
fn unknown_and_oversize_ops_are_rejected() {
    assert!(job(FRAME).is_ok());
    for bad in [
        r#"{"op":"eval","code":"x"}"#.to_owned(),
        r#"{"op":"create_frame","id":"f","name":"F","script":"x"}"#.to_owned(),
        r#"{"op":"export_png","node":"f","path":"C:/x.png"}"#.to_owned(),
        format!(
            r#"{{"op":"add_text","id":"t","parent":"f","style":{{"size":12}},"text":"{}"}}"#,
            "а".repeat(MAX_TEXT_CHARS + 1)
        ),
        r#"{"op":"vector","id":"v","parent":"f","path":"M 0 0 A 1 1 0 0 1 2 2"}"#.to_owned(),
        r#"{"op":"rect","id":"r","parent":"nowhere"}"#.to_owned(),
    ] {
        assert!(job(&format!("{FRAME},{bad}")).is_err(), "{bad:.80}");
    }
    let many = vec![r#"{"op":"select_and_zoom","targets":["f"]}"#; MAX_OPS];
    assert!(job(&format!("{FRAME},{}", many.join(","))).is_err());
}
