//! §6.20.2, §8.25: a value argument is converted to the declared type of its
//! parameter, so `B#(20)` and `B#(4)` are one specialization when the
//! parameter is a `bit [3:0]`. Each spelling had statics of its own.
use super::check_output::check;

#[test]
fn argument_is_cut_to_the_parameter_width() {
    check(
        r#"package pk; typedef bit [3:0] nib; endpackage
module t;
  localparam LP = 4;
  class B #(bit [3:0] V = 0); static int n; static int q[$];
    function void put(int x); n++; q.push_back(x); endfunction
    function int v(); return V; endfunction
  endclass
  class S #(byte V = 0); static int n; endclass
  class U #(int unsigned V = 0); static int n; endclass
  class L #(bit [63:0] V = 0); static int n; endclass
  class P #(pk::nib V = 0); static int n; endclass
  class R #(bit [LP-1:0] V = 0); static int n; endclass
  class T #(type T = int); static int n; endclass
  class D #(bit [3:0] V = 20); static int n; endclass
  class E extends B#(20); endclass
  class M #(int N = 3) extends B#(N); endclass
  class X extends M#(36); endclass
  B#(20) b; B#(4) b4; E e; M#(52) m; X x; D d;
  initial begin
    b = new; b4 = new; e = new; m = new; x = new; d = new;
    b.put(1); b4.put(2); e.put(3); m.put(4); x.put(5);
    $display("%0d %0d %0d %0d %0d %0d", b.n, b4.n, e.n, m.n, x.n, B#(4)::q.size());
    $display("%0d %0d %0d", b.v(), m.v(), x.v());
    S#(200)::n = 1; U#(-1)::n = 2; L#(-1)::n = 3; P#(20)::n = 4; R#(20)::n = 5;
    T#(B#(20))::n = 6; d.n = 7;
    $display("%0d %0d %0d", S#(-56)::n, U#(4294967295)::n, L#(64'hFFFFFFFFFFFFFFFF)::n);
    $display("%0d %0d %0d %0d", P#(4)::n, R#(4)::n, T#(B#(4))::n, D#(4)::n);
  end
endmodule"#,
        &["5 5 5 5 5 5", "4 4 4", "1 2 3", "4 5 6 7"],
    );
}

/// A width that names an earlier parameter is that of the specialization.
#[test]
fn width_follows_an_earlier_parameter() {
    check(
        r#"module t;
  localparam W = 1;
  class B #(int W = 2, bit [W-1:0] V = 0); static int n; endclass
  initial begin
    B#(4, 20)::n = 1; B#(6, 20)::n = 2; B#(6, 4)::n = 3; B#(.V(5))::n = 4;
    $display("%0d %0d %0d %0d", B#(4, 4)::n, B#(6, 84)::n, B#(6, 4)::n, B#(2, 1)::n);
  end
endmodule"#,
        &["1 2 3 4"],
    );
}

/// A default that names an earlier parameter sees its converted value.
#[test]
fn default_follows_the_converted_value() {
    check(
        r#"module t;
  class B #(bit [3:0] V = 0, int Z = V + 1); static int n;
    function void put(); n++; endfunction
    function int z(); return Z; endfunction
  endclass
  class D extends B#(20); endclass
  class M #(int U = 3) extends B#(U); endclass
  B#(20) b; D d; M#(20) m;
  initial begin
    b = new; d = new; m = new; b.put(); d.put(); m.put();
    $display("%0d %0d %0d %0d", B#(4, 5)::n, b.z(), d.z(), m.z());
  end
endmodule"#,
        &["3 5 5 5"],
    );
}

/// A parameter without a declared range takes the value as written.
#[test]
fn argument_that_fits_is_kept() {
    check(
        r#"module t;
  class I #(int V = 0); static int n; endclass
  class N #(V = 0); static int n; endclass
  class G #(longint V = 0); static int n; endclass
  initial begin
    I#(20)::n = 1; I#(4)::n = 2; N#(20)::n = 3; N#(4)::n = 4;
    G#(4294967297)::n = 5; G#(1)::n = 6;
    $display("%0d %0d %0d %0d", I#(20)::n, I#(4)::n, N#(20)::n, N#(4)::n);
    $display("%0d %0d", G#(4294967297)::n, G#(1)::n);
  end
endmodule"#,
        &["1 2 3 4", "5 6"],
    );
}
