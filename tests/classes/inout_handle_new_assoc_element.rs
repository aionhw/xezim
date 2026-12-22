//! §7.8.6, §8.4, §13.5.2: an associative-array element that does not exist
//! reads null when the elements are class handles. A handle passed `inout`
//! into such an element of a class property started as a 1-bit x, and the
//! formal kept that width: handle 2 came back null, handle 3 as handle 1.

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

const ITEM: &str = r#"
  typedef enum { A, B, C } en;
  class item; int n; function new(int n); this.n = n; endfunction endclass
  item store[3];
  function automatic int num(item i); return i == null ? -1 : i.n; endfunction
  // A null handle takes a stored item; an existing one is bumped.
  function automatic void get(int k, inout item v);
    if (v == null) v = store[k]; else v.n += 100;
  endfunction
  function automatic void nest(int k, inout item v); get(k, v); endfunction
  task automatic tget(int k, inout item v); #1 if (v == null) v = store[k]; endtask
"#;

#[test]
fn inout_creates_the_element_it_names() {
    let out = lines(&format!(
        r#"
module top;
{ITEM}
  class env #(type T = item);
    item h[int], s[string], e[en], hh[int][string];
    T t[int];
    static item st[int];
    function void mget(int k, inout item v); if (v == null) v = store[k]; endfunction
    function void build();
      for (int i = 0; i < 3; i++) begin
        get(i, h[i]);
        mget(i, h[10 + i]);
        get(i, s[$sformatf("k%0d", i)]);
        nest(i, e[en'(i)]);
        get(i, hh[i]["x"]);
        get(i, t[i]);
        get(i, st[i]);
      end
    endfunction
    task run(); for (int i = 0; i < 3; i++) tget(i, h[20 + i]); endtask
  endclass
  initial begin
    env #(item) x = new;
    foreach (store[i]) store[i] = new(10 + i);
    x.build();
    x.run();
    foreach (x.h[i]) $display("T|h %0d %0d", i, num(x.h[i]));
    for (int i = 0; i < 3; i++)
      $display("T|%0d %0d %0d %0d %0d", num(x.s[$sformatf("k%0d", i)]), num(x.e[en'(i)]),
               num(x.hh[i]["x"]), num(x.t[i]), num(x.st[i]));
    $display("T|%0d %0d %0d", x.h.num(), x.s.num(), x.e.num());
  end
endmodule
"#
    ));
    assert_eq!(
        out,
        [
            "T|h 0 10",
            "T|h 1 11",
            "T|h 2 12",
            "T|h 10 10",
            "T|h 11 11",
            "T|h 12 12",
            "T|h 20 10",
            "T|h 21 11",
            "T|h 22 12",
            "T|10 10 10 10 10",
            "T|11 11 11 11 11",
            "T|12 12 12 12 12",
            "T|9 3 3",
        ]
    );
}

#[test]
fn inout_of_an_existing_element_reads_and_writes_it() {
    let out = lines(&format!(
        r#"
module top;
{ITEM}
  class env;
    item h[int];
    function void build(); get(1, h[1]); get(2, h[2]); get(0, h[2]); endfunction
  endclass
  initial begin
    env x = new;
    foreach (store[i]) store[i] = new(10 + i);
    x.build();
    $display("T|%0d %0d %0d", num(x.h[1]), num(x.h[2]), x.h[2] == store[2]);
  end
endmodule
"#
    ));
    assert_eq!(out, ["T|11 112 1"]);
}

#[test]
fn a_missing_handle_element_reads_null_and_creates_nothing() {
    let out = lines(&format!(
        r#"
module top;
{ITEM}
  typedef struct {{ item a[int]; logic [3:0] l[int]; }} st_t;
  class env #(type T = item);
    item h[int], hh[int][int], f[2][int];
    T t[int];
    static item st[string];
    process p[int];
    mailbox #(int) m[int];
    st_t s;
    function void show();
      $display("T|%b %b %b %b %b %b %b %b", h[1] == null, hh[1][2] == null, f[1][3] == null,
               t[1] == null, st["a"] == null, p[1] == null, m[1] == null, s.a[1] == null);
      $display("T|%0d %0d %0d", h.num(), hh.num(), s.a.num());
    endfunction
  endclass
  item g[int][int];
  initial begin
    env #(item) x = new;
    env #(logic [2:0]) y = new;
    x.show();
    $display("T|%b %b %b", x.h[1] == null, x.t[1] == null, g[1][2] == null);
    // A 4-state element still reads x.
    $display("T|%b %b", y.t[1], y.s.l[1]);
  end
endmodule
"#
    ));
    assert_eq!(
        out,
        ["T|1 1 1 1 1 1 1 1", "T|0 0 0", "T|1 1 1", "T|xxx xxxx"]
    );
}
