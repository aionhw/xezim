//! Regression tests for struct signedness, patterns, queries, static & class
//! struct array issues (#1801, #1802, #1804, #1805, #1818, #1819, #1820,
//! #1821, #1822, #1823).

fn run_sv(sv: &str) -> String {
    let sim = xezim::simulate(sv, 1000).expect("simulation failed");
    let out = sim
        .output
        .iter()
        .map(|o| o.message.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(!out.contains("FAIL"), "unexpected FAIL in output:\n{out}");
    out
}

/// #1801: 2-D array member of a struct in a class property's queue, dynamic
/// array, or associative array reads and stores properly (§7.4.2).
#[test]
fn batch20_1801_class_coll_struct_2d_member() {
    let sv = r#"
typedef struct {
    int m[2][2];
    byte b[2][2];
} rec_t;

class Holder;
    rec_t q[$];
    rec_t da[];
    rec_t aa[int];

    function int check_inside();
        int ok = 1;
        if (q[0].m[1][0] !== 5) ok = 0;
        q[0].m[1][0] = 9;
        if (this.q[0].m[1][0] !== 9) ok = 0;
        return ok;
    endfunction
endclass

module top;
    Holder h;
    rec_t t;
    initial begin
        h = new();
        t.m[0][0] = 1; t.m[0][1] = 2; t.m[1][0] = 5; t.m[1][1] = 7;
        t.b[1][0] = -3;
        h.q.push_back(t);
        if (h.q[0].m[1][0] !== 5) $display("FAIL q read: %0d", h.q[0].m[1][0]);
        if (h.q[0].m[0][1] !== 2) $display("FAIL q read01: %0d", h.q[0].m[0][1]);
        if (h.check_inside() !== 1) $display("FAIL inside");
        h.q[0].m[1][0] += 4;
        if (h.q[0].m[1][0] !== 13) $display("FAIL q compound: %0d", h.q[0].m[1][0]);
        h.q[0].b[1][0] = 9'h1FF;
        if (h.q[0].b[1][0] !== -1) $display("FAIL q byte: %0d", h.q[0].b[1][0]);

        h.da = new[2];
        h.da[1].m[0][1] = 42;
        if (h.da[1].m[0][1] !== 42) $display("FAIL da: %0d", h.da[1].m[0][1]);

        h.aa[10] = t;
        if (h.aa[10].m[1][0] !== 5) $display("FAIL aa read: %0d", h.aa[10].m[1][0]);
        h.aa[10].m[1][0] = 77;
        if (h.aa[10].m[1][0] !== 77) $display("FAIL aa write: %0d", h.aa[10].m[1][0]);
        $display("PASS_1801");
    end
endmodule
"#;
    let out = run_sv(sv);
    assert!(out.contains("PASS_1801"), "output:\n{out}");
}

/// #1802: array members and nested struct members of class-held struct
/// elements keep their declared width, signedness, and 2-state-ness (§6.11.1, §10.7).
#[test]
fn batch20_1802_class_coll_struct_member_type_fit() {
    let sv = r#"
typedef struct {
    byte b[2];
    shortint s[2];
    bit [7:0] u[2];
} inner_t;

typedef struct {
    byte b[2];
    shortint s[2];
    int i[2];
    inner_t sub;
} rec_t;

class Holder;
    rec_t q[$];
    static rec_t sq[$];
endclass

module top;
    Holder h;
    rec_t r;

    function automatic rec_t mk();
        rec_t t;
        t.b[0] = -1;
        t.s[1] = -2;
        t.i[0] = -3;
        t.sub.b[0] = -4;
        return t;
    endfunction

    initial begin
        h = new();
        h.q.push_back(mk());
        if (h.q[0].b[0] !== -1) $display("FAIL fn b: %0d", h.q[0].b[0]);
        if (h.q[0].s[1] !== -2) $display("FAIL fn s: %0d", h.q[0].s[1]);
        if (h.q[0].i[0] !== -3) $display("FAIL fn i: %0d", h.q[0].i[0]);

        h.q[0].b[0] = 9'h1FF;
        h.q[0].s[1] = 17'h1FFFE;
        h.q[0].i[0] = 33'h1_FFFF_FFFF;
        h.q[0].sub.b[0] = 9'h1FF;
        h.q[0].sub.u[0] = 9'h1FF;
        if (h.q[0].b[0] !== -1) $display("FAIL store b: %0d", h.q[0].b[0]);
        if (h.q[0].s[1] !== -2) $display("FAIL store s: %0d", h.q[0].s[1]);
        if (h.q[0].i[0] !== -1) $display("FAIL store i: %0d", h.q[0].i[0]);
        if (h.q[0].sub.b[0] !== -1) $display("FAIL sub b: %0d", h.q[0].sub.b[0]);
        if (h.q[0].sub.u[0] !== 255) $display("FAIL sub u: %0d", h.q[0].sub.u[0]);

        Holder::sq.push_back(r);
        Holder::sq[0].s[1] = 17'h1FFFE;
        if (Holder::sq[0].s[1] !== -2) $display("FAIL sq s: %0d", Holder::sq[0].s[1]);
        $display("PASS_1802");
    end
endmodule
"#;
    let out = run_sv(sv);
    assert!(out.contains("PASS_1802"), "output:\n{out}");
}

/// #1804: unwritten members of a static fixed array of structs read their
/// declared type defaults (§6.8, §7.2.2).
#[test]
fn batch20_1804_static_struct_array_unwritten_defaults() {
    let sv = r#"
typedef struct {
    int n = 5;
    logic [7:0] v;
    bit [2:0] b3;
    int tail[2];
} rec_t;

class Box;
    static rec_t sr[2];
endclass

module top;
    initial begin
        if (Box::sr[1].v !== 8'hxx) $display("FAIL v: %b", Box::sr[1].v);
        if ($bits(Box::sr[1].v) !== 8) $display("FAIL bits v: %0d", $bits(Box::sr[1].v));
        if ($bits(Box::sr[1].b3) !== 3) $display("FAIL bits b3: %0d", $bits(Box::sr[1].b3));
        if (Box::sr[1].b3 !== 3'b000) $display("FAIL b3: %b", Box::sr[1].b3);
        if (Box::sr[1].n !== 5) $display("FAIL init n: %0d", Box::sr[1].n);
        $display("PASS_1804");
    end
endmodule
"#;
    let out = run_sv(sv);
    assert!(out.contains("PASS_1804"), "output:\n{out}");
}

/// #1805: array query functions (`$size`, `$left`, `$right`, `$high`, `$low`,
/// `$increment`, `$dimensions`, `$unpacked_dimensions`, `$bits`) on unpacked-
/// array members of structs in class arrays and static struct properties (§20.7).
#[test]
fn batch20_1805_class_struct_elem_array_queries() {
    let sv = r#"
typedef struct {
    int n;
    int tail[3];
    int grid[2][4];
    int rev[3:0];
} rec_t;

class Holder;
    rec_t ia[2];
    static rec_t sa[2];
    static rec_t one;
    rec_t q[$];

    function int check_inside();
        int ok = 1;
        if ($size(ia[1].tail) !== 3) ok = 0;
        if ($size(this.ia[1].tail) !== 3) ok = 0;
        if ($size(sa[1].tail) !== 3) ok = 0;
        if ($bits(ia[1].tail) !== 96) ok = 0;
        return ok;
    endfunction
endclass

module top;
    Holder h;
    initial begin
        h = new();
        if ($size(h.ia[1].tail) !== 3) $display("FAIL size ia: %0d", $size(h.ia[1].tail));
        if ($size(Holder::sa[1].tail) !== 3) $display("FAIL size sa: %0d", $size(Holder::sa[1].tail));
        if ($size(Holder::one.tail) !== 3) $display("FAIL size one: %0d", $size(Holder::one.tail));
        if ($size(h.q[0].tail) !== 3) $display("FAIL size q: %0d", $size(h.q[0].tail));
        if ($left(h.ia[1].tail) !== 0) $display("FAIL left: %0d", $left(h.ia[1].tail));
        if ($right(h.ia[1].tail) !== 2) $display("FAIL right: %0d", $right(h.ia[1].tail));
        if ($high(h.ia[1].tail) !== 2) $display("FAIL high: %0d", $high(h.ia[1].tail));
        if ($increment(h.ia[1].tail) !== -1) $display("FAIL inc: %0d", $increment(h.ia[1].tail));
        if ($dimensions(h.ia[1].tail) !== 2) $display("FAIL dims: %0d", $dimensions(h.ia[1].tail));
        if ($unpacked_dimensions(h.ia[1].tail) !== 1) $display("FAIL udims: %0d", $unpacked_dimensions(h.ia[1].tail));
        if ($bits(h.ia[1].tail) !== 96) $display("FAIL bits: %0d", $bits(h.ia[1].tail));
        if ($size(h.ia[1].grid, 2) !== 4) $display("FAIL grid2: %0d", $size(h.ia[1].grid, 2));
        if ($left(h.ia[1].rev) !== 3 || $right(h.ia[1].rev) !== 0) $display("FAIL rev");
        if (h.check_inside() !== 1) $display("FAIL inside");
        $display("PASS_1805");
    end
endmodule
"#;
    let out = run_sv(sv);
    assert!(out.contains("PASS_1805"), "output:\n{out}");
}

/// #1818: assignment pattern written directly to a fixed-array member of a
/// struct held by a class property (`c.vals = '{1, 2, 3, 4, 5}`) (§10.9.1, §7.2).
#[test]
fn batch20_1818_class_struct_array_member_pattern() {
    let sv = r#"
typedef struct {
    int vals[5];
    int tally;
} box_t;

class Holder;
    box_t b;
    box_t bs[2];

    function new();
        b.tally = 99;
        b.vals = '{1, 2, 3, 4, 5};
    endfunction
endclass

module top;
    Holder k;
    initial begin
        k = new();
        if (k.b.vals[0] !== 1 || k.b.vals[4] !== 5 || k.b.tally !== 99)
            $display("FAIL ctor: %0d %0d %0d", k.b.vals[0], k.b.vals[4], k.b.tally);
        k.b.vals = '{9, 8, 7, 6, 5};
        if (k.b.vals[0] !== 9 || k.b.vals[4] !== 5 || k.b.tally !== 99)
            $display("FAIL outside: %0d %0d %0d", k.b.vals[0], k.b.vals[4], k.b.tally);
        k.bs[1].vals = '{default: 11};
        if (k.bs[1].vals[0] !== 11 || k.bs[1].vals[4] !== 11)
            $display("FAIL bs[1]: %0d %0d", k.bs[1].vals[0], k.bs[1].vals[4]);
        $display("PASS_1818");
    end
endmodule
"#;
    let out = run_sv(sv);
    assert!(out.contains("PASS_1818"), "output:\n{out}");
}

/// #1819: store into a member of a task, function, or class method local
/// struct converts to the member's declared width and signedness (§6.11.3, §10.7).
#[test]
fn batch20_1819_subroutine_local_struct_member_signedness() {
    let sv = r#"
typedef struct {
    byte b1;
    byte unsigned ub1;
    shortint sh[2];
    int i1;
} rec_t;

module top;
    function automatic int check_fn();
        rec_t t;
        t.b1 = 9'h1FF;
        t.ub1 = -1;
        t.sh[1] = 17'h1FFFE;
        t.i1 = 33'h1_FFFF_FFFF;
        if (t.b1 !== -1) return 1;
        if (t.ub1 !== 255) return 2;
        if (t.sh[1] !== -2) return 3;
        if (!(t.i1 < 0)) return 4;
        t.b1 = 8'h7F;
        t.b1++;
        if (t.b1 !== -128) return 5;
        return 0;
    endfunction

    task automatic check_tk(output int rc);
        rec_t t;
        t.b1 = 9'h1FF;
        t.ub1 = -1;
        rc = (t.b1 === -1 && t.ub1 === 255) ? 0 : 1;
    endtask

    initial begin
        int rc;
        if (check_fn() !== 0) $display("FAIL fn: %0d", check_fn());
        check_tk(rc);
        if (rc !== 0) $display("FAIL tk");
        $display("PASS_1819");
    end
endmodule
"#;
    let out = run_sv(sv);
    assert!(out.contains("PASS_1819"), "output:\n{out}");
}

/// #1820: store into an array member of a block-local array of structs
/// converts to the member's declared width and signedness (§6.11.3, §7.2, §10.7).
#[test]
fn batch20_1820_block_local_struct_array_member_store() {
    let sv = r#"
typedef struct {
    byte sb[2];
    shortint sh[2];
    byte unsigned ub[2];
    bit [7:0] v8[2];
} rec_t;

module top;
    task automatic check_tk(output int rc);
        rec_t arr[2];
        arr[1].sb[0] = 9'h1FF;
        arr[1].sh[1] = 17'h1FFFE;
        arr[0].ub[1] = -1;
        rc = (arr[1].sb[0] === -1 && arr[1].sh[1] === -2 && arr[0].ub[1] === 255) ? 0 : 1;
    endtask

    initial begin
        rec_t arr[2];
        rec_t loc;
        int rc;
        arr[1].sb[0] = 9'h1FF;
        arr[1].sh[1] = 17'h1FFFE;
        arr[0].ub[1] = -1;
        loc.v8[0] = -1;
        if (arr[1].sb[0] !== -1) $display("FAIL sb: %0d", arr[1].sb[0]);
        if (arr[1].sh[1] !== -2) $display("FAIL sh: %0d", arr[1].sh[1]);
        if (arr[0].ub[1] !== 255) $display("FAIL ub: %0d", arr[0].ub[1]);
        if (loc.v8[0] !== 255) $display("FAIL loc v8: %0d", loc.v8[0]);
        check_tk(rc);
        if (rc !== 0) $display("FAIL tk");
        $display("PASS_1820");
    end
endmodule
"#;
    let out = run_sv(sv);
    assert!(out.contains("PASS_1820"), "output:\n{out}");
}

/// #1821: pure `output` unpacked-struct formal seeds members with typed
/// defaults and signedness, and struct return variables with typedef'd dims
/// seed their members with typed defaults (§6.8, §6.11.3, §13.5).
#[test]
fn batch20_1821_output_struct_formal_and_return_seeds() {
    let sv = r#"
typedef byte pair_t[2];

typedef struct {
    byte b;
    int i;
    longint l;
    pair_t p;
} rec_t;

module top;
    function automatic rec_t make();
        make.b = -1;
        make.i = -3;
        make.l = -4;
        make.p[0] = -2;
        make.p[1] = -4;
        if (make.p[1] !== -4) $display("FAIL ret p[1]: %0d", make.p[1]);
    endfunction

    task automatic fill(output rec_t o, output int ok);
        ok = 1;
        if (o.i !== 0) ok = 0;
        o = make();
        if (o.b !== -1) ok = 0;
        if (o.i !== -3) ok = 0;
        if (o.l !== -4) ok = 0;
        if (!(o.b < 0)) ok = 0;
    endtask

    initial begin
        rec_t dst;
        int ok;
        fill(dst, ok);
        if (ok !== 1) $display("FAIL inside fill");
        if (dst.b !== -1 || dst.i !== -3 || dst.l !== -4)
            $display("FAIL caller dst: %0d %0d %0d", dst.b, dst.i, dst.l);
        $display("PASS_1821");
    end
endmodule
"#;
    let out = run_sv(sv);
    assert!(out.contains("PASS_1821"), "output:\n{out}");
}

/// #1822: whole struct returned by a call or `output` formal into a block-
/// local struct preserves signed member signedness (§6.11.3, §7.2, §13.4.1).
#[test]
fn batch20_1822_block_local_whole_struct_call_and_output_signedness() {
    let sv = r#"
typedef struct {
    byte b;
    int i;
    longint l;
} rec_t;

module top;
    function automatic rec_t make();
        rec_t r;
        r.b = -1;
        r.i = -3;
        r.l = -4;
        return r;
    endfunction

    task automatic out_t(output rec_t o);
        o = make();
    endtask

    initial begin
        rec_t d1, d2;
        d1 = make();
        if (d1.b !== -1) $display("FAIL d1.b: %0d", d1.b);
        if (d1.i !== -3) $display("FAIL d1.i: %0d", d1.i);
        if (d1.l !== -4) $display("FAIL d1.l: %0d", d1.l);
        if (!(d1.b < 0)) $display("FAIL d1.b < 0");

        out_t(d2);
        if (d2.b !== -1) $display("FAIL d2.b: %0d", d2.b);
        if (d2.i !== -3) $display("FAIL d2.i: %0d", d2.i);
        if (d2.l !== -4) $display("FAIL d2.l: %0d", d2.l);
        $display("PASS_1822");
    end
endmodule
"#;
    let out = run_sv(sv);
    assert!(out.contains("PASS_1822"), "output:\n{out}");
}

/// #1823: assignment-pattern struct item that is a call, method call, static
/// method call, `pop_front()`, conditional, or class property evaluates once
/// and distributes each member properly (§10.9.2).
#[test]
fn batch20_1823_pattern_struct_value_items() {
    let sv = r#"
typedef struct {
    byte b;
    int i;
    int a[2];
} inner_t;

typedef struct {
    int pad;
    inner_t r;
} outer_t;

class Maker;
    inner_t prop;
    static function inner_t smake();
        inner_t t;
        t.b = -2;
        t.i = -5;
        t.a[0] = -20;
        t.a[1] = -21;
        return t;
    endfunction
endclass

module top;
    int calls = 0;
    inner_t q[$];
    outer_t go;
    Maker mk;

    function automatic inner_t make();
        inner_t t;
        calls++;
        t.b = -1;
        t.i = -3;
        t.a[0] = -10;
        t.a[1] = -11;
        return t;
    endfunction

    initial begin
        bit sel = 1'b1;
        inner_t alt;
        alt.b = 4; alt.i = 5; alt.a[0] = 6; alt.a[1] = 7;

        go = '{pad: 7, r: make()};
        if (calls !== 1) $display("FAIL calls: %0d", calls);
        if (go.pad !== 7 || go.r.b !== -1 || go.r.i !== -3 || go.r.a[0] !== -10 || go.r.a[1] !== -11)
            $display("FAIL make: %0d %0d %0d %0d", go.r.b, go.r.i, go.r.a[0], go.r.a[1]);

        go = '{pad: 8, r: Maker::smake()};
        if (go.r.b !== -2 || go.r.i !== -5 || go.r.a[0] !== -20 || go.r.a[1] !== -21)
            $display("FAIL smake: %0d %0d %0d %0d", go.r.b, go.r.i, go.r.a[0], go.r.a[1]);

        q.push_back(make());
        go = '{pad: 9, r: q.pop_front()};
        if (q.size() !== 0 || go.r.b !== -1 || go.r.i !== -3 || go.r.a[0] !== -10 || go.r.a[1] !== -11)
            $display("FAIL pop: sz=%0d %0d %0d", q.size(), go.r.b, go.r.i);

        go = '{pad: 10, r: sel ? make() : alt};
        if (calls !== 3 || go.r.b !== -1 || go.r.i !== -3)
            $display("FAIL cond: calls=%0d b=%0d i=%0d", calls, go.r.b, go.r.i);

        mk = new();
        mk.prop.b = 11; mk.prop.i = 22; mk.prop.a[0] = 33; mk.prop.a[1] = 44;
        go = '{pad: 12, r: mk.prop};
        if (go.r.b !== 11 || go.r.i !== 22 || go.r.a[0] !== 33 || go.r.a[1] !== 44)
            $display("FAIL prop: %0d %0d %0d %0d", go.r.b, go.r.i, go.r.a[0], go.r.a[1]);

        $display("PASS_1823");
    end
endmodule
"#;
    let out = run_sv(sv);
    assert!(out.contains("PASS_1823"), "output:\n{out}");
}

/// A call that returns a struct, passed directly as an argument, keeps the
/// signedness of its members (§6.11.3, §7.2, §13.4.1), nested ones too.
#[test]
fn struct_call_result_as_argument_keeps_member_signedness() {
    let sv = r#"
module top;
    typedef struct { shortint s; int unsigned u; } in_t;
    typedef struct { longint l; int i; byte a[2]; in_t n; int d[]; } dyn_t;
    typedef struct { longint l; int i; logic signed [3:0] p; logic [3:0] q; } plain_t;
    function automatic dyn_t mk_dyn(longint l);
        dyn_t r;
        r.l = l; r.i = l; r.a[0] = 1; r.a[1] = l; r.n.s = l; r.n.u = l;
        return r;
    endfunction
    function automatic plain_t mk_plain(longint l);
        plain_t r;
        r.l = l; r.i = l; r.p = -1; r.q = 15;
        return r;
    endfunction
    function automatic string dyn_signs(dyn_t x);
        return $sformatf("%0d %0d %0d %0d %0d %0d", x.l, x.i, x.a[1], x.n.s, x.n.u, x.l < 0);
    endfunction
    function automatic string plain_signs(plain_t x);
        return $sformatf("%0d %0d %0d %0d %0d", x.l, x.i, x.p, x.q, x.i < 0);
    endfunction
    int k = -12;
    initial begin
        $display("D %s", dyn_signs(mk_dyn(k)));
        $display("P %s", plain_signs(mk_plain(k)));
    end
endmodule
"#;
    let out = run_sv(sv);
    assert!(out.contains("D -12 -12 -12 -12 4294967284 1"), "output:\n{out}");
    assert!(out.contains("P -12 -12 -1 15 1"), "output:\n{out}");
}
