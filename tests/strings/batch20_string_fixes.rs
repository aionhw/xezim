//! Regression tests for string & typedef-of-string issues (#1825, #1826,
//! #1827, #1828, #1830, #1831, #1832).

fn run_sv(sv: &str) -> String {
    let sim = xezim::simulate(sv, 1000).expect("simulation failed");
    let out = sim
        .output
        .iter()
        .map(|o| o.message.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        !out.contains("FAIL"),
        "unexpected FAIL in output:\n{out}"
    );
    out
}

/// #1825: string concatenation assigned to a task's `ref string` formal
/// writes through to the caller's storage (§13.5.2, §11.4.12.2).
#[test]
fn batch20_1825_task_ref_string_concat() {
    let sv = r#"
class Holder;
    string prop;
    task automatic append_prop(ref string rf);
        rf = {rf, "!"};
    endtask
endclass

module top;
    string sv;
    string sa[2];
    string sq[$];
    Holder h;

    task automatic t_cat(ref string rf);
        rf = {rf, "f"};
    endtask

    task automatic t_delay_loop(ref string rf);
        #1;
        for (int i = 0; i < 2; i++) begin
            rf = {rf, "x"};
        end
    endtask

    task automatic t_nested(ref string rf);
        t_cat(rf);
    endtask

    initial begin
        sv = "ab";
        t_cat(sv);
        if (sv !== "abf") $display("FAIL 1: %s", sv);

        t_delay_loop(sv);
        if (sv !== "abfxx") $display("FAIL 2: %s", sv);

        t_nested(sv);
        if (sv !== "abfxxf") $display("FAIL 3: %s", sv);

        sa[1] = "cd";
        t_cat(sa[1]);
        if (sa[1] !== "cdf") $display("FAIL 4: %s", sa[1]);

        sq.push_back("ef");
        t_cat(sq[0]);
        if (sq[0] !== "eff") $display("FAIL 5: %s", sq[0]);

        h = new();
        h.prop = "gh";
        t_cat(h.prop);
        if (h.prop !== "ghf") $display("FAIL 6: %s", h.prop);
        h.append_prop(h.prop);
        if (h.prop !== "ghf!") $display("FAIL 7: %s", h.prop);

        $display("PASS_1825");
    end
endmodule
"#;
    let out = run_sv(sv);
    assert!(out.contains("PASS_1825"), "output:\n{out}");
}

/// #1826: variables, parameters, package vars, instance vars, and collections
/// declared through a typedef of `string` behave as strings (§6.16, §6.18).
#[test]
fn batch20_1826_typedef_string_variables() {
    let sv = r#"
package pkg;
    typedef string pname_t;
    pname_t pv = "abc";
endpackage

typedef string name_t;
typedef name_t name2_t;

module child;
    name_t cv;
    initial begin
        cv = "abc";
        if (cv[1] !== 98) $display("FAIL child idx: %0d", cv[1]);
        if (!(cv < "b")) $display("FAIL child cmp");
    end
endmodule

module top;
    import pkg::*;
    parameter name_t P = "abc";
    name_t v;
    name2_t v2;
    pname_t vp;
    name_t arr[2];
    name_t q[$];
    child u();

    string fmt;
    initial begin
        #1;
        v = "abc";
        v2 = "abc";
        vp = "abc";
        arr[0] = "abc";
        q.push_back("abc");

        if (v[1] !== 98) $display("FAIL v[1]: %0d", v[1]);
        if (v2[1] !== 98) $display("FAIL v2[1]: %0d", v2[1]);
        if (vp[1] !== 98) $display("FAIL vp[1]: %0d", vp[1]);
        if (pv[1] !== 98) $display("FAIL pv[1]: %0d", pv[1]);
        if (P[1] !== 98) $display("FAIL P[1]: %0d", P[1]);
        if (u.cv[1] !== 98) $display("FAIL u.cv[1]: %0d", u.cv[1]);
        if (arr[0][1] !== 98) $display("FAIL arr[0][1]: %0d", arr[0][1]);
        if (q[0][1] !== 98) $display("FAIL q[0][1]: %0d", q[0][1]);

        fmt = $sformatf("[%s]", v);
        if (fmt !== "[abc]") $display("FAIL fmt: len=%0d %s", fmt.len(), fmt);
        if (!(v < "b")) $display("FAIL cmp");
        v[1] = "X";
        if (v !== "aXc") $display("FAIL char write: %s", v);
        $display("PASS_1826");
    end
endmodule
"#;
    let out = run_sv(sv);
    assert!(out.contains("PASS_1826"), "output:\n{out}");
}

