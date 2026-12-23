//! The Rust DXF reader must give the same paths as the web app's reader on the same file.
use es_core::dxf;
use serde_json::Value;

#[test]
fn same_paths_as_the_web_reader() {
    let dir = format!("{}/tests/data", env!("CARGO_MANIFEST_DIR"));
    let d = dxf::parse(&std::fs::read_to_string(format!("{dir}/sample.dxf")).unwrap());
    let e: Value = serde_json::from_str(
        &std::fs::read_to_string(format!("{dir}/sample_dxf_expected.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(d.unit, e["unit"].as_f64());
    let ep = e["paths"].as_array().unwrap();
    assert_eq!(d.paths.len(), ep.len(), "number of paths");
    for (a, b) in d.paths.iter().zip(ep) {
        assert_eq!(a.layer, b["layer"].as_str().unwrap());
        assert_eq!(a.closed, b["closed"].as_bool().unwrap());
        assert_eq!(a.block, b["block"].as_str().unwrap());
        let bp = b["pts"].as_array().unwrap();
        assert_eq!(a.pts.len(), bp.len(), "points on a {} path", a.layer);
        for (p, q) in a.pts.iter().zip(bp) {
            assert!(
                (p[0] - q[0].as_f64().unwrap()).abs() < 1e-9
                    && (p[1] - q[1].as_f64().unwrap()).abs() < 1e-9
            );
        }
    }
    for k in 0..4 {
        assert!((d.bbox[k] - e["bbox"][k].as_f64().unwrap()).abs() < 1e-9);
    }
    assert_eq!(dxf::guess_unit([0.0, 0.0, 12000.0, 8000.0]), 0.001);
    assert!((dxf::area(&[[0.0, 0.0], [2.0, 0.0], [2.0, 3.0], [0.0, 3.0]]) - 6.0).abs() < 1e-12);
}
