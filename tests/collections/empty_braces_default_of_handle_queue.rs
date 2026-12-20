//! §7.10.4, §10.10.1, §13.5.3: `{}` is the empty queue or dynamic array
//! whatever the element type, so `process m[$] = {}` and
//! `virtual ifc q[$] = {}` are legal defaults and initializers. `{}` stays
//! illegal for a scalar and a fixed or associative array.

use xezim::simulate;

fn lines(src: &str) -> Vec<String> {
    simulate(src, 1000)
        .expect("simulate failed")
        .output
        .iter()
        .map(|o| o.message.clone())
        .filter(|l| l.starts_with("T|"))
        .collect()
}

#[test]
fn empty_braces_initialize_queues_of_process_and_virtual_interface() {
    let out = lines(
        r#"
interface ifc; int v; endinterface
module top;
  typedef process proc_t;
  typedef virtual ifc vif_t;
  class c #(type T = int);
    T q[$] = {};
    proc_t p[$] = {};
    vif_t v[] = {};
    virtual ifc w[$] = {};
    function int f(int n, process m[$] = {}, virtual ifc i[$] = {}, T k[$] = {});
      return n + 100 * m.size() + 10 * i.size() + k.size();
    endfunction
  endclass
  process mq[$] = {};
  initial begin
    c #(string) x = new;
    process lq[$];
    lq = {};
    lq.push_back(process::self());
    $display("T|%0d %0d", x.f(5), x.f(5, lq));
    mq = {lq[0]};
    mq = {mq, lq};
    $display("T|%0d", mq.size());
    mq = {};
    $display("T|%0d %0d %0d", mq.size(), x.p.size(), x.w.size());
  end
endmodule
"#,
    );
    assert_eq!(out, ["T|5 105", "T|2", "T|0 0 0"]);
}

#[test]
fn braces_of_the_wrong_shape_are_still_rejected() {
    for (decl, why) in [
        ("int a = {};", "'{ }' may only be used"),
        ("c a = {};", "'{ }' may only be used"),
        ("c a[2] = {};", "has 0 elements"),
        ("process a = {};", "'{ }' may only be used"),
        ("process a[2] = {};", "has 0 elements"),
        ("virtual ifc a = {};", "'{ }' may only be used"),
        ("virtual ifc a[2] = {};", "has 0 elements"),
        ("virtual ifc a[int] = {};", "an associative array cannot"),
        ("int a[2] = {1, 2, 3};", "has 3 elements"),
        ("int a[int] = {1, 2};", "an associative array cannot"),
    ] {
        let src = format!(
            "interface ifc; endinterface module automatic top; class c; endclass \
                 initial begin {decl} end endmodule"
        );
        let err = simulate(&src, 10)
            .err()
            .unwrap_or_else(|| panic!("`{decl}` was accepted"));
        assert!(err.contains(why), "`{decl}`: {err}");
    }
}
