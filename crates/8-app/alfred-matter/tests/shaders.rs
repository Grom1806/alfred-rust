//! Готовые программы видеокарты собраны из тех исходников, что лежат рядом, и с тех пор целы.

use std::collections::BTreeMap;
use std::error::Error;
use std::fmt::Write;
use std::path::Path;

use sha1::{Digest, Sha1};

#[test]
fn shaders_are_the_ones_that_were_built() -> Result<(), Box<dyn Error>> {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("shaders");
    let mut lying = BTreeMap::new();
    for file in std::fs::read_dir(&folder)? {
        let path = file?.path();
        let ready = match path.extension().and_then(|kind| kind.to_str()) {
            Some("dxbc") => true,
            Some("hlsl" | "hlsli") => false,
            _ => continue,
        };
        let mut bytes = std::fs::read(&path)?;
        if !ready {
            // Перевод строки в Windows другой, на смысл он не влияет.
            bytes.retain(|byte| *byte != b'\r');
        }
        let mut hash = String::new();
        for byte in Sha1::digest(&bytes) {
            write!(hash, "{byte:02x}")?;
        }
        let name = path.file_name().unwrap_or_default();
        lying.insert(name.to_string_lossy().into_owned(), hash);
    }
    let list = std::fs::read_to_string(folder.join("shaders.sha1"))?;
    let built: BTreeMap<String, String> = list
        .lines()
        .filter_map(|line| line.split_once("  "))
        .map(|(hash, name)| (name.to_owned(), hash.to_owned()))
        .collect();
    assert_eq!(
        lying, built,
        "файлы не те, что при сборке: запусти shaders/build.sh"
    );
    Ok(())
}
