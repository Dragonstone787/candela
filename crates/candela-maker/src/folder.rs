//! A package's folder on its maker's disk, for the kit.

use crate::drawing::DrawingFile;
use crate::manifest::Manifest;
use crate::{package, page, pictures, practice, texts};
use std::collections::BTreeMap;
use std::path::Path;

fn read(path: &Path) -> Result<Vec<u8>, String> {
    std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))
}

/// The files of a package's folder that belong in the package.
pub fn files(folder: &Path) -> Result<BTreeMap<String, Vec<u8>>, String> {
    let manifest = read(&folder.join(package::MANIFEST))?;
    let m = Manifest::parse(&manifest)?;
    let mut files = BTreeMap::from([(package::MANIFEST.to_string(), manifest)]);
    let mut needed: Vec<String> = m.logo.iter().cloned().collect();
    let mut useful: Vec<String> = ["LICENSE", "README.md"].map(str::to_string).into();
    useful.extend(texts::LANGUAGES.map(texts::file_name));
    for p in &m.products {
        needed.extend([&p.module, &p.picture, &p.drawing].into_iter().flatten().cloned());
        needed.extend(page::pictures(&p.page).map(str::to_string));
        useful.push(practice::file_name(&p.id));
        // The pictures a module draws aren't named anywhere: all beside the named ones go in.
        if page::functions(&p.page).any(|f| f == "candela_draw") {
            let found = std::fs::read_dir(folder.join("pictures")).into_iter().flatten().flatten();
            useful.extend(found.map(|f| format!("pictures/{}", f.file_name().to_string_lossy())).filter(|n| pictures::is_name(n)));
        }
        if let Some(name) = &p.drawing {
            let drawing = DrawingFile::read(&read(&folder.join(name))?).map_err(|e| format!("{name}: {e}"))?;
            needed.extend(drawing.picture);
        }
    }
    for name in needed {
        files.insert(name.clone(), read(&folder.join(&name))?);
    }
    for name in useful {
        if folder.join(&name).exists() && !files.contains_key(&name) {
            files.insert(name.clone(), read(&folder.join(&name))?);
        }
    }
    Ok(files)
}
