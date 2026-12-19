use std::fs;

use xezim::compiler::simulator::{
    CodeCoverage, KIND_STATEMENT, set_code_coverage, set_coverage_db_path,
};

#[test]
fn successive_library_simulations_write_distinct_coverage_databases() {
    let dir = std::env::temp_dir().join(format!("xezim_coverage_path_{}", std::process::id()));
    fs::create_dir_all(&dir).expect("coverage output directory");
    let first = dir.join("first.json");
    let second = dir.join("second.json");
    set_code_coverage(Some(CodeCoverage {
        kinds: KIND_STATEMENT,
        scopes: Vec::new(),
    }));
    set_coverage_db_path(first.clone());
    xezim::simulate("module top; initial #1 $finish; endmodule", 20).expect("first run");
    let original = fs::read_to_string(&first).expect("first coverage database");

    set_coverage_db_path(second.clone());
    xezim::simulate("module top; initial #7 $finish; endmodule", 20).expect("second run");
    let later = fs::read_to_string(&second).expect("second coverage database");
    let retained = fs::read_to_string(&first).expect("first database still exists");
    fs::remove_dir_all(dir).expect("remove test output");
    assert_eq!(original, retained);
    assert_ne!(original, later);
}