/// #1827: `sa[i][j]` character select on string arrays in compiled loops,
/// continuous assigns, associative arrays, child instances, array formals,
/// and typedef-of-string arrays (§6.16.3, §7.4, §7.8, §13.5).
#[test]
fn batch20_1827_string_array_char_select() {
    let sv = r#"
typedef string s_t;

module child;
    string csa[2];
    int csum;
    initial begin
        csa[0] = "abc";
        csa[1] = "def";
        csum = 0;
        for (int i = 0; i < 2; i++) begin
            csum += csa[i][1];
        end
        if (csum !== (98 + 101)) $display("FAIL child csum: %0d", csum);
    end
endmodule

module top;
    string sa[3];
    string sa2[2][2];
    s_t ta[2];
    string ai[int];
    string as[string];
    string ms;
    bit trig;
    byte cont_b;
    always @(posedge trig) cont_b = ms[1];

    child u();

    function automatic int read_formal(string a[3]);
        return a[0][1] + a[1][1] + a[2][1];
    endfunction

    initial begin
        sa[0] = "abc";
        sa[1] = "def";
        sa[2] = "ghi";
        ms = "abc";
        trig = 1'b0;
        #1;
        trig = 1'b1;
        #1;
        begin
            int sum = 0;
            for (int i = 0; i < 3; i++) begin
                sum += sa[i][1];
            end
            if (sum !== 303) $display("FAIL loop sum: %0d", sum);
            if (!(sa[0][0] == "a")) $display("FAIL cmp a");
            if (sa[0][9] !== 0) $display("FAIL oob: %0d", sa[0][9]);
        end
        if (cont_b !== 98) $display("FAIL cont_b: %0d", cont_b);

        sa2[1][0] = "xyz";
        if (sa2[1][0][1] !== 121) $display("FAIL sa2: %0d", sa2[1][0][1]);

        ta[1] = "pqr";
        if (ta[1][1] !== 113) $display("FAIL ta: %0d", ta[1][1]);

        ai[5] = "abc";
        if (ai[5][1] !== 98) $display("FAIL ai: %0d", ai[5][1]);
        as["k"] = "def";
        if (as["k"][1] !== 101) $display("FAIL as: %0d", as["k"][1]);

        if (u.csa[1][1] !== 101) $display("FAIL u.csa: %0d", u.csa[1][1]);
        if (read_formal(sa) !== 303) $display("FAIL formal: %0d", read_formal(sa));

        $display("PASS_1827");
    end
endmodule
"#;
    let out = run_sv(sv);
    assert!(out.contains("PASS_1827"), "output:\n{out}");
}

/// #1828: process locals, function/task formals, and function returns declared
/// through a typedef of `string` behave as strings (§6.16, §6.18, §13.5).
#[test]
fn batch20_1828_typedef_string_locals_formals_returns() {
    let sv = r#"
typedef string name_t;
typedef name_t alias_t;

module top;
    function automatic int fn_formal(name_t a);
        string fmt = $sformatf("[%s]", a);
        if (fmt !== "[abc]") return -1;
        if (!(a < "b")) return -2;
        return a[1];
    endfunction

    function automatic name_t make_name();
        name_t tmp = "abc";
        return tmp;
    endfunction

    task automatic tk_formal(input name_t a, output int ch);
        ch = a[1];
    endtask

    initial begin
        name_t lv = "abc";
        alias_t rv;
        int ch;
        string fmt;
        if (lv[1] !== 98) $display("FAIL lv[1]: %0d", lv[1]);
        fmt = $sformatf("[%s]", lv);
        if (fmt !== "[abc]") $display("FAIL lv fmt: %s", fmt);
        if (!(lv < "b")) $display("FAIL lv cmp");
        lv[1] = "X";
        if (lv !== "aXc") $display("FAIL lv write: %s", lv);

        if (fn_formal("abc") !== 98) $display("FAIL fn_formal: %0d", fn_formal("abc"));
        rv = make_name();
        if (rv[1] !== 98) $display("FAIL rv[1]: %0d", rv[1]);
        tk_formal("abc", ch);
        if (ch !== 98) $display("FAIL tk_formal: %0d", ch);
        $display("PASS_1828");
    end
endmodule
"#;
    let out = run_sv(sv);
    assert!(out.contains("PASS_1828"), "output:\n{out}");
}

