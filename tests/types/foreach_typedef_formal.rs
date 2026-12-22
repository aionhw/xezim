//! §12.7.3 (§7.4, §7.5, §7.10): a `foreach` over a formal declared through a
//! typedef of an unpacked array, queue or dynamic array visits the actual
//! elements of the array, not the bits of the element type. A compiled
//! function bound such a formal to a placeholder register sized by the ELEMENT
//! type, so `fixed_foreach_dims` walked its bits — a `typedef int qi_t[$]`
//! formal ran 32 times reading 0 each time. A formal declared with the
//! dimension itself (`int q[$]`) was already right; only the typedef-inferred
//! collection formal went wrong (GitHub issue #2250). Reference-validated:
//! byte-for-byte against Verilator on all checks.

use xezim::simulate;

fn msgs(sim: &xezim::compiler::Simulator) -> Vec<String> {
    sim.output.iter().map(|o| o.message.clone()).collect()
}

/// The issue's reproducer: queue / dynamic-array / fixed-array typedef
/// formals in a module function, a package function and a static class
/// method, next to controls declared with the dimension itself.
#[test]
fn foreach_typedef_formal_visits_elements_compiled() {
    let src = r#"
package pk;
  typedef int qi_t[$];
  class util;
    extern static function string flatten(qi_t q);
  endclass
  function string util::flatten(qi_t q);
    string r;
    foreach (q[i]) r = {r, $sformatf("%0d ", q[i])};
    return r;
  endfunction
  function automatic string pkg_text(qi_t q);
    string r;
    foreach (q[i]) r = {r, $sformatf("%0d ", q[i])};
    return r;
  endfunction
endpackage

module top;
  typedef int qi_t[$];
  typedef int da_t[];
  typedef byte bq_t[$];
  typedef int fa_t[4];
  typedef int fb_t[3:0];
  typedef int fc_t[2:5];
  qi_t v = {5, 6};
  da_t d = '{7, 8, 9};
  bq_t b = {-1, 2};
  fa_t fa = '{1, 2, 3, 4};
  fb_t fb = '{10, 20, 30, 40};
  fc_t fc = '{5, 6, 7, 8};
  int fails = 0;

  function automatic qi_t mkq(int n);
    qi_t q;
    for (int i = 0; i < n; i++) q.push_back(i);
    return q;
  endfunction
  function automatic string joinq(qi_t q);
    string r;
    foreach (q[i]) r = {r, $sformatf("%0d ", q[i])};
    return r;
  endfunction
  function automatic string joind(da_t q);
    string r;
    foreach (q[i]) r = {r, $sformatf("%0d:%0d ", i, q[i])};
    return r;
  endfunction
  function automatic int sumb(bq_t q);
    int s = 0;
    foreach (q[i]) s += q[i];
    return s;
  endfunction
  function automatic string joina(fa_t q);
    string r;
    foreach (q[i]) r = {r, $sformatf("%0d:%0d ", i, q[i])};
    return r;
  endfunction
  function automatic string joinb(fb_t q);
    string r;
    foreach (q[i]) r = {r, $sformatf("%0d:%0d ", i, q[i])};
    return r;
  endfunction
  function automatic string joinc(fc_t q);
    string r;
    foreach (q[i]) r = {r, $sformatf("%0d:%0d ", i, q[i])};
    return r;
  endfunction
  function automatic string joinplain(int q[$]);
    string r;
    foreach (q[i]) r = {r, $sformatf("%0d ", q[i])};
    return r;
  endfunction
  function automatic int sumplain(int q[4]);
    int s = 0;
    foreach (q[i]) s += q[i];
    return s;
  endfunction

  task automatic check(string name, string got, string want);
    if (got == want) $display("TAG_PASS %s", name);
    else begin $display("TAG_FAIL %s: got [%s] want [%s]", name, got, want); fails++; end
  endtask

  initial begin
    check("mk_joinq", joinq(v), "5 6 ");
    check("mk_joinq_call", joinq(mkq(3)), "0 1 2 ");
    check("joind", joind(d), "0:7 1:8 2:9 ");
    check("sumb", $sformatf("%0d", sumb(b)), "1");
    check("joina", joina(fa), "0:1 1:2 2:3 3:4 ");
    check("joinb", joinb(fb), "3:10 2:20 1:30 0:40 ");
    check("joinc", joinc(fc), "2:5 3:6 4:7 5:8 ");
    check("joinplain", joinplain(v), "5 6 ");
    check("sumplain", $sformatf("%0d", sumplain(fa)), "10");
    check("pk_pkg_text", pk::pkg_text(v), "5 6 ");
    check("pk_flatten", pk::util::flatten(mkq(2)), "0 1 ");
    if (fails != 0) $display("ALL FAIL");
  end
endmodule
"#;
    let sim = simulate(src, 20).expect("simulate failed");
    let got = msgs(&sim);
    // With the bug, each of these (except the two controls) printed a string
    // of 32 zeros; every check line must PASS.
    let fails: Vec<_> = got
        .iter()
        .filter(|m| m.starts_with("TAG_FAIL") || *m == "ALL FAIL")
        .collect();
    assert!(
        fails.is_empty(),
        "typedef-declared collection formals must visit elements: {fails:?} (all output: {got:?})"
    );
    let passes: Vec<_> = got.iter().filter(|m| m.starts_with("TAG_PASS")).collect();
    assert_eq!(passes.len(), 11, "expected all 11 checks to pass: {got:?}");
}