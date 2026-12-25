//! IEEE 1800-2023 §19.9: `$set_coverage_db_name` names the results file and
//! `$load_coverage_db` adds the covergroup coverage of an earlier run.
use std::path::Path;
use std::process::Command;

fn run(dir: &Path, sv: &str, args: &[&str]) -> (Vec<String>, String) {
    std::fs::write(dir.join("t.sv"), sv).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .current_dir(dir)
        .env_remove("XEZIM_COV_DB")
        .args(["-s", "tb"])
        .args(args)
        .arg("t.sv")
        .output()
        .expect("run xezim");
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let lines = text
        .lines()
        .filter_map(|l| l.strip_prefix("C ").map(str::to_string))
        .collect();
    (lines, text)
}

const DESIGN: &str = "\
module tb;
  logic [1:0] x;
  covergroup cg;
    p: coverpoint x { bins v[] = {[0:3]}; }
    q: coverpoint x;
  endgroup
  cg a = new, b = new;
  string load, name;
  initial begin
    if ($value$plusargs(\"name=%s\", name)) $set_coverage_db_name(name);
    if ($value$plusargs(\"load=%s\", load)) $load_coverage_db(load);
    void'($value$plusargs(\"x=%d\", x));
    a.sample();
    $display(\"C %.1f %.1f %.1f\", cg::get_coverage(), a.get_inst_coverage(), $get_coverage());
    $finish;
  end
endmodule";

#[test]
fn loaded_covergroup_coverage_adds_to_type_coverage() {
    let dir = std::env::temp_dir().join(format!("xezim_cov_db_load_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    // One of four bins of `a`, none of `b`.
    let first = run(&dir, DESIGN, &["+name=one.json", "+x=1"]);
    assert_eq!(first.0, ["12.5 25.0 12.5"], "{}", first.1);
    assert!(dir.join("one.json").is_file());
    assert!(!dir.join("xezim_cov.json").exists());
    // Another bin of `a`; the instance's own coverage stays its own.
    let second = run(
        &dir,
        DESIGN,
        &["+load=one.json", "+name=two.json", "+x=2"],
    );
    assert_eq!(second.0, ["25.0 25.0 25.0"], "{}", second.1);
    // The second file is cumulative, and a repeated value adds no bin.
    let third = run(
        &dir,
        DESIGN,
        &["+load=two.json", "+name=three.json", "+x=2"],
    );
    assert_eq!(third.0, ["25.0 25.0 25.0"], "{}", third.1);
    let bad = run(&dir, DESIGN, &["+load=absent.json", "+x=2"]);
    assert_eq!(bad.0, ["12.5 25.0 12.5"], "{}", bad.1);
    assert!(
        bad.1.contains("$load_coverage_db: cannot load 'absent.json'"),
        "{}",
        bad.1
    );
    let _ = std::fs::remove_dir_all(dir);
}
