//! IEEE 1800-2023 §24.7: `$exit` ends the calling program only.
//!
//! Its processes and their descendants terminate; the other programs keep
//! running, and the run ends by the implicit `$finish` of §24.3 once every
//! program has exited. Called from a thread that does not originate in a
//! program's initial procedure it "shall be ignored" (§24.7). Tracks
//! #1923.

use xezim::simulate;

fn output(src: &str) -> Vec<String> {
    simulate(src, 1000)
        .expect("simulation failed")
        .output
        .iter()
        .map(|o| o.message.trim().to_string())
        .collect()
}

#[test]
fn exit_leaves_other_programs_running() {
    let out = output(
        r#"
module top; endmodule
program p1;
  initial begin #5; $display("p1 exit %0d", $time); $exit; $display("p1 after exit"); end
endprogram
program p2;
  initial begin #10; $display("p2 done %0d", $time); end
endprogram
"#,
    );
    assert_eq!(out, ["p1 exit 5", "p2 done 10"], "{out:?}");
}

#[test]
fn exit_ends_every_process_of_the_calling_program() {
    let out = output(
        r#"
module top; endmodule
program p1;
  initial begin #5; $display("p1 exit"); end
endprogram
program p2;
  initial begin #10; $display("p2 exit %0d", $time); $exit; end
  initial begin #50; $display("p2 second initial must not run"); end
endprogram
"#,
    );
    assert_eq!(out, ["p1 exit", "p2 exit 10"], "{out:?}");
}

#[test]
fn exit_from_a_fork_child_ends_its_program() {
    let out = output(
        r#"
module top; endmodule
program p;
  initial begin
    fork
      begin #3; $display("child exit"); $exit; end
      begin #8; $display("sibling must not run"); end
    join
  end
endprogram
program q;
  initial begin #6; $display("q alive 6"); end
endprogram
"#,
    );
    assert_eq!(out, ["child exit", "q alive 6"], "{out:?}");
}

#[test]
fn exit_outside_a_program_is_ignored() {
    let out = output(
        r#"
module top;
  initial begin #5; $display("before"); $exit; $display("after"); end
  initial begin #7; $display("late"); end
endmodule
"#,
    );
    assert_eq!(out, ["before", "after", "late"], "{out:?}");
}
