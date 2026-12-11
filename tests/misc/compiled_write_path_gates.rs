//! Two fast paths on the procedural write path must not change what a design
//! observes.
//!
//! * `try_bind_virtual_iface` / `bind_vif_member` are gated on the design
//!   declaring an interface at all (§25.9). A design that DOES declare one must
//!   still bind a `virtual <iface>` variable by name rather than copying a
//!   value, and later member reads must dispatch through the binding.
//! * `resolve_hier_name` may answer from its per-node memo before running the
//!   renamed-local and package-ambiguity probes, guarded by a false-positive
//!   filter over `pkg_ambiguous_names` (§26.3). A name that two packages both
//!   declare is exactly the case the filter must not let through, so a bare
//!   reference inside a package subroutine must still read THAT package's
//!   storage.

use xezim::simulate;

/// §25.9: the virtual-interface binding probes are skipped wholesale when no
/// interface is declared. With one declared, `vif = bus` must remain a name
/// alias: the write through `vif` lands in `bus`, and reads through either
/// spelling agree.
#[test]
fn virtual_interface_still_binds_when_an_interface_is_declared() {
    let src = r#"
interface bus_if;
  logic [7:0] data;
  logic req;
endinterface

module top;
  bus_if bus();
  virtual bus_if vif;
  logic [7:0] through_handle, through_instance;
  initial begin
    vif = bus;
    vif.data = 8'h2a;
    bus.req  = 1'b1;
    #1;
    through_handle   = vif.data;
    through_instance = bus.data;
    $display("bound %02h %02h %0b", through_handle, through_instance, vif.req);
    $finish;
  end
endmodule
"#;
    let sim = simulate(src, 10).expect("virtual interface binding run");
    let out: Vec<_> = sim
        .output
        .iter()
        .map(|line| line.message.as_str())
        .collect();
    assert_eq!(out, ["bound 2a 2a 1"]);
}

/// §26.3: `counter` and `tag` are declared by BOTH packages, so they land in
/// `pkg_ambiguous_names` and the memo filter must not answer for them. A bare
/// `counter` inside a package subroutine still reads that package's own
/// storage, while the module's ordinary signals take the memo fast path.
#[test]
fn contested_package_names_still_resolve_per_package() {
    let src = r#"
package alpha;
  int counter = 40;
  function automatic int tag();    tag    = 1; endfunction
  function automatic int read_it(); read_it = counter; endfunction
endpackage

package beta;
  int counter = 7;
  function automatic int tag();    tag    = 2; endfunction
  function automatic int read_it(); read_it = counter; endfunction
endpackage

module top;
  import alpha::*;
  import beta::*;
  int total;
  int lane;
  initial begin
    for (int i = 0; i < 4; i++) begin
      lane  = i;
      total = total + lane;
      alpha::counter = alpha::counter + 1;
      beta::counter  = beta::counter + 1;
    end
    $display("a=%0d b=%0d total=%0d lane=%0d ta=%0d tb=%0d ra=%0d rb=%0d",
             alpha::counter, beta::counter, total, lane,
             alpha::tag(), beta::tag(), alpha::read_it(), beta::read_it());
    $finish;
  end
endmodule
"#;
    let sim = simulate(src, 10).expect("contested package name run");
    let out: Vec<_> = sim
        .output
        .iter()
        .map(|line| line.message.as_str())
        .collect();
    assert_eq!(
        out,
        ["a=44 b=11 total=6 lane=3 ta=1 tb=2 ra=44 rb=11"],
        "a package's own subroutine must read its own contested variable"
    );
}