/// #1830: character selects on `string` members of structs (including class
/// properties, arrays, queues, nested structs) and `string`s reached through
/// call-rooted chains (§6.16, §6.16.3, §7.2, §13.4).
#[test]
fn batch20_1830_struct_member_and_call_chain_char_select() {
    let sv = r#"
typedef struct {
    string name;
    string names[2];
} pair_t;

typedef struct {
    pair_t inner;
} outer_t;

class Node;
    string t;
    Node nx;
endclass

class Box;
    Node n;
    pair_t p;
    pair_t parr[2];
    pair_t q[$];
    outer_t o;

    function Node get_inner();
        return n;
    endfunction

    function Box me();
        return this;
    endfunction

    static function Box mk();
        Box b = new();
        b.n = new();
        b.n.t = "xyz";
        return b;
    endfunction

    function int check_inside();
        int ok = 1;
        if (p.name[1] !== 98) ok = 0;
        if (this.parr[1].name[0] !== 117) ok = 0;
        if (get_inner().t[1] !== 121) ok = 0;
        return ok;
    endfunction
endclass

module top;
    Box h;

    function Box get();
        return h;
    endfunction

    function pair_t mkst();
        pair_t r;
        r.name = "abc";
        r.names[0] = "hi";
        r.names[1] = "yo";
        return r;
    endfunction

    initial begin
        h = new();
        h.n = new();
        h.n.t = "xyz";
        h.n.nx = new();
        h.n.nx.t = "mno";
        h.p.name = "abc";
        h.parr[0].name = "rst";
        h.parr[1].name = "uvw";
        h.parr[1].names[1] = "def";
        h.q.push_back(h.parr[1]);
        h.o.inner.name = "ijk";

        if (h.p.name[1] !== 98) $display("FAIL h.p.name: %0d", h.p.name[1]);
        if (h.parr[1].name[0] !== 117) $display("FAIL h.parr[1].name: %0d", h.parr[1].name[0]);
        if (h.parr[1].names[1][1] !== 101) $display("FAIL h.parr[1].names: %0d", h.parr[1].names[1][1]);
        if (h.q[0].name[2] !== 119) $display("FAIL h.q[0].name: %0d", h.q[0].name[2]);
        if (h.o.inner.name[1] !== 106) $display("FAIL h.o.inner.name: %0d", h.o.inner.name[1]);
        if (get().n.t[1] !== 121) $display("FAIL get().n.t: %0d", get().n.t[1]);
        if (get().n.nx.t[0] !== 109) $display("FAIL get().n.nx.t: %0d", get().n.nx.t[0]);
        if (get().p.name[1] !== 98) $display("FAIL get().p.name: %0d", get().p.name[1]);
        if (get().parr[1].name[2] !== 119) $display("FAIL get().parr: %0d", get().parr[1].name[2]);
        if (h.me().n.t[0] !== 120) $display("FAIL h.me().n.t: %0d", h.me().n.t[0]);
        if (Box::mk().n.t[1] !== 121) $display("FAIL Box::mk: %0d", Box::mk().n.t[1]);
        if (mkst().name[1] !== 98) $display("FAIL mkst: %0d", mkst().name[1]);
        if (h.check_inside() !== 1) $display("FAIL inside");

        $display("PASS_1830");
    end
endmodule
"#;
    let out = run_sv(sv);
    assert!(out.contains("PASS_1830"), "output:\n{out}");
}

