//! Поддельный `PowerPoint` с одной презентацией: что удаляется и закрывается при возврате.

use std::cell::{Cell, RefCell};

use super::deck_undo::{Change, Snapshot, restore, take};
use super::excel_backup::RestoreError;
use super::{Session, Val};
use crate::com::{Com, ComError};

#[derive(Default)]
struct Deck {
    /// Текст, который читается на первом слайде (меняет «хозяин»).
    edited: Cell<bool>,
    log: RefCell<Vec<String>>,
}

impl Com for Deck {
    type Obj = String;

    fn attach(&self, _: &str) -> Result<String, ComError> {
        Ok("app".to_owned())
    }

    fn create(&self, prog_id: &str) -> Result<String, ComError> {
        self.attach(prog_id)
    }

    fn call(
        &self,
        obj: &String,
        name: &str,
        args: &[Val<String>],
    ) -> Result<Val<String>, ComError> {
        let arg = match args.first() {
            Some(Val::Int(i)) => i.to_string(),
            _ => String::new(),
        };
        if matches!(name, "Delete" | "Close" | "SaveCopyAs") {
            self.log.borrow_mut().push(format!("{obj}.{name}"));
        }
        if let ("InsertFromFile", [_, Val::Int(after), Val::Int(at), _]) = (name, args) {
            self.log
                .borrow_mut()
                .push(format!("{name} после {after}: {at}-й из копии"));
        }
        Ok(match name {
            "Count" if obj.ends_with(".Slides") => Val::Int(2),
            "Count" => Val::Int(1),
            "SlideID" => Val::Int(obj.trim_start_matches("slide").parse().unwrap_or(0)),
            "FullName" => Val::Str("Презентация1".to_owned()),
            "Left" | "Top" | "Width" | "Height" => Val::Num(1.0),
            "HasTextFrame" => Val::Int(-1),
            "Text" if self.edited.get() && obj.starts_with("slide1.") => {
                Val::Str("правка".to_owned())
            }
            "SlideIndex" => Val::Int(2),
            // Слайда 3 в презентации уже нет: его удалили.
            "FindBySlideID" if arg == "3" => return Err(ComError::Failed("нет".to_owned())),
            "FindBySlideID" => Val::Obj(format!("slide{arg}")),
            _ => Val::Obj(format!("{obj}.{name}")),
        })
    }

    fn put(&self, _: &String, _: &str, _: &[Val<String>], _: Val<String>) -> Result<(), ComError> {
        Ok(())
    }
}

fn slides() -> Vec<String> {
    vec!["slide1".to_owned(), "slide2".to_owned()]
}

#[test]
fn only_our_untouched_work_is_removed() {
    // Открытая хозяином презентация: правленый слайд остаётся.
    let fake = Deck::default();
    let s = Session { com: &fake };
    let mut built = take(&s, &"deck".to_owned(), false, &slides(), Vec::new(), None).unwrap();
    fake.edited.set(true);
    assert_eq!(restore(&fake, &mut built), Err(RestoreError::SomeKept));
    assert!(fake.log.borrow()[0].ends_with(".SaveCopyAs"));
    assert_eq!(fake.log.borrow()[1..], ["slide2.Delete"]);

    // Новая презентация: закрывается только нетронутая.
    let fake = Deck::default();
    let s = Session { com: &fake };
    let mut built = take(&s, &"deck".to_owned(), true, &slides(), Vec::new(), None).unwrap();
    fake.edited.set(true);
    assert_eq!(restore(&fake, &mut built), Err(RestoreError::DeckChanged));
    assert!(fake.log.borrow().is_empty());
    fake.edited.set(false);
    assert_eq!(restore(&fake, &mut built), Ok(true));
    assert!(fake.log.borrow()[0].ends_with(".SaveCopyAs"));
    assert!(fake.log.borrow()[1].ends_with(".Close"));
}

