//! Сторож структуры: крейт зависит только от своего блока и от блоков с меньшим номером.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

/// Номер слоя из имени блока: `3-senses` даёт 3.
fn layer(block: &str) -> u32 {
    block
        .split_once('-')
        .and_then(|(number, _)| number.parse().ok())
        .expect("имя блока начинается с номера слоя")
}

#[test]
fn crates_depend_only_downwards() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut block_of = BTreeMap::new();
    let mut manifests = Vec::new();
    for block in fs::read_dir(root).unwrap().map(Result::unwrap) {
        let block_name = block.file_name().into_string().unwrap();
        for krate in fs::read_dir(block.path()).unwrap().map(Result::unwrap) {
            let Ok(manifest) = fs::read_to_string(krate.path().join("Cargo.toml")) else {
                continue;
            };
            let name = krate.file_name().into_string().unwrap();
            block_of.insert(name.clone(), block_name.clone());
            manifests.push((name, manifest));
        }
    }
    assert!(!manifests.is_empty(), "крейты не найдены");

    let mut wrong = Vec::new();
    for (name, manifest) in &manifests {
        let own = &block_of[name];
        for line in manifest.lines() {
            let dependency = line.split(['=', '.', ' ']).next().unwrap_or_default();
            let Some(theirs) = block_of.get(dependency) else {
                continue;
            };
            if theirs != own && layer(theirs) >= layer(own) {
                wrong.push(format!("{own}/{name} зависит от {theirs}/{dependency}"));
            }
        }
    }
    assert!(wrong.is_empty(), "зависимость вверх или вбок: {wrong:#?}");
}
