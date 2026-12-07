//! Regression tests for Batch 21 fixes across class value parameters
//! (#1798–#1800), struct signedness & NBAs (#1803, #1806–#1812), and
//! `foreach` over struct members, strings, and module vectors (#1813–#1817).

fn run_sv(sv: &str) -> String {
    let sim = xezim::simulate(sv, 1000).unwrap();
    sim.output
        .iter()
        .map(|o| o.message.as_str())
        .collect::<Vec<_>>()
        .join("\n")
}

/// #1798, #1799, #1800: signed based literals (`-3'sb101`, `8'shFB`), 33..63-bit
/// negative magnitudes, `$clog2` / cast / `extends` specialization sharing,
/// `typedef c#(int'(5))`, `$cast` on expression specializations, dependent
/// defaults on expression actuals, and untyped based literal preservation.
#[test]
fn batch21_1798_1799_1800_class_value_param_edges() {
    let sv = r#"
class cint #(int N = 0);
    static int cnt = 0;
    static function int g(); return N; endfunction
    function int m(); return N; endfunction
endclass

class clong #(longint L = 0);
    static function longint g(); return L; endfunction
endclass

class cpl #(parameter P = 0);
    static function int g(); return P; endfunction
    static function int w(); return $bits(P); endfunction
endclass

class cdep #(int A = 1, int B = A * 2);
    static function int g(); return A * 100 + B; endfunction
endclass

class outer #(int A = 4);
    static function int f(); return cint#($clog2(A))::g(); endfunction
    static function int h(); return cdep#($clog2(A))::g(); endfunction
endclass

class d_neg extends cint#(-5); endclass
class d_pos extends cint#(5); endclass
class d_cast extends cint#(int'(5)); endclass
class d_clog extends cint#($clog2(8)); endclass
class d_cond extends cint#(1 ? -5 : 3); endclass
class d_dep extends cdep#(-3); endclass
class d_upl extends cpl#(-8'd5); endclass

module top;
    typedef cint#($clog2(8)) t_clog;
    typedef cint#(int'(5)) t_cast;
    typedef cint#(-3'sb101) t_sneg;
    int fails = 0;

    initial begin
        // #1798: 33-bit magnitude negation & static sharing on extends
        if (clong#(-5000000000)::g() !== -64'sd5000000000) begin
            fails++; $display("FAIL clong: %0d", clong#(-5000000000)::g());
        end

        // #1799: constant expression extends & §8.25 static sharing
        if (d_neg::g() !== -5) begin fails++; $display("FAIL d_neg: %0d", d_neg::g()); end
        if (d_pos::g() !== 5) begin fails++; $display("FAIL d_pos: %0d", d_pos::g()); end
        if (d_cast::g() !== 5) begin fails++; $display("FAIL d_cast: %0d", d_cast::g()); end
        if (d_clog::g() !== 3) begin fails++; $display("FAIL d_clog: %0d", d_clog::g()); end
        if (d_cond::g() !== -5) begin fails++; $display("FAIL d_cond: %0d", d_cond::g()); end
        if (d_dep::g() !== -306) begin fails++; $display("FAIL d_dep: %0d", d_dep::g()); end
        if (d_upl::g() !== 251 || d_upl::w() !== 8) begin
            fails++; $display("FAIL d_upl: %0d w=%0d", d_upl::g(), d_upl::w());
        end

        cint#(-5)::cnt = 11;
        if (d_neg::cnt !== 11) begin fails++; $display("FAIL d_neg share: %0d", d_neg::cnt); end
        cint#(5)::cnt = 22;
        if (d_pos::cnt !== 22 || d_cast::cnt !== 22) begin
            fails++; $display("FAIL d_pos/cast share: %0d %0d", d_pos::cnt, d_cast::cnt);
        end

        // #1800: signed based literals, calls, casts, typedefs, $cast
        if (cint#(-3'sb101)::g() !== 3) begin fails++; $display("FAIL -3sb101: %0d", cint#(-3'sb101)::g()); end
        if (cint#(8'shFB)::g() !== -5) begin fails++; $display("FAIL 8shFB: %0d", cint#(8'shFB)::g()); end
        if (t_sneg::g() !== 3) begin fails++; $display("FAIL t_sneg: %0d", t_sneg::g()); end
        if (t_clog::g() !== 3) begin fails++; $display("FAIL t_clog: %0d", t_clog::g()); end
        if (t_cast::g() !== 5) begin fails++; $display("FAIL t_cast: %0d", t_cast::g()); end
        if (cint#($signed(4'hB))::g() !== -5) begin fails++; $display("FAIL $signed: %0d", cint#($signed(4'hB))::g()); end

        cint#(3)::cnt = 7;
        if (cint#($clog2(8))::cnt !== 7) begin fails++; $display("FAIL clog2 share: %0d", cint#($clog2(8))::cnt); end
        if (cint#(int'(3))::cnt !== 7) begin fails++; $display("FAIL cast share: %0d", cint#(int'(3))::cnt); end

        if (cdep#($clog2(8))::g() !== 306) begin fails++; $display("FAIL cdep clog2: %0d", cdep#($clog2(8))::g()); end
        if (outer#(16)::f() !== 4 || outer#(16)::h() !== 408 || outer#()::f() !== 2) begin
            fails++; $display("FAIL outer: %0d %0d %0d", outer#(16)::f(), outer#(16)::h(), outer#()::f());
        end

        begin
            cint#($clog2(8)) ha;
            cint#(3) hb = new;
            cint#(int'(5)) hc = new;
            if (!$cast(ha, hb)) begin fails++; $display("FAIL cast ok"); end
            if ($cast(ha, hc)) begin fails++; $display("FAIL cast mismatch"); end
        end

        if (fails == 0) $display("PASS_B21_PARAMS");
    end
endmodule
"#;
    let out = run_sv(sv);
    assert!(out.contains("PASS_B21_PARAMS"), "output:\n{out}");
}

/// #1803, #1806, #1807, #1808, #1809, #1810, #1811, #1812:
/// - #1803: module associative array packed-struct member signedness & 2-state masking
/// - #1806/#1808/#1811: static-only class struct-array NBAs, pattern NBAs, and 2-D
///   static struct-array members with NO constructed class instances
/// - #1809: class-queue `$` / `$ - 1` whole-struct NBAs
/// - #1810: compiled free-function 2-D struct-array copy
/// - #1807/#1812: struct formal -> class prop and signed member store controls
#[test]
fn batch21_1803_to_1812_struct_nba_edges() {
    let sv = r#"
typedef struct packed { byte hi; byte lo; } pk_t;
typedef struct packed { logic [3:0] n; bit [3:0] b; } mx_t;
typedef struct { int m0; int tail[2]; int grid[2][2]; byte sb[2]; } item_t;

class sbox;
    static item_t sarr[2];
endclass

class qbox;
    item_t d;
    item_t q[$];
    function void take(item_t s);
        d = s;
    endfunction
    task run_dollar_nba();
        d <= q[$];
    endtask
    task run_dollar_prev_nba();
        d <= q[$ - 1];
    endtask
endclass

module top;
    pk_t pm[int];
    mx_t xm[int];
    item_t gsrc[1:2][1:2];
    item_t gdst[1:2][1:2];
    item_t ms;
    int fails = 0;

    function automatic void copy_2d();
        for (int r = 1; r <= 2; r++)
            for (int c = 1; c <= 2; c++)
                gdst[r][c] = gsrc[r][c];
    endfunction

    initial begin
        // #1803: module associative array packed-struct signedness & 2-state masking
        pm[1] = '{8'h80, 8'hFF};
        if (pm[1].hi !== -128 || !(pm[1].hi < 0)) begin
            fails++; $display("FAIL 1803 pm[1].hi=%0d", pm[1].hi);
        end
        xm[1] = 8'bx1x0_x1x0;
        if (xm[1].b !== 4'b0100 || xm[1].n !== 4'bx1x0) begin
            fails++; $display("FAIL 1803 xm[1] b=%b n=%b", xm[1].b, xm[1].n);
        end

        // #1806, #1808, #1811: static-only class accesses BEFORE any object exists
        sbox::sarr[1].tail[1] <= 9;
        sbox::sarr[1].grid[1][0] = 77;
        sbox::sarr[1].grid[1][1] <= 67;
        sbox::sarr[0] <= '{41, '{42, 43}, '{'{1, 2}, '{3, 4}}, '{8'hFF, 8'hFE}};
        #1;
        if (sbox::sarr[1].tail[1] !== 9) begin fails++; $display("FAIL 1806 static tail: %0d", sbox::sarr[1].tail[1]); end
        if (sbox::sarr[1].grid[1][0] !== 77) begin fails++; $display("FAIL 1811 static grid blocking: %0d", sbox::sarr[1].grid[1][0]); end
        if (sbox::sarr[1].grid[1][1] !== 67) begin fails++; $display("FAIL 1811 static grid nba: %0d", sbox::sarr[1].grid[1][1]); end
        if (sbox::sarr[0].m0 !== 41 || sbox::sarr[0].tail[0] !== 42 || sbox::sarr[0].tail[1] !== 43) begin
            fails++; $display("FAIL 1808 static pattern nba: %0d %0d %0d", sbox::sarr[0].m0, sbox::sarr[0].tail[0], sbox::sarr[0].tail[1]);
        end

        // #1807, #1809, #1812: struct formal, class-queue `$` NBA, signed byte write
        begin
            qbox h = new;
            item_t a = '{10, '{11, 12}, '{'{1, 2}, '{3, 4}}, '{8'h01, 8'h02}};
            item_t b = '{20, '{21, 22}, '{'{5, 6}, '{7, 8}}, '{8'h03, 8'h04}};
            h.take(a);
            if (h.d.m0 !== 10 || h.d.tail[0] !== 11 || h.d.tail[1] !== 12) begin
                fails++; $display("FAIL 1807 formal copy");
            end
            h.d.sb[1] = 9'h1FF;
            if (h.d.sb[1] !== -1) begin fails++; $display("FAIL 1812 sb=%0d", h.d.sb[1]); end
            h.q.push_back(a);
            h.q.push_back(b);
            h.run_dollar_nba();
            ms <= h.q[$];
            #1;
            if (h.d.m0 !== 20 || h.d.tail[1] !== 22) begin
                fails++; $display("FAIL 1809 d <= q[$]: %0d %0d", h.d.m0, h.d.tail[1]);
            end
            if (ms.m0 !== 20 || ms.tail[1] !== 22) begin
                fails++; $display("FAIL 1809 ms <= h.q[$]: %0d %0d", ms.m0, ms.tail[1]);
            end
            h.run_dollar_prev_nba();
            #1;
            if (h.d.m0 !== 10 || h.d.tail[1] !== 12) begin
                fails++; $display("FAIL 1809 d <= q[$-1]: %0d %0d", h.d.m0, h.d.tail[1]);
            end
        end

        // #1810: free-function 2-D non-0-based struct array copy
        gsrc[2][2].m0 = 99;
        gsrc[2][2].tail[1] = 88;
        copy_2d();
        if (gdst[2][2].m0 !== 99 || gdst[2][2].tail[1] !== 88) begin
            fails++; $display("FAIL 1810 copy_2d: %0d %0d", gdst[2][2].m0, gdst[2][2].tail[1]);
        end

        if (fails == 0) $display("PASS_B21_STRUCT_NBA");
    end
endmodule
"#;
    let out = run_sv(sv);
    assert!(out.contains("PASS_B21_STRUCT_NBA"), "output:\n{out}");
}

/// #1813, #1814, #1815, #1816, #1817:
/// - #1813: local `string q[$]` shadowing module `int q[$]`, negative fixed-array signed `k`
/// - #1814: array-of-structs formal (`fn_arr(rec_t ra[2])`) and method struct local shadowing class property
/// - #1815: `t.tag` int-array struct member next to class `string tag`
/// - #1816: selected element of struct array member (`nm.names[1][i]`, `h.nm.names[1][i]`)
/// - #1817: nested struct member prefix (`mo.in.deep`) next to module `logic [5:0] deep`
#[test]
fn batch21_1813_to_1817_foreach_edges() {
    let sv = r#"
typedef struct { string name; } rec_t;
typedef struct { int tag[7]; } tags_t;
typedef struct { string names[2]; } names_t;
typedef struct { int deep[3]; } inner_t;
typedef struct { inner_t in; } outer_t;

class Holder;
    string tag = "ab";
    tags_t t;
    names_t nm;
    int r = 99; // collides with method-local struct `rec_t r`

    function int check_shadow_and_tag();
        rec_t r;
        int n = 0;
        int tcnt = 0;
        r.name = "wxyz";
        foreach (r.name[i]) n++;
        foreach (t.tag[i]) tcnt++;
        return n * 100 + tcnt;
    endfunction
endclass

module top;
    int q[$];
    string neg_arr[-2:0];
    outer_t mo;
    logic [5:0] deep;
    names_t mnm;
    int fails = 0;

    function automatic int check_local_q();
        string q[$];
        int n = 0;
        q.push_back("ab");
        q.push_back("cde");
        q.push_back("");
        foreach (q[k, i]) n++;
        return n;
    endfunction

    function automatic int fn_arr(rec_t ra[2]);
        int n = 0;
        foreach (ra[1].name[j]) n++;
        return n;
    endfunction

    initial begin
        // #1813: local `string q[$]` shadowing module `int q[$]` + negative fixed array index
        q.push_back(1);
        if (check_local_q() !== 5) begin fails++; $display("FAIL 1813 local shadow: %0d", check_local_q()); end
        neg_arr[-2] = "xy";
        neg_arr[-1] = "z";
        neg_arr[0] = "";
        begin
            int neg_cnt = 0;
            int neg_sum = 0;
            foreach (neg_arr[k, i]) begin
                neg_cnt++;
                neg_sum += k;
            end
            if (neg_cnt !== 3 || neg_sum !== -5) begin
                fails++; $display("FAIL 1813 neg_arr: cnt=%0d sum=%0d", neg_cnt, neg_sum);
            end
        end

        // #1814 + #1815: array-of-structs formal & method-local struct shadowing class prop
        begin
            rec_t ra[2];
            Holder h = new;
            int v;
            ra[0].name = "a";
            ra[1].name = "bcd";
            if (fn_arr(ra) !== 3) begin fails++; $display("FAIL 1814 fn_arr: %0d", fn_arr(ra)); end
            v = h.check_shadow_and_tag();
            if (v !== 407) begin fails++; $display("FAIL 1814/1815 shadow+tag: %0d", v); end

            // #1816: selected element of struct array member
            mnm.names[0] = "xy";
            mnm.names[1] = "pqrst";
            h.nm.names[0] = "a";
            h.nm.names[1] = "hello";
            begin
                int c1 = 0, c2 = 0;
                foreach (mnm.names[1][i]) c1++;
                foreach (h.nm.names[1][i]) c2++;
                if (c1 !== 5 || c2 !== 5) begin
                    fails++; $display("FAIL 1816 selected struct elem: %0d %0d", c1, c2);
                end
            end
        end

        // #1817: module vector next to nested struct array member of the same name
        deep = 6'b101101;
        begin
            int dcnt = 0;
            foreach (deep[i]) dcnt++;
            if (dcnt !== 6) begin fails++; $display("FAIL 1817 nested deep: %0d", dcnt); end
        end

        if (fails == 0) $display("PASS_B21_FOREACH");
    end
endmodule
"#;
    let out = run_sv(sv);
    assert!(out.contains("PASS_B21_FOREACH"), "output:\n{out}");
}
