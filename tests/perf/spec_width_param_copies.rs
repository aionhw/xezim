//! §8.25: a store to a property whose packed range reads a class parameter
//! looks its width up by the object's own parameter values. Once a
//! specialization's width is known, a store copies none of them, however wide
//! they are.

use std::process::Command;

/// The run's `$display` line and its `spec_width_param_copies` counter, for
/// `stores` rounds of stores to objects of three specializations.
fn run(stores: usize) -> (String, u64) {
    let source = format!(
        r#"
module top;
  class item #(parameter bit [4095:0] Map = '0, parameter int W = 4, parameter int D = 2);
    bit [W-1:0] v;
    bit [D-1:0] d;
  endclass
  item #('1, 12) a = new;
  item #('1, 20) b = new;
  item #(4096'h1 << 4095, 12, 7) c = new;
  initial begin
    repeat ({stores}) begin
      a.v = '1; b.v = '1; c.v = '1; a.d = '1; b.d = '1; c.d = '1;
    end
    $display("T| %0d %0d %0d %0d %0d %0d", $countones(a.v), $countones(b.v),
             $countones(c.v), $countones(a.d), $countones(b.d), $countones(c.d));
  end
endmodule
"#
    );
    let dir = std::env::temp_dir().join(format!("xezim_spec_w_{}_{stores}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temporary directory");
    let path = dir.join("design.sv");
    std::fs::write(&path, source).expect("write design");
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args([
            "--simulate",
            "-s",
            "top",
            path.to_str().unwrap(),
            "--no-cache",
        ])
        .env("XEZIM_PROFILE_TIMING", "1")
        .output()
        .expect("run xezim");
    let _ = std::fs::remove_dir_all(&dir);
    let mut text = String::from_utf8_lossy(&out.stdout).to_string();
    text.push_str(&String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success(), "simulation failed:\n{text}");
    let line = |prefix: &str| {
        text.lines()
            .find_map(|l| l.strip_prefix(prefix))
            .unwrap_or_else(|| panic!("missing `{prefix}`:\n{text}"))
            .trim()
            .to_string()
    };
    let copies = line("[PROF] spec_width_param_copies=").parse().unwrap();
    (line("T|"), copies)
}

#[test]
fn a_store_copies_no_parameter_value() {
    let (few, few_copies) = run(3);
    let (many, many_copies) = run(300);
    assert_eq!(few, "12 20 12 2 2 7");
    assert_eq!(many, few);
    assert_eq!(few_copies, many_copies, "copies grow with the stores");
    // Three parameters, for two properties in three specializations.
    assert!(many_copies <= 18, "spec_width_param_copies={many_copies}");
}
