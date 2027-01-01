//! Compiled class-method element reads/writes on packed arrays through a
//! handle, local handle, handle chain, or virtual interface (`h.m[i]`,
//! `hh.m[i]`, `md.sub.m[i]`, `v.d[i]`, `v.d[i + 1]`), plus `this.own[i]` and
//! bare `own[i]`. Verified byte-for-byte against reference simulators.

use xezim::simulate;

fn run(src: &str) -> Vec<String> {
    simulate(src, 100_000)
        .unwrap_or_else(|e| panic!("simulate failed: {e}"))
        .output
        .iter()
        .map(|o| o.message.clone())
        .collect()
}

#[test]
fn compiled_handle_and_vif_packed_array_elem() {
    let out = run(r#"
interface bus;
  logic [3:0][7:0] d;
  logic [0:3][7:0] ad;
  logic [0:7] b1;
endinterface
class item;
  logic [3:0][7:0] m;
  logic [0:3][7:0] am;
endclass
class mid;
  item sub;
endclass
class c;
  item h;
  mid md;
  virtual bus v;
  logic [3:0][7:0] own;
  function logic [7:0] f_handle(int i); return h.m[i]; endfunction
  function logic [7:0] f_local(int i); item hh = h; return hh.m[i]; endfunction
  function logic [7:0] f_chain(int i); return md.sub.m[i]; endfunction
  function logic [7:0] f_this(int i); return this.own[i]; endfunction
  function logic [7:0] f_bare(int i); return own[i]; endfunction
  function logic [7:0] f_asc_handle(int i); return h.am[i]; endfunction
  function logic [7:0] f_vif(int i); return v.d[i]; endfunction
  function logic [7:0] f_vif_expr(int i); return v.d[i + 1]; endfunction
  function logic [7:0] f_vif_asc(int i); return v.ad[i]; endfunction
  function logic f_vif_1d_asc(int i); return v.b1[i]; endfunction
  function int f_self_width(int i); return (h.m[i] + 0); endfunction
  function void f_write_elem(int i, logic [7:0] val); h.m[i] = val; endfunction
endclass
module top;
  bus b();
  c o;
  item loc;
  mid mloc;
  initial begin
    o = new;
    loc = new;
    mloc = new;
    o.h = loc;
    o.md = mloc;
    mloc.sub = loc;
    o.v = b;
    loc.m = 32'h44332211;
    loc.am = 32'h11223344;
    o.own = 32'hAABBCCDD;
    b.d = 32'h88776655;
    b.ad = 32'h55667788;
    b.b1 = 8'b10110001;
    for (int k = 1; k <= 33; k++) begin
      if (k == 33) begin
        $display("handle=%h", o.f_handle(1));
        $display("local=%h", o.f_local(1));
        $display("chain=%h", o.f_chain(1));
        $display("this=%h", o.f_this(1));
        $display("bare=%h", o.f_bare(1));
        $display("asc_handle=%h", o.f_asc_handle(1));
        $display("vif=%h", o.f_vif(1));
        $display("vif_expr=%h", o.f_vif_expr(1));
        $display("vif_asc=%h", o.f_vif_asc(1));
        $display("vif_1d_asc=%b", o.f_vif_1d_asc(1));
        $display("self_width=%h", o.f_self_width(2));
        o.f_write_elem(1, 8'h99);
        $display("after_write=%h", loc.m);
      end else begin
        void'(o.f_handle(1));
        void'(o.f_local(1));
        void'(o.f_chain(1));
        void'(o.f_this(1));
        void'(o.f_bare(1));
        void'(o.f_asc_handle(1));
        void'(o.f_vif(1));
        void'(o.f_vif_expr(1));
        void'(o.f_vif_asc(1));
        void'(o.f_vif_1d_asc(1));
        void'(o.f_self_width(2));
        o.f_write_elem(1, 8'h22);
      end
    end
  end
endmodule
"#);
    let expected = [
        "handle=22",
        "local=22",
        "chain=22",
        "this=cc",
        "bare=cc",
        "asc_handle=22",
        "vif=66",
        "vif_expr=77",
        "vif_asc=66",
        "vif_1d_asc=0",
        "self_width=00000033",
        "after_write=44339911",
    ];
    assert_eq!(out, expected);
}
