//! Writes each feature project back out the way the Windows app saves it, for the web app to open
//! (the check itself is run from the web side: the web engine must give the same result on the re-saved file).
use es_core::Model;

#[test]
fn resave_feature_projects() {
    let out = std::env::var("RESAVE_DIR").unwrap_or_default();
    if out.is_empty() {
        return;
    }
    for set in ["features", "features2"] {
        let dir = format!("{}/tests/data/{set}", env!("CARGO_MANIFEST_DIR"));
        for e in std::fs::read_dir(&dir).unwrap().flatten() {
            let p = e.path();
            let name = p.file_stem().unwrap().to_string_lossy().to_string();
            if name == "expected" {
                continue;
            }
            let m = Model::from_json(&std::fs::read_to_string(&p).unwrap()).unwrap();
            std::fs::write(
                format!("{out}/{set}__{name}.json"),
                m.to_project_json(&name),
            )
            .unwrap();
        }
    }
}