/// #1831: a `string` (or typedef-of-string) declared inside top-module
/// `if`/`else`/`case`/`for`/nested generate blocks is registered as a string
/// (§6.16, §6.16.3, §27.5).
#[test]
fn batch20_1831_generate_block_string_select() {
    let sv = r#"
typedef string s_t;

module top;
    parameter int SEL = 1;

    if (SEL == 1) begin : g
        string s;
        s_t ts;
        initial begin
            s = "abc";
            ts = "def";
            if (s[1] !== 98) $display("FAIL g.s inner: %0d", s[1]);
            if (ts[1] !== 101) $display("FAIL g.ts inner: %0d", ts[1]);
        end
    end

    for (genvar i = 0; i < 2; i++) begin : ga
        string s;
        initial s = (i == 0) ? "abc" : "xyz";
    end

    string fmt;
    initial begin
        #1;
        if (g.s[1] !== 98) $display("FAIL g.s[1]: %0d", g.s[1]);
        if (g.ts[1] !== 101) $display("FAIL g.ts[1]: %0d", g.ts[1]);
        if (!(g.s < "b")) $display("FAIL g.s cmp");
        fmt = $sformatf("[%s]", g.s);
        if (fmt !== "[abc]") $display("FAIL g.s fmt: %s", fmt);
        if (ga[0].s[1] !== 98) $display("FAIL ga[0].s: %0d", ga[0].s[1]);
        if (ga[1].s[1] !== 121) $display("FAIL ga[1].s: %0d", ga[1].s[1]);
        $display("PASS_1831");
    end
endmodule
"#;
    let out = run_sv(sv);
    assert!(out.contains("PASS_1831"), "output:\n{out}");
}

/// #1832: `string` ports (input connected to literal/parameter/concat/cond/var,
/// output port, hierarchical read `u.q[1]`, and top-module string port) behave
/// as strings (§6.16, §6.16.3, §23.3.3).
#[test]
fn batch20_1832_string_port_select() {
    let sv = r#"
module sub(
    input string q_lit,
    input string q_param,
    input string q_cat,
    input string q_cond,
    input string q_var,
    output string o_str
);
    string fmt;
    initial begin
        o_str = "abc";
        #1;
        if (q_lit[1] !== 98) $display("FAIL q_lit: %0d", q_lit[1]);
        if (!(q_lit < "b")) $display("FAIL q_lit cmp");
        if (q_param[1] !== 98) $display("FAIL q_param: %0d", q_param[1]);
        if (q_cat[1] !== 98) $display("FAIL q_cat: %0d", q_cat[1]);
        if (q_cond[1] !== 98) $display("FAIL q_cond: %0d", q_cond[1]);
        if (q_var[1] !== 98) $display("FAIL q_var: %0d", q_var[1]);
        if (o_str[1] !== 98) $display("FAIL o_str: %0d", o_str[1]);
        fmt = $sformatf("[%s]", q_cat);
        if (fmt !== "[abc]") $display("FAIL q_cat fmt: %s", fmt);
    end
endmodule

module top(output string top_out);
    parameter string P = "abc";
    string s_var;
    string o_wire;
    bit sel;

    sub u(
        .q_lit("abc"),
        .q_param(P),
        .q_cat({"a", "bc"}),
        .q_cond(sel ? "abc" : "xyz"),
        .q_var(s_var),
        .o_str(o_wire)
    );

    initial begin
        sel = 1'b1;
        s_var = "abc";
        top_out = "abc";
        #2;
        if (u.q_lit[1] !== 98) $display("FAIL u.q_lit: %0d", u.q_lit[1]);
        if (u.q_var[1] !== 98) $display("FAIL u.q_var: %0d", u.q_var[1]);
        if (u.o_str[1] !== 98) $display("FAIL u.o_str: %0d", u.o_str[1]);
        if (o_wire[1] !== 98) $display("FAIL o_wire: %0d", o_wire[1]);
        if (top_out[1] !== 98) $display("FAIL top_out: %0d", top_out[1]);
        if (!(top_out < "b")) $display("FAIL top_out cmp");
        $display("PASS_1832");
    end
endmodule
"#;
    let out = run_sv(sv);
    assert!(out.contains("PASS_1832"), "output:\n{out}");
}
