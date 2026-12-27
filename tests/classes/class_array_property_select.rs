//! §8.3: a class property that is an unpacked array, selected inside a
//! compiled procedural block (`bk.arr[i]` in an `always` block).
//!
//! `bk.arr` resolves to no signal, so the bytecode compiler asked the AST
//! interpreter for its value and got ONE number back — an array does not
//! reduce to a scalar — then took a bit of that. The accumulator stayed 0
//! while `$display("%0d", bk.arr[i])` printed the right element, because the
//! display goes through the interpreter, which walks the whole select. The
//! compiler now hands the interpreter the entire select whenever the base is
//! an identifier only the interpreter can evaluate.
//!
//! Expected values from the reference simulator.
use xezim::simulate;

fn messages(src: &str) -> Vec<String> {
    let sim = simulate(src, 100_000).expect("simulate failed");
    sim.output.iter().map(|o| o.message.clone()).collect()
}

/// The clocked block accumulates the LAST element the unrolled loop assigns
/// (all eight are non-blocking writes to the same target), so `acc2` grows by
/// `arr[7]` = 22 each of the twenty cycles.
#[test]
fn array_property_element_in_clocked_block() {
    let msgs = messages(
        "module tb;
  logic clk = 0; always #5 clk = ~clk;
  class bank;
    int prop = 7;
    int arr[8];
    function new(); foreach (arr[k]) arr[k] = k * 3 + 1; endfunction
  endclass
  bank bk = new();
  int acc = 0, acc2 = 0;
  int i;
  always @(posedge clk) begin
    for (i = 0; i < 8; i++) begin
      acc  <= acc + bk.prop;
      acc2 <= acc2 + bk.arr[i];
    end
  end
  initial begin
    repeat (20) @(posedge clk);
    #1 $display(\"acc=%0d acc2=%0d\", acc, acc2);
    $finish;
  end
endmodule",
    );
    assert!(
        msgs.iter().any(|m| m.contains("acc=140 acc2=440")),
        "class array property read as a scalar: {msgs:?}"
    );
}

/// A BIT of an element, and a part-select of one: the same base reaches the
/// bit-select and indexed-part-select paths, which each compiled their base
/// on its own.
#[test]
fn bit_and_part_select_of_array_property_element() {
    let msgs = messages(
        "module tb;
  logic clk = 0; always #5 clk = ~clk;
  class bank;
    int arr[4];
    function new(); foreach (arr[k]) arr[k] = 8 + k; endfunction
  endclass
  bank bk = new();
  int sel = 2;
  logic b = 0;
  logic [3:0] nib = 0, up = 0;
  always @(posedge clk) begin
    b   <= bk.arr[3][0];
    nib <= bk.arr[sel][3:0];
    up  <= bk.arr[1][0 +: 4];
  end
  initial begin
    repeat (2) @(posedge clk);
    #1 $display(\"b=%0b nib=%0d up=%0d\", b, nib, up);
    $finish;
  end
endmodule",
    );
    assert!(
        msgs.iter().any(|m| m.contains("b=1 nib=10 up=9")),
        "selects of a class array element: {msgs:?}"
    );
}

/// Fixed arrays retain individually addressable, typed cells even when only
/// a part-select of a previously untouched element is written (#1053).
#[test]
fn fixed_class_array_uses_dense_typed_cells() {
    let sim = simulate(
        r#"
class bank;
  byte data[8:1];
  logic [7:0] flags[1:8];
endclass
module tb;
  bank b;
  initial begin
    b = new;
    b.data[8][7:4] = 4'hf;
    b.flags[1][3:0] <= 4'h5;
    #1;
    $display("data=%0d zero=%0d flags=%b untouched=%b",
             $signed(b.data[8]), b.data[1], b.flags[1], b.flags[8]);
  end
endmodule
"#,
        10,
    )
    .expect("simulate failed");
    assert!(
        sim.output
            .iter()
            .any(|line| { line.message == "data=-16 zero=0 flags=xxxx0101 untouched=xxxxxxxx" }),
        "{:?}",
        sim.output
    );
    // Descending `byte data[8:1]` stays in dense `signals.elem_runs()`, while
    // plain ascending `logic [7:0] flags[1:8]` is stored directly in the
    // owning `ClassInstance::collections` slot without populating `signals`.
    assert!(
        sim.signals.elem_runs().any(|(name, first, values)| {
            name.ends_with("#data") && first == 1 && values.len() == 8
        }),
        "no run for #data"
    );
    assert!(
        !sim.signals
            .elem_runs()
            .any(|(name, _, _)| name.ends_with("#flags")),
        "#flags should live in ClassInstance::collections, not global signals"
    );
}

