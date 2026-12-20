//! IEEE 1800-2023 §10.10, §10.10.1 (#2249): an unpacked array
//! concatenation (UAC) item whose result type the lint cannot determine is
//! an operand of unknown extent, so the arity check fails open instead of
//! counting it as a one-element scalar. Inside a class, a call to a function
//! declared at an outer scope resolves to `Ty::Unknown`; the call may return
//! an unpacked array of several elements. A UAC with a known and wrong item
//! count must still be rejected.

use xezim::simulate;

fn messages(src: &str, max_time: u64) -> Vec<String> {
    let sim = simulate(src, max_time).expect("simulate failed");
    sim.output.iter().map(|o| o.message.clone()).collect()
}

#[test]
fn call_returning_an_array_is_an_item_of_unknown_extent_in_a_class() {
    let src = r#"
typedef int arr3_t [3];

function automatic arr3_t mk3(int b);
  arr3_t r;
  r[0] = b; r[1] = b + 1; r[2] = b + 2;
  return r;
endfunction

function automatic int one(int v);
  return v;
endfunction

class holder;
  // Property initializers: array call in either position, scalar call, and
  // two array calls. Values of the property initializers are not asserted
  // (see #2249); the checks below cover method assignments and module vars.
  int ca[4] = {mk3(1), 9};
  int cb[4] = {9, mk3(5)};
  int cc[3] = {one(7), 8, 9};
  int cd[6] = {mk3(1), mk3(4)};

  int cm[4];
  int cn[3];

  function void fill();
    cm = {mk3(1), 9};
    cn = {one(7), 8, 9};
  endfunction
endclass

module top;
  int fails = 0;
  holder h;
  int la[4] = {mk3(1), 9};
  int lb[4] = {9, mk3(5)};

  task automatic check(string name, bit ok);
    if (ok) $display("PASS %s", name);
    else begin $display("FAIL %s", name); fails++; end
  endtask

  initial begin
    h = new;
    h.fill();
    check("class property initializer UAC with call items is accepted", 1);
    check("method assignment {mk3(1), 9}",
      h.cm[0] == 1 && h.cm[1] == 2 && h.cm[2] == 3 && h.cm[3] == 9);
    check("method assignment {one(7), 8, 9}",
      h.cn[0] == 7 && h.cn[1] == 8 && h.cn[2] == 9);
    check("module variable {mk3(1), 9}",
      la[0] == 1 && la[1] == 2 && la[2] == 3 && la[3] == 9);
    check("module variable {9, mk3(5)}",
      lb[0] == 9 && lb[1] == 5 && lb[2] == 6 && lb[3] == 7);
    if (fails == 0) $display("ALL PASS"); else $display("%0d FAIL", fails);
    $finish;
  end
endmodule
"#;
    let o = messages(src, 100);
    assert!(o.iter().any(|m| m == "ALL PASS"), "no ALL PASS: {o:?}");
    let pass: Vec<_> = o.iter().filter(|m| m.starts_with("PASS ")).collect();
    assert_eq!(pass.len(), 5, "expected 5 PASS lines: {o:?}");
}

#[test]
fn concatenation_with_a_known_wrong_item_count_is_still_rejected() {
    let src = r#"
module top;
  int bad[4] = {1, 2};
endmodule
"#;
    let err = simulate(src, 10).err().expect("should be rejected");
    assert!(
        err.contains("unpacked array concatenation has 2 elements"),
        "expected count mismatch error, got: {err}"
    );
    assert!(
        err.contains("§10.10.1"),
        "error should cite §10.10.1, got: {err}"
    );
}