#[test]
fn a_deleted_slide_comes_back_from_the_copy() {
    let fake = Deck::default();
    let s = Session { com: &fake };
    let journal = vec![Change::Deleted {
        slide: 3,
        was: 2,
        color: None,
    }];
    let copy = Snapshot {
        path: "копия.pptx".to_owned(),
        order: vec![1, 2, 3],
    };
    let deck = "deck".to_owned();
    let mut built = take(&s, &deck, false, &[], journal, Some(copy)).unwrap();
    assert_eq!(restore(&fake, &mut built), Ok(true));
    assert_eq!(
        fake.log.borrow()[1..],
        ["InsertFromFile после 2: 3-й из копии"]
    );
}

#[test]
fn a_deck_is_checked_against_the_request_by_everything_written_on_it() {
    let spec = crate::parse_reply(
        crate::App::PowerPoint,
        r#"{"name":"т","slides":[{"layout":"chart","title":"Расходы","kind":"column","categories":["Аренда","Еда"],"series":[{"name":"р","values":[500,300]}]}]}"#,
    )
    .unwrap();
    let said: Vec<String> = spec.ops.iter().flat_map(super::said::texts).collect();
    let gaps = super::said::missing("аренда 500, еда 300, такси 70", &said);
    assert_eq!(gaps, ["нет числа 70", "нет строки «так…»"]);
    for request in ["добавь на слайд 12", "про Windows 11", "топ 10 городов"]
    {
        assert_eq!(super::said::missing(request, &said), [] as [String; 0]);
    }
}

/// Открытая презентация из одного слайда с одной надписью: записанное читается обратно.
#[derive(Default)]
struct Open {
    values: RefCell<std::collections::HashMap<String, Val<String>>>,
}

const WORDS: &str = "box.TextFrame.TextRange.Text";

impl Com for Open {
    type Obj = String;

    fn attach(&self, _: &str) -> Result<String, ComError> {
        Ok("app".to_owned())
    }

    fn create(&self, prog_id: &str) -> Result<String, ComError> {
        self.attach(prog_id)
    }

    fn call(&self, obj: &String, name: &str, _: &[Val<String>]) -> Result<Val<String>, ComError> {
        let path = format!("{obj}.{name}");
        if let Some(value) = self.values.borrow().get(&path) {
            return Ok(value.clone());
        }
        Ok(match name {
            "Count" if obj.ends_with(".Hyperlinks") => Val::Int(0),
            "Count" | "SlideID" | "SlideIndex" => Val::Int(1),
            "Id" => Val::Int(2),
            "Left" | "Top" | "Width" | "Height" => Val::Num(1.0),
            "HasTextFrame" => Val::Int(-1),
            "SlideWidth" => Val::Num(960.0),
            "SlideHeight" => Val::Num(540.0),
            "FullName" => Val::Str("Отчёт".to_owned()),
            "FindBySlideID" => Val::Obj("slide".to_owned()),
            "Item" if obj.ends_with(".Presentations") => Val::Obj("deck".to_owned()),
            "Item" if obj.ends_with(".Slides") => Val::Obj("slide".to_owned()),
            "Item" if obj.ends_with(".Shapes") => Val::Obj("box".to_owned()),
            _ => Val::Obj(path),
        })
    }

    fn put(
        &self,
        obj: &String,
        name: &str,
        _: &[Val<String>],
        value: Val<String>,
    ) -> Result<(), ComError> {
        self.values
            .borrow_mut()
            .insert(format!("{obj}.{name}"), value);
        Ok(())
    }
}

