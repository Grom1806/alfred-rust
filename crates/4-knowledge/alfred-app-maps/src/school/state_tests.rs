//! Тесты школы программ.

use super::*;

#[test]
fn state_updates_are_read_modify_write_and_leave_no_temp_file() {
    let dir = std::env::temp_dir().join(format!("alfred-school-state-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let maps = MapStore::new(dir.join("maps"));
    let learned = Learned::default();
    let school = School {
        maps: &maps,
        learned: &learned,
        state: dir.join("state").join("school.json"),
    };
    assert!(school.update_state(|s| {
        s.done.insert("paint".into(), "1".into());
    }));
    assert!(school.update_state(|s| {
        s.done.insert("word".into(), "2".into());
    }));
    let st = school.read_state();
    assert_eq!(st.done.len(), 2, "правка не затёрла соседнюю");
    assert!(!dir.join("state").join("school.tmp").exists());
    let _ = fs::remove_dir_all(&dir);
}
