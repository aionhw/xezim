//! §9.7 built-in `process` class cannot be instantiated with `new()` or extended.

use xezim::simulate;

fn expect_rejected(src: &str, needle: &str) {
    match simulate(src, 10) {
        Ok(res) => panic!("expected compile/lint rejection, got Ok({:?})", res.output),
        Err(msg) => assert!(
            msg.contains(needle),
            "expected error containing {needle:?}, got {msg:?}"
        ),
    }
}

#[test]
fn process_direct_new_is_rejected() {
    expect_rejected(
        r#"
module top;
  initial begin
    process p = new();
    $display("T|ran");
  end
endmodule
"#,
        "Process::new()",
    );
    expect_rejected(
        r#"
module top;
  process p;
  initial begin
    p = new;
    $display("T|ran");
  end
endmodule
"#,
        "Process::new()",
    );
    expect_rejected(
        r#"
module top;
  initial begin
    process p = process::new();
    $display("T|ran");
  end
endmodule
"#,
        "Process::new()",
    );
    expect_rejected(
        r#"
class Holder;
  process p;
endclass
module top;
  Holder h = new();
  initial h.p = new();
endmodule
"#,
        "Process::new()",
    );
    expect_rejected(
        r#"
module top;
  typedef process proc_t;
  proc_t p = new();
endmodule
"#,
        "Process::new()",
    );
}

#[test]
fn process_dynamic_array_new_remains_valid() {
    let sim = simulate(
        r#"
module top;
  process arr[] = new[2];
  initial begin
    arr[0] = process::self();
    $display("T|ok=%0d", arr.size());
  end
endmodule
"#,
        10,
    )
    .expect("dynamic array of process handles should remain valid");
    let lines: Vec<_> = sim
        .output
        .iter()
        .map(|o| o.message.clone())
        .filter(|m| m.starts_with("T|"))
        .collect();
    assert_eq!(lines, vec!["T|ok=2"]);
}

#[test]
fn extends_builtin_process_is_rejected() {
    expect_rejected(
        r#"
class my_proc extends process;
endclass
module top;
  initial $display("T|ran");
endmodule
"#,
        "extend",
    );
    expect_rejected(
        r#"
class my_proc extends std::process;
endclass
module top;
endmodule
"#,
        "extend",
    );
    expect_rejected(
        r#"
typedef process proc_t;
class my_proc extends proc_t;
endclass
module top;
endmodule
"#,
        "extend",
    );
}