#[test]
fn an_edit_of_the_owner_s_slide_is_undone_unless_they_changed_it_again() {
    let _one = super::alone();
    let spec = crate::parse_reply(
        crate::App::PowerPoint,
        r#"{"name":"т","ops":[{"op":"edit","slide":1,"shape":2,"text":"новый"}]}"#,
    )
    .unwrap();
    for owner_changed in [false, true] {
        let fake = Open::default();
        let old = Val::Str("старый".to_owned());
        fake.values
            .borrow_mut()
            .insert(WORDS.to_owned(), old.clone());
        // Правка идёт только по карте: без неё слайды по номерам не названы.
        let map = crate::deck_map(&fake, false).unwrap().unwrap();
        let report = super::run_job(
            &fake,
            crate::App::PowerPoint,
            &spec,
            super::Options {
                deck: Some(map.pin),
                ..super::Options::default()
            },
            &|| false,
            &|| {},
        )
        .unwrap();
        assert_eq!(report.failed, []);
        let id = crate::take_fresh().expect("правку есть чем вернуть");
        if owner_changed {
            let mine = Val::Str("хозяйский".to_owned());
            fake.values
                .borrow_mut()
                .insert(WORDS.to_owned(), mine.clone());
            assert_eq!(crate::restore(&fake, id), Err(RestoreError::DeckChanged));
            assert_eq!(fake.values.borrow()[WORDS], mine);
        } else {
            assert_eq!(crate::restore(&fake, id), Ok(true));
            assert_eq!(fake.values.borrow()[WORDS], old);
        }
    }
}

#[test]
fn a_slide_added_by_the_same_job_can_be_named_by_the_next_number() {
    let _one = super::alone();
    let run = |number: u8| {
        let ops = format!(
            r#"{{"name":"т","ops":[{{"op":"add_slide","layout":"blank"}},{{"op":"on_slide","slide":{number}}},{{"op":"textbox","x":80,"y":80,"w":300,"h":60,"text":"итог"}}]}}"#
        );
        let spec = crate::parse_reply(crate::App::PowerPoint, &ops).unwrap();
        let fake = Open::default();
        let map = crate::deck_map(&fake, false).unwrap().unwrap();
        let options = super::Options {
            deck: Some(map.pin),
            ..super::Options::default()
        };
        super::run_job(
            &fake,
            crate::App::PowerPoint,
            &spec,
            options,
            &|| false,
            &|| {},
        )
        .unwrap()
        .failed
        .len()
    };
    assert_eq!(run(2), 0);
    // Такого слайда нет ни в карте, ни среди новых.
    assert!(run(3) > 0);
}

#[test]
fn the_map_names_slides_and_shapes_the_way_edits_refer_to_them() {
    // Метка последней карты одна на программу: чужая проверка в эту секунду её потеряла бы.
    let _one = super::alone();
    let fake = Open::default();
    fake.values
        .borrow_mut()
        .insert(WORDS.to_owned(), Val::Str("Итоги года".to_owned()));
    let map = crate::deck_map(&fake, false).unwrap().unwrap();
    assert!(
        map.text.contains("Slide 1") && map.text.contains("shape 2"),
        "{map:?}"
    );
}

#[test]
fn mixed_formatting_is_not_reported_as_fully_returned() {
    let _one = super::alone();
    let spec = crate::parse_reply(
        crate::App::PowerPoint,
        r#"{"name":"т","ops":[{"op":"edit","slide":1,"shape":2,"size":30}]}"#,
    )
    .unwrap();
    let fake = Open::default();
    let mut values = fake.values.borrow_mut();
    values.insert(
        "box.TextFrame.TextRange.Font.Size".to_owned(),
        Val::Num(18.0),
    );
    values.insert("box.TextFrame.TextRange.Runs.Count".to_owned(), Val::Int(3));
    drop(values);
    let map = crate::deck_map(&fake, false).unwrap().unwrap();
    let options = super::Options {
        deck: Some(map.pin),
        ..super::Options::default()
    };
    super::run_job(
        &fake,
        crate::App::PowerPoint,
        &spec,
        options,
        &|| false,
        &|| {},
    )
    .unwrap();
    let id = crate::take_fresh().expect("правку есть чем вернуть");
    assert_eq!(crate::restore(&fake, id), Err(RestoreError::Partly));
}
