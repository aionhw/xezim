//! §20.11: an elaboration system task (`$fatal`, `$error`, `$warning`,
//! `$info`) written as a module or generate item reports its message when
//! elaboration takes the item: in the module of each instance, and in each
//! generate block the design selects, with the scope's parameters and
//! genvars. After a `$fatal` or `$error` the design is not simulated, and
//! elaboration ends at a `$fatal`. The parser read such an item and dropped
//! it, so none of them printed and a failing check passed silently.

fn messages(source: &str) -> Vec<String> {
    xezim::simulate(source, 1_000_000)
        .expect("simulate")
        .output
        .iter()
        .map(|o| o.message.trim().to_string())
        .collect()
}

/// The report's design: only the selected generate branches print, each with
/// its iteration's genvar, in the scope of its block, and the run goes on.
#[test]
fn info_in_selected_generate_blocks_and_module() {
    let out = messages(
        r#"
module m #(parameter W = 3) ();
  for (genvar i = 0; i < W; i++) begin : L
    if (i == 0) begin : c0
      $info("i=0 branch");
    end else begin : c
      $info("i=%0d branch", i);
    end
  end
  if (W == 1) begin : e
    $warning("W is 1");
  end
endmodule
module t;
  m #(3) u();
  $info("top info");
  initial #1 $display("done");
endmodule
"#,
    );
    assert_eq!(
        out,
        [
            "** Info: top info",
            "Time: 0  Scope: t",
            "** Info: i=0 branch",
            "Time: 0  Scope: t.u.L[0].c0",
            "** Info: i=1 branch",
            "Time: 0  Scope: t.u.L[1].c",
            "** Info: i=2 branch",
            "Time: 0  Scope: t.u.L[2].c",
            "done",
        ]
    );
}

/// Arguments read the instance's own parameter values, a string parameter
/// included, and a generate-case arm and a root-level generate loop report
/// like the other blocks. A bare `$warning;` has no message.
#[test]
fn arguments_read_instance_parameters_and_genvars() {
    let out = messages(
        r#"
module m #(parameter int W = 3, parameter string S = "abc") ();
  $info("W=%0d S=%s", W, S);
  case (W)
    3: begin : c3 $info("case three"); end
    default: begin : cd $warning("case default W=%0d", W); end
  endcase
endmodule
module t;
  m #(.W(4), .S("xy")) u1();
  for (genvar j = 0; j < 2; j++) begin : G
    $info("j=%0d", j);
  end
  m u2();
  $warning;
  initial $display("ran");
endmodule
"#,
    );
    assert_eq!(
        out,
        [
            "** Info: j=0",
            "Time: 0  Scope: t.G[0]",
            "** Info: j=1",
            "Time: 0  Scope: t.G[1]",
            "** Warning",
            "Time: 0  Scope: t",
            "** Info: W=4 S=xy",
            "Time: 0  Scope: t.u1",
            "** Warning: case default W=4",
            "Time: 0  Scope: t.u1.cd",
            "** Info: W=3 S=abc",
            "Time: 0  Scope: t.u2",
            "** Info: case three",
            "Time: 0  Scope: t.u2.c3",
            "ran",
        ]
    );
}

/// `$error` in a selected generate block fails elaboration: nothing runs.
/// The same check in an unselected block does nothing.
#[test]
fn error_in_selected_block_stops_the_run() {
    let design = |n: u32| {
        format!(
            r#"
module t;
  localparam N = {n};
  if (N != 3) begin : chk
    $error("N must be 3, got %0d", N);
  end
  initial $display("ran");
endmodule
"#
        )
    };
    let err = xezim::simulate(&design(2), 1_000).err().expect("elaboration $error");
    assert!(err.contains("$error in t.chk") && err.contains("N must be 3, got 2"), "{err}");
    assert_eq!(messages(&design(3)), ["ran"]);
}

/// `$fatal` ends elaboration: its finish_number is not part of the message.
#[test]
fn fatal_stops_elaboration() {
    let err = xezim::simulate(
        r#"
module t;
  $fatal(1, "stop %0d", 5);
  initial $display("ran");
endmodule
"#,
        1_000,
    )
    .err()
    .expect("elaboration $fatal");
    assert!(err.contains("$fatal in t") && err.contains("stop 5"), "{err}");
}
