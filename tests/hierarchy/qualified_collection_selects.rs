//! IEEE 1800-2023 §3.12.1, §7.10, §10.4.2 and §23.6.

fn check(source: &str, expected_checks: usize) {
    let sim = xezim::simulate(source, 100).expect("simulate qualified access");
    let output: Vec<_> = sim
        .output
        .iter()
        .map(|entry| entry.message.trim())
        .collect();
    assert!(
        output.iter().all(|line| !line.contains("FAIL")),
        "{output:?}"
    );
    assert_eq!(
        output.iter().filter(|line| line.contains(" ok ")).count(),
        expected_checks,
        "{output:?}"
    );
}

#[test]
fn top_qualified_queues_retain_every_index() {
    check(
        r#"
module tb;
  int qq[$][$];
  int m[2][3];
  int i, x, calls;
  int dst[$];
  function automatic int next_off();
    calls++;
    return 1;
  endfunction
  function automatic void chk(string tag, int got, int want);
    if (got == want) $display("%s ok %0d", tag, got);
    else $display("%s FAIL got %0d want %0d", tag, got, want);
  endfunction
  initial begin
    qq.push_back('{10, 20});
    qq.push_back('{7, 8, 9});
    m = '{'{1, 2, 3}, '{4, 5, 6}};
    i = 1;
    chk("a tb.qq[1][2]", tb.qq[1][2], 9);
    chk("b tb.qq[$][2]", tb.qq[$][2], 9);
    chk("c tb.qq[i][2]", tb.qq[i][2], 9);
    chk("d tb.m[1][2]", tb.m[1][2], 6);
    calls = 0;
    x = tb.qq[$ - next_off()][1];
    chk("e tb.qq[$ - next_off()][1]", x, 20);
    chk("e calls", calls, 1);
    calls = 0;
    dst = {tb.qq[$ - next_off()][1]};
    chk("concat value", dst[0], 20);
    chk("concat calls", calls, 1);
    calls = 0;
    chk("argument value", tb.qq[$ - next_off()][1], 20);
    chk("argument calls", calls, 1);
    tb.qq[1][1] = 80;
    chk("f tb.qq[1][1] = 80", qq[1][1], 80);
    chk("g qq[1][2]", qq[1][2], 9);
    chk("h tb.qq[1].size()", tb.qq[1].size(), 3);
  end
endmodule
"#,
        13,
    );
}

#[test]
fn qualified_queue_methods_act_on_the_selected_row() {
    check(
        r#"
module tb;
  int qq[$][$];
  int i;
  function automatic void chk(string tag, int got, int want);
    if (got == want) $display("%s ok %0d", tag, got);
    else $display("%s FAIL got %0d want %0d", tag, got, want);
  endfunction
  initial begin
    qq.push_back('{10, 20});
    qq.push_back('{7, 8, 9});
    i = 1;
    chk("a $root.tb.qq[$].size()", $root.tb.qq[$].size(), 3);
    chk("b $root.tb.qq[i].size()", $root.tb.qq[i].size(), 3);
    chk("c $root.tb.qq[1].size()", $root.tb.qq[1].size(), 3);
    chk("d qq[$].size()", qq[$].size(), 3);
    $root.tb.qq[$].push_back(4);
    chk("e $root.tb.qq[$].push_back(4)", qq[1].size(), 4);
    chk("f qq.size()", qq.size(), 2);
  end
endmodule
"#,
        6,
    );
}

#[test]
fn root_qualified_nonblocking_writes_keep_the_element_width() {
    check(
        r#"
module tb;
  int m[2][3];
  int v[2];
  bit clk;
  function automatic void chk(string tag, int got, int want);
    if (got == want) $display("%s ok %0d", tag, got);
    else $display("%s FAIL got %0d want %0d", tag, got, want);
  endfunction
  always @(posedge clk) begin
    $root.tb.m[1][2] <= 9;
    $root.tb.m[0][1] <= 8;
    $root.tb.v[1] <= 9;
    m[0][0] <= 9;
  end
  initial begin
    #1 clk = 1;
    #1;
    chk("a $root.tb.m[1][2] <= 9", m[1][2], 9);
    chk("b $root.tb.m[0][1] <= 8", m[0][1], 8);
    chk("c $root.tb.v[1] <= 9", v[1], 9);
    chk("d m[0][0] <= 9", m[0][0], 9);
    $root.tb.m[1][0] = 9;
    chk("e $root.tb.m[1][0] = 9", m[1][0], 9);
  end
endmodule
"#,
        5,
    );
}

#[test]
fn compilation_unit_arrays_retain_their_first_index() {
    check(
        r#"
int uq[$][$];
int um[2][3];
module tb;
  int i;
  function automatic void chk(string tag, int got, int want);
    if (got == want) $display("%s ok %0d", tag, got);
    else $display("%s FAIL got %0d want %0d", tag, got, want);
  endfunction
  initial begin
    uq.push_back('{10, 20});
    uq.push_back('{7, 8, 9});
    um = '{'{1, 2, 3}, '{4, 5, 6}};
    i = 1;
    chk("a $unit::uq[$][2]", $unit::uq[$][2], 9);
    chk("b $unit::uq[i][2]", $unit::uq[i][2], 9);
    chk("c $unit::uq[1][2]", $unit::uq[1][2], 9);
    chk("d $unit::um[i][2]", $unit::um[i][2], 6);
    chk("e uq[$][2]", uq[$][2], 9);
    chk("g size of the unit row", $unit::uq[1].size(), 3);
    $unit::uq[$][0] = 70;
    chk("f $unit::uq[$][0] = 70", uq[1][0], 70);
  end
endmodule
"#,
        7,
    );
}