/// §7.4.6, §7.5, §7.10.1: only a queue can append at its current size.
#[test]
fn dynamic_array_element_write_preserves_length() {
    let msgs = messages(
        r#"
module top;
  class C; int d[]; int q[$]; endclass
  C c;
  initial begin
    c = new;
    c.d[0] = 1;
    $display("%0d", c.d.size());
    c.d = new[4];
    c.d[3] = 7; c.d[4] = 8; c.d[9] = 9;
    c.q[0] = 5;
    $display("%0d %0d %0d %0d", c.d.size(), c.d[3], c.q.size(), c.q[0]);
    $finish;
  end
endmodule
"#,
    );
    assert_eq!(msgs, ["0", "4 7 1 5"]);
}

/// §7.4.5, §11.5.1: computed indices select the whole struct.
#[test]
fn computed_struct_indices() {
    let msgs = messages(
        r#"
module top;
  typedef struct { int f; int g; } st_t;
  class C; st_t s [4]; st_t a [int]; endclass
  C c; st_t x; logic [7:0] k = 2; bit b = 1;
  initial begin
    c = new; c.s[2].f = 5; c.s[2].g = 6; c.a[2].f = 7; c.a[2].g = 8;
    x = c.s[k];              $display("%0d %0d", x.f, x.g);
    x = c.s[k[3:0]];         $display("%0d %0d", x.f, x.g);
    x = c.s[{1'b0, k[1:0]}]; $display("%0d %0d", x.f, x.g);
    x = c.s[b ? 2 : 1];      $display("%0d %0d", x.f, x.g);
    x = c.a[k[3:0]];         $display("%0d %0d", x.f, x.g);
    $finish;
  end
endmodule
"#,
    );
    assert_eq!(msgs, ["5 6", "5 6", "5 6", "5 6", "7 8"]);
}

/// §7.4.6: invalid indices cannot write the first element.
#[test]
fn unknown_indices_do_not_write_zero() {
    let msgs = messages(
        r#"
module top;
  typedef struct { int f; int g; } st_t;
  class C; st_t s [4]; int m [4][3]; int v [4]; endclass
  C c; st_t w, ms [4]; logic [3:0] k; int mm [4][3];
  initial begin
    c = new; k = 'x; w.f = 5; w.g = 6;
    foreach (c.s[i]) begin c.s[i].f = 0; c.s[i].g = 0; ms[i].f = 0; ms[i].g = 0; end
    c.v[k] = 9; c.m[k][1] = 9; c.m[1][k] = 9; mm[k][1] = 9;
    $display("%0d %0d %0d, module %0d", c.v[0], c.m[0][1], c.m[1][0], mm[0][1]);
    c.s[k].f = 9; ms[k].f = 9;
    $display("%0d, module %0d", c.s[0].f, ms[0].f);
    c.s[0].f = 0; ms[0].f = 0; c.s[k] = w; ms[k] = w;
    $display("%0d %0d, module %0d %0d", c.s[0].f, c.s[0].g, ms[0].f, ms[0].g);
    $finish;
  end
endmodule
"#,
    );
    assert_eq!(msgs, ["0 0 0, module 0", "0, module 0", "0 0, module 0 0"]);
}

/// §7.4.6, §7.8: preserve numeric indices and full associative keys.
#[test]
fn wide_property_indices() {
    let msgs = messages(
        r#"
module top;
  typedef struct { int f; int g; } st_t;
  class C; int f [8]; int d []; int q [$]; int m [8][2]; st_t t [logic [99:0]]; endclass
  C c; logic [99:0] w; int v [8]; st_t mt [logic [99:0]];
  initial begin
    c = new; c.d = new[8]; c.q = '{0, 0, 0, 0, 0, 0, 0, 0};
    w = 5; c.f[w] = 1; c.d[w] = 2; c.q[w] = 3; v[w] = 4;
    $display("%0d %0d %0d, module %0d", c.f[5], c.d[5], c.q[5], v[5]);
    w = (100'd1 << 80) + 1; c.m[w][1] = 9; v[w] = 9;
    $display("%0d, module %0d", c.m[1][1], v[1]);
    w = (100'd1 << 80) + 5; c.t[w] = '{8, 9};
    w = 5; c.t[w] = '{6, 7}; mt[w] = '{6, 7};
    $display("%0d %0d, module %0d %0d", c.t[w].f, c.t[w].g, mt[w].f, mt[w].g);
    w = (100'd1 << 80) + 5;
    $display("%0d %0d", c.t[w].f, c.t[w].g);
    $finish;
  end
endmodule
"#,
    );
    assert_eq!(
        msgs,
        ["1 2 3, module 4", "0, module 0", "6 7, module 6 7", "8 9"]
    );
}

/// §7.4.6: a write outside the declared range of a fixed-size array property
/// is ignored, from outside the class and from its methods.
#[test]
fn out_of_range_writes_to_fixed_array_properties_are_ignored() {
    let msgs = messages(
        r#"
module top;
  class B; int b[2:4]; endclass
  class C #(int N = 3) extends B;
    int i[3]; int d[4:2]; logic [7:0] v[3]; real r[3]; string s[3]; int p[N]; B h[3];
    function void set(int k); i[k] = 7; this.p[k] = 7; s[k] = "bad"; endfunction
    function void fill(); for (int j = 0; j < 10; j++) p[j] = j + 1; endfunction
  endclass
  C #(3) c; C #(5) c5; int k;
  initial begin
    c = new; c5 = new; k = 3;
    c.i[k] = 7; c.v[k] = 7; c.r[k] = 1.5; c.s[k] = "bad"; c.h[k] = c;
    $display("%0d %h %0.1f [%s] %0d", c.i[k], c.v[k], c.r[k], c.s[k], c.h[k] == null);
    c.i[-1] = 7; c.i[k] <= 7; c.i[k]++;
    #1 $display("%0d %0d", c.i[-1], c.i[k]);
    c.b[1] = 7; c.b[5] = 7; c.b[2] = 1; c.b[4] = 3; c.d[1] = 7; c.d[2] = 4; c.d[4] = 5;
    $display("%0d %0d %0d %0d, %0d %0d %0d", c.b[1], c.b[5], c.b[2], c.b[4], c.d[1], c.d[2], c.d[4]);
    c.p[k] = 7; c5.p[k] = 7; c5.p[5] = 7;
    $display("%0d %0d %0d", c.p[k], c5.p[k], c5.p[5]);
    c.set(3); $display("%0d %0d [%s]", c.i[3], c.p[3], c.s[3]);
    repeat (2000) c.fill();
    $display("%0d %0d %0d %0d", c.p[0], c.p[2], c.p[3], c.p[9]);
    $display("%0d %0d %0d", $size(c.i), $size(c.b), $size(c.p));
    $finish;
  end
endmodule
"#,
    );
    assert_eq!(
        msgs,
        [
            "0 xx 0.0 [] 1",
            "0 0",
            "0 0 1 3, 0 4 5",
            "0 7 0",
            "0 0 []",
            "1 3 0 0",
            "3 3 3",
        ]
    );
}

/// §7.4.6: a method reads every element of an array whose range does not
/// start at 0, also when no element write came first.
#[test]
fn method_reads_fixed_array_property_over_its_declared_range() {
    let msgs = messages(
        r#"
module top;
  class C;
    int d[7:4]; int a[4:7];
    function int at(int k); return d[k] * 100 + a[k]; endfunction
    function int total(); total = 0; for (int i = 4; i <= 7; i++) total += d[i]; endfunction
  endclass
  C c;
  initial begin
    c = new; c.d = '{1, 2, 3, 4}; c.a = '{5, 6, 7, 8};
    $display("%0d %0d %0d %0d", c.at(4), c.at(5), c.at(6), c.at(7));
    $display("%0d %0d %0d", c.total(), c.at(3), c.at(8));
    $finish;
  end
endmodule
"#,
    );
    assert_eq!(msgs, ["405 306 207 108", "10 0 0"]);
}

#[test]
fn wide_numeric_indices_name_the_same_fixed_property_element() {
    let msgs = messages(
        r#"
module top;
  class C;
    int a[4];
    function void put(logic [95:0] i, int v); a[i] = v; endfunction
    function int get(logic [95:0] i); return a[i]; endfunction
  endclass
  C c;
  logic [95:0] idx = 2;
  initial begin
    c = new;
    c.put(idx, 123);
    $display("%0d %0d %0d", c.a[2], c.get(idx), c.a[idx]);
    idx[90] = 1;
    c.put(idx, 999);
    $display("%0d %0d %0d", c.a[2], c.get(idx), c.a[idx]);
    $finish;
  end
endmodule
"#,
    );
    assert_eq!(msgs, ["123 123 123", "123 0 0"]);
}
