//! Regression tests for standalone issues (#1834, #1839, #1848).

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

/// #1834: continuous assignment of a function returning an unpacked array
/// (`assign bc_map_table = f_table();`) populates every element and wakes
/// downstream readers (§10.3.2, §13.4.1).
#[test]
fn batch20_1834_cont_assign_unpacked_array_fn() {
    let sv = r#"
package pkg;
    typedef struct packed {
        logic [7:0] hwaddr;
        logic       l3_slice;
    } entry_t;
    localparam int DEPTH = 3;
    typedef entry_t table_func_t [DEPTH-1:0];
    function automatic table_func_t f_table;
        begin
            f_table = '{
                '{hwaddr: 8'h11, l3_slice: 1'b1},
                '{hwaddr: 8'h22, l3_slice: 1'b0},
                '{hwaddr: 8'h33, l3_slice: 1'b1}
            };
        end
    endfunction
    function automatic logic [DEPTH-1:0] f_shadow(input entry_t tbl[DEPTH-1:0]);
        for (integer i = 0; i < DEPTH; i++)
            f_shadow[i] = tbl[i].l3_slice;
    endfunction
endpackage

module child import pkg::*; (output logic [DEPTH-1:0] mask_o);
    entry_t bc_map_table[DEPTH-1:0];
    assign bc_map_table = f_table();
    assign mask_o = f_shadow(bc_map_table);
endmodule

module top;
    logic [2:0] mask;
    child u_c (.mask_o(mask));
    initial begin
        #1;
        if (mask !== 3'b101) $display("FAIL mask=%b", mask);
        if (u_c.bc_map_table[0] !== 9'h067) $display("FAIL T0=%h", u_c.bc_map_table[0]);
        if (u_c.bc_map_table[1] !== 9'h044) $display("FAIL T1=%h", u_c.bc_map_table[1]);
        if (u_c.bc_map_table[2] !== 9'h023) $display("FAIL T2=%h", u_c.bc_map_table[2]);
        $display("PASS_1834");
    end
endmodule
"#;
    let out = run_sv(sv);
    assert!(out.contains("PASS_1834"), "output:\n{out}");
}

/// #1839: `$countdrivers` (§20.14) reports real net driver counts, and
/// `$scope`/`$showscopes`/`$showvars`/`$list` (§21.2) emit real scope and
/// variable listings without stub warnings.
#[test]
fn batch20_1839_countdrivers_and_scope_tasks() {
    let sv = r#"
module leaf;
    logic [3:0] lv;
    initial lv = 4'hA;
endmodule

module top;
    wire w_undriven;
    wire w_one;
    wire w_two;
    reg  d1, d2;

    assign w_one = d1;
    assign w_two = d1;
    assign w_two = d2;

    leaf u_leaf();

    int forced, n01x, n0, n1, nx;
    int multi;

    initial begin
        d1 = 1'b1;
        d2 = 1'b0;
        #1;

        multi = $countdrivers(w_undriven, forced, n01x, n0, n1, nx);
        if (multi !== 0 || forced !== 0 || n01x !== 0 || n0 !== 0 || n1 !== 0 || nx !== 0)
            $display("FAIL undriven: m=%0d f=%0d a=%0d 0=%0d 1=%0d x=%0d", multi, forced, n01x, n0, n1, nx);

        multi = $countdrivers(w_one, forced, n01x, n0, n1, nx);
        if (multi !== 0 || forced !== 0 || n01x !== 1 || n0 !== 0 || n1 !== 1 || nx !== 0)
            $display("FAIL one: m=%0d f=%0d a=%0d 0=%0d 1=%0d x=%0d", multi, forced, n01x, n0, n1, nx);

        multi = $countdrivers(w_two, forced, n01x, n0, n1, nx);
        if (multi !== 1 || forced !== 0 || n01x !== 2 || n0 !== 1 || n1 !== 1 || nx !== 0)
            $display("FAIL two: m=%0d f=%0d a=%0d 0=%0d 1=%0d x=%0d", multi, forced, n01x, n0, n1, nx);

        force w_one = 1'b0;
        #1;
        multi = $countdrivers(w_one, forced, n01x, n0, n1, nx);
        if (forced !== 1) $display("FAIL forced=%0d", forced);
        release w_one;

        $showscopes;
        $showvars(u_leaf);
        $scope(top.u_leaf);
        $showvars;
        $list;
        $display("PASS_1839");
    end
endmodule
"#;
    let out = run_sv(sv);
    assert!(out.contains("PASS_1839"), "output:\n{out}");
    assert!(
        !out.contains("Warning: $countdrivers") && !out.contains("interactive task not supported"),
        "unexpected stub warning:\n{out}"
    );
    assert!(out.contains("module leaf top.u_leaf"), "missing $showscopes output:\n{out}");
    assert!(out.contains("top.u_leaf.lv"), "missing $showvars output:\n{out}");
    assert!(out.contains("module leaf (top.u_leaf)"), "missing $list output:\n{out}");
}

/// #1848: an `inout` or `output` virtual-interface formal of a parameterized
/// class static function copies back to a class property actual (`c.vif`) as
/// well as a local variable actual (`lv`) (§13.5.2, §25.9).
#[test]
fn batch20_1848_param_class_vif_inout_output_prop_writeback() {
    let sv = r#"
interface ifc();
    logic [7:0] a;
endinterface

class ent #(type T = int);
    T value;
endclass

class db #(type T = int);
    static ent#(T) q[$];
    static function void set(T v);
        ent#(T) e = new();
        e.value = v;
        q.push_back(e);
    endfunction
    static function bit get(inout T v);
        ent#(T) best = null;
        foreach (q[i]) best = q[i];
        if (best == null) return 0;
        v = best.value;
        return 1;
    endfunction
    static function bit get_out(output T v);
        ent#(T) best = null;
        foreach (q[i]) best = q[i];
        if (best == null) return 0;
        v = best.value;
        return 1;
    endfunction
endclass

class cfg_c;
    virtual ifc vif;
    virtual ifc vif_out;
endclass

module top;
    ifc i();
    initial begin
        cfg_c c = new();
        virtual ifc lv;
        i.a = 8'h5A;
        db#(virtual ifc)::set(i);
        if (db#(virtual ifc)::get(lv) !== 1'b1) $display("FAIL get lv");
        if (lv == null) $display("FAIL lv null");
        if (db#(virtual ifc)::get(c.vif) !== 1'b1) $display("FAIL get c.vif");
        if (c.vif == null) $display("FAIL c.vif null");
        if (c.vif.a !== 8'h5A) $display("FAIL c.vif.a=%h", c.vif.a);
        if (db#(virtual ifc)::get_out(c.vif_out) !== 1'b1) $display("FAIL get_out c.vif_out");
        if (c.vif_out == null) $display("FAIL c.vif_out null");
        if (c.vif_out.a !== 8'h5A) $display("FAIL c.vif_out.a=%h", c.vif_out.a);
        $display("PASS_1848");
    end
endmodule
"#;
    let out = run_sv(sv);
    assert!(out.contains("PASS_1848"), "output:\n{out}");
}
