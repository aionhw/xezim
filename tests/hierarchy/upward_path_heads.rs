//! IEEE 1800-2023 §23.8: the first name of a hierarchical name that the
//! module does not declare is a scope searched upward from the instance:
//! the module itself, then each enclosing scope, up to the top. A scope that
//! only some other instance further down has is not found, so the name is an
//! elaboration error, not a read of that instance's variable.

use std::process::Command;

fn run(name: &str, src: &str) -> (bool, Vec<String>, String) {
    let path = std::env::temp_dir().join(format!("xezim_upward_{name}_{}.sv", std::process::id()));
    std::fs::write(&path, src).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args(["--simulate", "-s", "top", "--no-cache"])
        .arg(&path)
        .output()
        .expect("run xezim");
    let _ = std::fs::remove_file(&path);
    let stdout = String::from_utf8_lossy(&out.stdout);
    let lines = stdout
        .lines()
        .filter_map(|l| l.strip_prefix("T|"))
        .map(str::to_string)
        .collect();
    let text = format!("{stdout}{}", String::from_utf8_lossy(&out.stderr));
    (out.status.success(), lines, text)
}

const LEAVES: &str = "
module bm; logic [3:0] y = 4'd1; endmodule
module cm; bm b(); endmodule
module em; bm b(); endmodule
";

fn rejects_b(name: &str, top: &str) {
    let (ok, lines, text) = run(name, &format!("{LEAVES}{top}"));
    assert!(!ok, "expected an error:\n{text}");
    assert!(lines.is_empty(), "nothing runs:\n{text}");
    assert!(text.contains("Undeclared identifier 'b'"), "{text}");
}

#[test]
fn a_scope_only_below_a_sibling_is_an_error() {
    rejects_b(
        "sibling",
        "module m; initial #1 $display(\"T|%0d\", b.y); endmodule
module top; m a(); cm c(); endmodule
",
    );
}

#[test]
fn a_scope_below_two_siblings_is_an_error() {
    rejects_b(
        "two",
        "module m; initial #1 $display(\"T|%0d\", b.y); endmodule
module top; m a(); cm c(); em e(); endmodule
",
    );
}

#[test]
fn a_scope_two_levels_below_a_sibling_is_an_error() {
    rejects_b(
        "deeper",
        "module dm; cm c(); endmodule
module m; initial #1 $display(\"T|%0d\", b.y); endmodule
module top; m a(); dm d(); endmodule
",
    );
}

#[test]
fn upward_and_downward_scopes_are_found() {
    let (ok, lines, text) = run(
        "found",
        &format!(
            "{LEAVES}
module m;
  bm own();
  initial begin
    own.y = 4'd2;
    b.y = 4'd3;
    barr[1].y = 4'd4;
    #1 $display(\"T|%0d %0d %0d %0d %0d\", own.y, b.y, c.b.y, top.c.b.y, barr[1].y);
  end
endmodule
module leaf; initial #2 $display(\"T|mid %0d\", mid.w); endmodule
module mid; logic [3:0] w = 4'd5; leaf l(); endmodule
module top;
  m a();
  bm b();
  cm c();
  bm barr[0:1]();
  mid u();
endmodule
"
        ),
    );
    assert!(ok, "{text}");
    assert_eq!(lines, ["2 3 1 1 4", "mid 5"], "{text}");
}

#[test]
fn a_function_or_task_body_searches_upward_only() {
    rejects_b(
        "function",
        "module m;
  function automatic int f(); return b.y; endfunction
  initial #1 $display(\"T|%0d\", f());
endmodule
module top; m a(); cm c(); endmodule
",
    );
    rejects_b(
        "task",
        "module m;
  task t(); $display(\"T|%0d\", b.y); endtask
  initial #1 t();
endmodule
module top; m a(); cm c(); endmodule
",
    );
}

#[test]
fn a_continuous_assignment_searches_upward_only() {
    rejects_b(
        "assign",
        "module m; wire [3:0] w; assign w = b.y; endmodule
module top; m a(); cm c(); endmodule
",
    );
}

#[test]
fn subroutines_find_upward_scopes() {
    let (ok, lines, text) = run(
        "subroutines",
        &format!(
            "{LEAVES}
module m;
  bm own();
  function automatic int f(); return own.y + c.b.y + top.c.b.y; endfunction
  task t(); $display(\"T|t %0d\", c.b.y); endtask
  initial begin #1 $display(\"T|f %0d\", f()); t(); end
endmodule
module top; m a(); cm c(); endmodule
"
        ),
    );
    assert!(ok, "{text}");
    assert_eq!(lines, ["f 3", "t 1"], "{text}");
}
