//! §16.4.4: disabling a deferred assertion cancels its pending
//! reports, and disabling the outermost scope of a procedure flushes
//! its deferred assertion report queue. Disabling a task or a
//! non-outermost scope flushes nothing.

use xezim::simulate;

fn lines(src: &str) -> Vec<String> {
    let sim = simulate(src, 100_000).expect("simulate failed");
    sim.output
        .iter()
        .map(|o| o.message.trim().to_string())
        .collect()
}

fn assert_line(lines: &[String], want: &str) {
    assert!(
        lines.iter().any(|l| l == want),
        "expected `{want}`, got {lines:?}"
    );
}

/// §16.4.4: `disable b2` from another process in the queueing time
/// step flushes b2's pending deferred report.
#[test]
fn disable_outermost_scope_flushes_pending_report() {
    let l = lines(
        r#"
module t; int pc=0, fc=0; logic a=0, b=0;
  function void incp(); pc++; endfunction
  function void incf(); fc++; endfunction
  always @(a or b) begin : b2
    a2: assert #0 (a && b) incp(); else incf();
  end
  initial begin
    #10 a=1; #0 disable b2; #2;
    $display("R pc=%0d fc=%0d", pc, fc);
    $finish;
  end
endmodule
"#,
    );
    assert_line(&l, "R pc=0 fc=0");
}

/// §16.4.4: `disable a1` inside the same process cancels a1's pending
/// report; execution continues after it.
#[test]
fn disable_assertion_label_cancels_pending_report() {
    let l = lines(
        r#"
module t; int fc=0, after=0; logic bad=0, ok=0;
  function void incf(); fc++; endfunction
  always @(bad or ok) begin : b1
    a1: assert #0 (bad) else incf();
    if (ok) disable a1;
    after++;
  end
  initial begin
    #10 ok=1; #2;
    $display("R fc=%0d after=%0d", fc, after);
    $finish;
  end
endmodule
"#,
    );
    assert_line(&l, "R fc=0 after=1");
}

/// §16.4.4: a final deferred report is cancelled the same way.
#[test]
fn disable_outermost_scope_flushes_final_report() {
    let l = lines(
        r#"
module t; int fc=0; logic a=0, b=0;
  function void incf(); fc++; endfunction
  always @(a or b) begin : b2
    a2: assert final (a && b) else incf();
  end
  initial begin
    #10 a=1; #0 disable b2; #2;
    $display("R fc=%0d", fc);
    $finish;
  end
endmodule
"#,
    );
    assert_line(&l, "R fc=0");
}

/// Control: without a disable the pending failure matures and reports.
#[test]
fn pending_report_matures_without_disable() {
    let l = lines(
        r#"
module t; int fc=0; logic a=0, b=0;
  function void incf(); fc++; endfunction
  always @(a or b) begin : b2
    a2: assert #0 (a && b) else incf();
  end
  initial begin
    #10 a=1; #2;
    $display("R fc=%0d", fc);
    $finish;
  end
endmodule
"#,
    );
    assert_line(&l, "R fc=1");
}

/// §16.4.4: disabling a non-outermost scope flushes nothing.
#[test]
fn disable_nested_scope_flushes_nothing() {
    let l = lines(
        r#"
module t; int fc=0; logic a=0, b=0;
  function void incf(); fc++; endfunction
  always @(a or b) begin : b2
    a2: assert #0 (a && b) else incf();
    begin : inner
      disable inner;
    end
  end
  initial begin
    #10 a=1; #2;
    $display("R fc=%0d", fc);
    $finish;
  end
endmodule
"#,
    );
    assert_line(&l, "R fc=1");
}

/// §16.4.4: disabling one deferred assertion cancels only its own
/// pending reports; another assertion's report in the same scope
/// still matures.
#[test]
fn disable_assertion_label_leaves_other_reports() {
    let l = lines(
        r#"
module t; int f1=0, f2=0; logic bad=0, ok=0;
  function void inc1(); f1++; endfunction
  function void inc2(); f2++; endfunction
  always @(bad or ok) begin : b1
    a1: assert #0 (bad) else inc1();
    a2: assert #0 (bad) else inc2();
    if (ok) disable a1;
  end
  initial begin
    #10 ok=1; #2;
    $display("R f1=%0d f2=%0d", f1, f2);
    $finish;
  end
endmodule
"#,
    );
    assert_line(&l, "R f1=0 f2=1");
}
