//! §10.6.2: a force of part of an input port's net holds those bits of the
//! net, and the variable connected to the port keeps taking its stores. When
//! another pass has folded the port's net into the variable (the buffer pass
//! folds `assign i.u.d = i.s` into `i.s` unless a force names the port), the
//! part force holds the variable's own id. It took the variable's procedural
//! writers for the net's drivers: its refresh ran the `always` block that
//! stores to the variable, the store settled, and the settle refreshed the
//! same force, until the stack overflowed.

use std::process::Command;

fn run(src: &str) -> String {
    // Unique per call: these tests run as parallel threads of ONE process.
    static SEQ: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "xezim_part_force_var_storage_{}_{}",
        std::process::id(),
        SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("tb.sv");
    std::fs::write(&path, src).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args([
            "--simulate",
            "-s",
            "top",
            path.to_str().unwrap(),
            "--no-cache",
        ])
        .output()
        .expect("run xezim");
    let mut text = String::from_utf8_lossy(&out.stdout).to_string();
    text.push_str(&String::from_utf8_lossy(&out.stderr));
    let _ = std::fs::remove_dir_all(&dir);
    text
}

/// The run reaches its `$display`: the refresh of the part force does not
/// run the variable's writer again from inside itself.
fn runs_to_the_end(src: &str) {
    let text = run(src);
    assert!(!text.contains("overflowed its stack"), "{text}");
    assert_eq!(
        text.lines().filter(|l| l.starts_with("T|1 ")).count(),
        1,
        "{text}"
    );
}

/// The force in the instance's `initial` block, a member part-select store to
/// the variable from an `always` block.
#[test]
fn a_part_force_from_an_instance_initial_survives_the_stores() {
    runs_to_the_end(
        r#"typedef struct packed { logic [2:0] x; logic [4:0] y; } s_t;
module ls(input s_t d, output [7:0] q); assign q = d; endmodule
module t; s_t s = 8'h7f; wire [7:0] q; logic tr = 0, go = 0; ls u(s, q);
  always @(tr) if (tr) s.y[1:0] = 2'h2;
  initial #1 force u.d[0:0] = 1'h1;
  initial begin #2 tr = 1; #3 release u.d[0:0]; #1 $display("T|1 %h %h", s, q); end
endmodule
module top; t i(); endmodule
"#,
    );
}

/// The force in a concurrent assertion's action block, the same store.
#[test]
fn a_part_force_from_an_assertion_action_survives_the_stores() {
    runs_to_the_end(
        r#"typedef struct packed { logic [2:0] x; logic [4:0] y; } s_t;
module ls(input s_t d, output [7:0] q); assign q = d; endmodule
module t; s_t s = 8'h7f; wire [7:0] q; logic tr = 0, go = 0; ls u(s, q);
  always @(tr) if (tr) s.y[1:0] = 2'h2;
  initial #1 go = 1;
  assert property (@(posedge go) 0) else force u.d[0:0] = 1'h1;
  initial begin #2 tr = 1; #3 release u.d[0:0]; #1 $display("T|1 %h %h", s, q); end
endmodule
module top; t i(); endmodule
"#,
    );
}
