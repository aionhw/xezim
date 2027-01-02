//! §8.25 / §18.4 / §18.5: `randomize()` on parameterized classes sizes
//! `rand` members (scalars, arrays, packed structs, sub-objects) from the
//! receiver's specialization, binds the receiver's specialization during
//! constraint solving/checking without leaking caller specializations, and
//! evaluates packed ranges in the receiver's parameter scope.

fn run_lines(src: &str) -> Vec<String> {
    let sim = xezim::simulate(src, 1000).expect("simulate");
    sim.output
        .iter()
        .map(|o| o.message.clone())
        .filter(|l| l.starts_with("T|"))
        .collect()
}

#[test]
fn param_class_randomize_specialized_and_default_widths() {
    let lines = run_lines(
        r#"
class rand_data #(
    parameter int unsigned IN_DATA_WIDTH       = 32,
    parameter int unsigned COEF_WIDTH          = 32,
    parameter int unsigned COEF_ROM_ADDR_WIDTH = 6
);
    localparam int unsigned accum_width = IN_DATA_WIDTH + COEF_WIDTH + COEF_ROM_ADDR_WIDTH;
    localparam int unsigned rand_width  = IN_DATA_WIDTH + COEF_WIDTH;

    rand bit [accum_width-1:0] a;
    rand bit unsigned [1:0] mode;

    constraint c_accum_corner {
        if (mode == 0) {
            a[accum_width-1:rand_width-2] == {(COEF_ROM_ADDR_WIDTH+2){1'b0}};
        } else if (mode == 1) {
            a[accum_width-1:rand_width-2] == {{(COEF_ROM_ADDR_WIDTH){1'b0}}, 2'b01};
        } else if (mode == 2) {
            a[accum_width-1:rand_width-2] == {{(COEF_ROM_ADDR_WIDTH){1'b1}}, 2'b10};
        } else if (mode == 3) {
            a[accum_width-1:rand_width-2] == {(COEF_ROM_ADDR_WIDTH+2){1'b1}};
        }
    }

    constraint mode_dist {
        mode inside {[0:3]};
    }
endclass

module top;
    localparam int unsigned TB_IN   = 4;
    localparam int unsigned TB_COEF = 4;
    localparam int unsigned TB_ADDR = 4;

    rand_data #(TB_IN, TB_COEF, TB_ADDR) narrow = new();
    rand_data #()                        wide   = new();
    rand_data #(8, 8, 4)                 mid    = new();
    // 32-bit constrained top slice (94-bit total): unsolvable by 1000-trial
    // rejection sampling (2^-32 per trial), proving CSP models `IfElse`.
    rand_data #(32, 32, 30)              csp32  = new();

    initial begin : main_blk
        automatic int bad_init   = 0;
        automatic int bad_narrow = 0;
        automatic int bad_wide   = 0;
        automatic int bad_mid    = 0;
        automatic int bad_csp32  = 0;
        automatic string s;

        if ($bits(narrow.a) != 12) bad_init++;
        if ($bits(wide.a)   != 70) bad_init++;
        if ($bits(mid.a)    != 20) bad_init++;
        if ($bits(csp32.a)  != 94) bad_init++;

        for (int m = 0; m < 4; m++) begin
            if (!narrow.randomize() with { mode == m; }) bad_narrow++;
            if (narrow.mode != m) bad_narrow++;
            s = $sformatf("%b", narrow.a);
            if ($bits(narrow.a) != 12 || s.len() != 12) bad_narrow++;
            if (m == 0 && narrow.a[11:6] != 6'b000000) bad_narrow++;
            if (m == 1 && narrow.a[11:6] != 6'b000001) bad_narrow++;
            if (m == 2 && narrow.a[11:6] != 6'b111110) bad_narrow++;
            if (m == 3 && narrow.a[11:6] != 6'b111111) bad_narrow++;
        end
        repeat (40) begin
            if (!narrow.randomize()) bad_narrow++;
            s = $sformatf("%b", narrow.a);
            if ($bits(narrow.a) != 12 || s.len() != 12) bad_narrow++;
            if (narrow.mode == 0 && narrow.a[11:6] != 6'b000000) bad_narrow++;
            if (narrow.mode == 1 && narrow.a[11:6] != 6'b000001) bad_narrow++;
            if (narrow.mode == 2 && narrow.a[11:6] != 6'b111110) bad_narrow++;
            if (narrow.mode == 3 && narrow.a[11:6] != 6'b111111) bad_narrow++;
        end

        for (int m = 0; m < 4; m++) begin
            if (!wide.randomize() with { mode == m; }) bad_wide++;
            if (wide.mode != m) bad_wide++;
            s = $sformatf("%b", wide.a);
            if ($bits(wide.a) != 70 || s.len() != 70) bad_wide++;
            if (m == 0 && wide.a[69:62] != 8'b00000000) bad_wide++;
            if (m == 1 && wide.a[69:62] != 8'b00000001) bad_wide++;
            if (m == 2 && wide.a[69:62] != 8'b11111110) bad_wide++;
            if (m == 3 && wide.a[69:62] != 8'b11111111) bad_wide++;
        end
        repeat (40) begin
            if (!wide.randomize()) bad_wide++;
            s = $sformatf("%b", wide.a);
            if ($bits(wide.a) != 70 || s.len() != 70) bad_wide++;
            if (wide.mode == 0 && wide.a[69:62] != 8'b00000000) bad_wide++;
            if (wide.mode == 1 && wide.a[69:62] != 8'b00000001) bad_wide++;
            if (wide.mode == 2 && wide.a[69:62] != 8'b11111110) bad_wide++;
            if (wide.mode == 3 && wide.a[69:62] != 8'b11111111) bad_wide++;
        end

        for (int m = 0; m < 4; m++) begin
            if (!mid.randomize() with { mode == m; }) bad_mid++;
            if (mid.mode != m) bad_mid++;
            s = $sformatf("%b", mid.a);
            if ($bits(mid.a) != 20 || s.len() != 20) bad_mid++;
            if (m == 0 && mid.a[19:14] != 6'b000000) bad_mid++;
            if (m == 1 && mid.a[19:14] != 6'b000001) bad_mid++;
            if (m == 2 && mid.a[19:14] != 6'b111110) bad_mid++;
            if (m == 3 && mid.a[19:14] != 6'b111111) bad_mid++;
        end

        for (int m = 0; m < 4; m++) begin
            if (!csp32.randomize() with { mode == m; }) bad_csp32++;
            if (csp32.mode != m) bad_csp32++;
            s = $sformatf("%b", csp32.a);
            if ($bits(csp32.a) != 94 || s.len() != 94) bad_csp32++;
            if (m == 0 && csp32.a[93:62] != 32'h0000_0000) bad_csp32++;
            if (m == 1 && csp32.a[93:62] != 32'h0000_0001) bad_csp32++;
            if (m == 2 && csp32.a[93:62] != 32'hffff_fffe) bad_csp32++;
            if (m == 3 && csp32.a[93:62] != 32'hffff_ffff) bad_csp32++;
        end

        $display("T| init=%0d narrow=%0d wide=%0d mid=%0d csp32=%0d bits=%0d,%0d,%0d,%0d",
            bad_init, bad_narrow, bad_wide, bad_mid, bad_csp32,
            $bits(narrow.a), $bits(wide.a), $bits(mid.a), $bits(csp32.a));
    end
endmodule
"#,
    );
    assert_eq!(
        lines,
        vec!["T| init=0 narrow=0 wide=0 mid=0 csp32=0 bits=12,70,20,94"]
    );
}

#[test]
fn param_class_randomize_null_check_caller_scope_and_inheritance() {
    let lines = run_lines(
        r#"
class item_plain;
    rand bit [7:0] len;
endclass

class item_shadow;
    rand bit [7:0] len;
    rand bit [7:0] LIM;
endclass

class base_rand #(
    parameter int unsigned W = 32,
    parameter int unsigned TAG = 6
);
    localparam int unsigned TOT = W + TAG;
    rand bit [TOT-1:0] v;
    rand bit [1:0] mode;
    constraint c_tag {
        if (mode == 2'd2) {
            v[TOT-1:W] == {{(TAG-2){1'b1}}, 2'b10};
        }
    }
    function int check_other(base_rand #(8, 4) other);
        return other.randomize() with { mode == 2'd2; };
    endfunction
endclass

class derived_rand extends base_rand #(8, 4);
endclass

class param_derived #(parameter int unsigned N = 2) extends base_rand #(N * 4, 4);
endclass

class drv #(parameter int unsigned MAX = 200);
    localparam int unsigned LIM = MAX - 1;
    item_plain  ip = new();
    item_shadow is = new();
    derived_rand d = new();

    function int go_plain();
        return ip.randomize() with { len == LIM; };
    endfunction

    function int go_local();
        return is.randomize() with { len == local::LIM; };
    endfunction

    function int go_derived();
        return d.randomize() with { mode == 2'd2; };
    endfunction
endclass

module top;
    base_rand #(8, 4)  b = new();
    base_rand #(32, 6) big = new();
    derived_rand       d = new();
    param_derived #(3) pd = new();
    drv #(10)          driver = new();

    initial begin : chk_blk
        automatic int bad_null   = 0;
        automatic int bad_caller = 0;
        automatic int bad_inh    = 0;

        // §18.11 randomize(null) checks constraints with receiver localparams.
        b.mode = 2'd2;
        b.v    = 12'b1110_0101_1010;
        if (b.randomize(null) != 1) bad_null++;
        b.v    = 12'b0000_0101_1010;
        if (b.randomize(null) != 0) bad_null++;

        // §18.7 caller class localparam in inline `with` (plain + local::).
        if (!driver.go_plain() || driver.ip.len != 8'd9) bad_caller++;
        if (!driver.go_local() || driver.is.len != 8'd9) bad_caller++;
        // Concrete subclass extending a parameterized base called from inside
        // a DIFFERENT parameterized caller must not inherit caller's spec.
        if (!driver.go_derived() || $bits(driver.d.v) != 12 || driver.d.v[11:8] != 4'b1110) bad_caller++;
        // Calling randomize on base_rand#(8,4) from inside base_rand#(32,6).
        if (!big.check_other(b) || $bits(b.v) != 12 || b.v[11:8] != 4'b1110) bad_caller++;

        // Standalone concrete derived class + parameterized derived class.
        if (!d.randomize() with { mode == 2'd2; }) bad_inh++;
        if ($bits(d.v) != 12 || d.v[11:8] != 4'b1110) bad_inh++;
        if (!pd.randomize() with { mode == 2'd2; }) bad_inh++;
        if ($bits(pd.v) != 16 || pd.v[15:12] != 4'b1110) bad_inh++;

        $display("T| null=%0d caller=%0d inh=%0d len=%0d,%0d pdbits=%0d",
            bad_null, bad_caller, bad_inh, driver.ip.len, driver.is.len, $bits(pd.v));
    end
endmodule
"#,
    );
    assert_eq!(lines, vec!["T| null=0 caller=0 inh=0 len=9,9 pdbits=16"]);
}

#[test]
fn param_class_randomize_subobject_joint_csp_and_recheck() {
    let lines = run_lines(
        r#"
class child_w #(parameter int unsigned W = 4);
    localparam int unsigned HI = W - 1;
    localparam int unsigned TOP_LO = W - 4;
    rand bit [HI:0] x;
    constraint c_top {
        x[HI:TOP_LO] == 4'ha;
    }
endclass

class parent_joint #(parameter int unsigned W = 32);
    localparam int unsigned HI = W - 1;
    rand child_w #(12) c = new();
    rand bit [11:0] y;
    constraint c_link {
        c.x == y;
        y == 12'habc;
    }
endclass

class parent_standalone #(parameter int unsigned W = 32);
    rand child_w #(12) c = new();
    rand bit [7:0] tag;
    constraint c_tag { tag == 8'h55; }
endclass

module top;
    parent_joint #(32)      pj = new();
    parent_standalone #(32) ps = new();

    initial begin : sub_blk
        automatic int bad_joint = 0;
        automatic int bad_alone = 0;

        if (!pj.randomize()) bad_joint++;
        if ($bits(pj.c.x) != 12 || pj.c.x != 12'habc || pj.y != 12'habc) bad_joint++;

        repeat (10) begin
            if (!ps.randomize()) bad_alone++;
            if ($bits(ps.c.x) != 12 || ps.c.x[11:8] != 4'ha || ps.tag != 8'h55) bad_alone++;
        end

        $display("T| joint=%0d alone=%0d cx=%h bits=%0d",
            bad_joint, bad_alone, pj.c.x, $bits(pj.c.x));
    end
endmodule
"#,
    );
    assert_eq!(lines, vec!["T| joint=0 alone=0 cx=abc bits=12"]);
}

#[test]
fn param_class_randomize_type_params_structs_arrays_and_ranges() {
    let lines = run_lines(
        r#"
class packet #(type T = bit [3:0]);
    rand struct packed {
        T         payload;
        bit [3:0] tag;
    } p;
    constraint c_p {
        p.payload == $bits(T)'(12'h3c9);
        p.tag     == 4'h7;
    }
endclass

typedef bit [0:7] asc_byte_t;

class tp_dir #(type T = bit [7:0]);
    rand T x;
    constraint c_x { x == 8'h01; }
endclass

class tp_slice #(type T = bit [0:7]);
    rand T x;
    constraint c_s { x[0:3] == 4'hb; }
endclass

class tp_bits #(type T = bit [3:0]);
    rand bit [0:$bits(T)-1] asc;
    constraint c_asc { asc[0:3] == 4'hb; }
endclass

class agg_rand #(parameter int unsigned W = 4, parameter int unsigned N = 2);
    typedef struct packed {
        bit [W-1:0] hi;
        bit [3:0]   lo;
    } pkt_t;

    rand bit [W-1:0]        arr [2];
    rand bit [W-1:0]        mat [N][N];
    rand pkt_t              pkt;
    rand bit [0:W-1]        asc;
    rand bit [W+3:4]        off;
    rand var signed [W-1:0] imp;
    rand bit [W-1:0]        fe_vec;

    constraint c_all {
        arr[0] == W'(12'ha55);
        arr[1] == W'(12'h5aa);
        mat[N-1][N-1] == W'(12'h7e3);
        pkt.hi == W'(12'h3c9);
        pkt.lo == 4'h7;
        asc[0:3] == 4'hb;
        off[W+3:W] == 4'hd;
        imp == -4'sd3;
        foreach (fe_vec[i]) {
            if (i == W - 1) fe_vec[i] == 1'b1;
        }
    }
endclass

module top;
    packet #(bit [11:0]) pkt16 = new();
    packet #()           pkt8  = new();

    tp_dir #(bit [7:0])  td_desc = new();
    tp_dir #(bit [0:7])  td_asc  = new();

    tp_slice #(bit [0:7])  ts_inline = new();
    tp_slice #(asc_byte_t) ts_td     = new();

    tp_bits #(bit [11:0]) tb12 = new();
    tp_bits #()           tb4  = new();

    agg_rand #(12, 3) wide_obj = new();
    agg_rand #()      def_obj  = new();

    initial begin : agg_blk
        automatic int bad_pkt = 0;
        automatic int bad_tp  = 0;
        automatic int bad_agg = 0;

        // Type-parameterized packed struct (16-bit vs default 8-bit).
        if (!pkt16.randomize()) bad_pkt++;
        if ($bits(pkt16.p) != 16 || pkt16.p.payload != 12'h3c9 || pkt16.p.tag != 4'h7) bad_pkt++;
        if (!pkt8.randomize()) bad_pkt++;
        if ($bits(pkt8.p) != 8 || pkt8.p.payload != 4'h9 || pkt8.p.tag != 4'h7) bad_pkt++;

        // Type-parameterized ascending vs descending scalar in both orders.
        if (!td_desc.randomize() || !td_asc.randomize()) bad_tp++;
        if (td_desc.x[0] != 1'b1 || td_desc.x[7] != 1'b0) bad_tp++;
        if (td_asc.x[0]  != 1'b0 || td_asc.x[7]  != 1'b1) bad_tp++;
        if (td_desc.x[0] != 1'b1 || td_asc.x[7]  != 1'b1) bad_tp++;

        // Type-parameterized ascending slice constraints (inline fragment + typedef).
        if (!ts_inline.randomize() || ts_inline.x[0:3] != 4'hb || (ts_inline.x >> 4) != 4'hb) bad_tp++;
        if (!ts_td.randomize()     || ts_td.x[0:3]     != 4'hb || (ts_td.x >> 4)     != 4'hb) bad_tp++;

        // `$bits(T)` ascending range across two specializations (both orders).
        if (!tb12.randomize() || $bits(tb12.asc) != 12 || tb12.asc[0:3] != 4'hb) bad_tp++;
        if (!tb4.randomize()  || $bits(tb4.asc)  != 4  || tb4.asc[0:3]  != 4'hb) bad_tp++;
        if (!tb12.randomize() || tb12.asc[0:3] != 4'hb) bad_tp++;

        // Value-parameterized 1D/N-D arrays, packed structs, ascending, offset, implicit, foreach.
        if (!wide_obj.randomize()) bad_agg++;
        if ($bits(wide_obj.arr[0]) != 12 || wide_obj.arr[0] != 12'ha55) bad_agg++;
        if ($bits(wide_obj.arr[1]) != 12 || wide_obj.arr[1] != 12'h5aa) bad_agg++;
        if ($bits(wide_obj.mat[2][2]) != 12 || wide_obj.mat[2][2] != 12'h7e3) bad_agg++;
        if ($bits(wide_obj.pkt) != 16 || wide_obj.pkt.hi != 12'h3c9 || wide_obj.pkt.lo != 4'h7) bad_agg++;
        if ($bits(wide_obj.asc) != 12 || wide_obj.asc[0:3] != 4'hb) bad_agg++;
        if ($bits(wide_obj.off) != 12 || wide_obj.off[15:12] != 4'hd) bad_agg++;
        if ($bits(wide_obj.imp) != 12 || wide_obj.imp != -12'sd3) bad_agg++;
        if ($bits(wide_obj.fe_vec) != 12 || wide_obj.fe_vec[11] != 1'b1) bad_agg++;

        if (!def_obj.randomize()) bad_agg++;
        if ($bits(def_obj.arr[0]) != 4 || def_obj.arr[0] != 4'h5) bad_agg++;
        if ($bits(def_obj.arr[1]) != 4 || def_obj.arr[1] != 4'ha) bad_agg++;
        if ($bits(def_obj.mat[1][1]) != 4 || def_obj.mat[1][1] != 4'h3) bad_agg++;
        if ($bits(def_obj.pkt) != 8 || def_obj.pkt.hi != 4'h9 || def_obj.pkt.lo != 4'h7) bad_agg++;
        if ($bits(def_obj.asc) != 4 || def_obj.asc[0:3] != 4'hb) bad_agg++;
        if ($bits(def_obj.off) != 4 || def_obj.off[7:4] != 4'hd) bad_agg++;
        if ($bits(def_obj.imp) != 4 || def_obj.imp != -4'sd3) bad_agg++;
        if ($bits(def_obj.fe_vec) != 4 || def_obj.fe_vec[3] != 1'b1) bad_agg++;

        $display("T| pkt=%0d tp=%0d agg=%0d p16=%h wmat=%h",
            bad_pkt, bad_tp, bad_agg, pkt16.p, wide_obj.mat[2][2]);
    end
endmodule
"#,
    );
    assert_eq!(lines, vec!["T| pkt=0 tp=0 agg=0 p16=3c97 wmat=7e3"]);
}
