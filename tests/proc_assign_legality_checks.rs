//! #1873 Item 6 (Ch10 §10.6.1/§10.6.2, §6.5): legality checks for procedural
//! continuous `assign`/`deassign` targets and the mixed-driver rule.
//!
//! The reference simulator (and IEEE 1800-2017 §10.6.1) require the LHS of a
//! procedural `assign`/`deassign` to be a WHOLE variable: a bit-, part- or
//! element-select is illegal (reference vlog-10504), as is the field-select
//! of a locally-declared struct/union variable (reference "Field-select not
//! allowed"). A `deassign` LHS may not be a net. A hierarchical path through
//! a module/interface instance (`u.x`, `u.s.f`) names a whole signal of that
//! scope and stays legal, and `force`/`release` (which may target a select of
//! a net) are not restricted.
//!
//! Under §6.5 a variable may be written by one continuous `assign` or by
//! procedural statements but not by both: a module-level continuous `assign`
//! plus a procedural `assign` on the same variable is flagged (reference
//! vlog-12003).

fn rejects(src: &str, needle: &str) {
    let err = xezim::simulate(src, 100).err().expect("expected a rejection");
    assert!(
        err.contains(needle),
        "expected {:?} in rejection, got: {err}",
        needle
    );
}

fn accepts(src: &str) {
    if let Err(e) = xezim::simulate(src, 100) {
        panic!("expected acceptance, got rejection: {e}");
    }
}

#[test]
fn deassign_net_rejected() {
    rejects(
        "module top; wire w; initial begin deassign w; end endmodule",
        "target of a procedural assignment",
    );
}

#[test]
fn deassign_variable_bit_part_element_select_rejected() {
    rejects(
        "module top; logic [7:0] v; initial begin deassign v[0]; end endmodule",
        "whole variable",
    );
    rejects(
        "module top; logic [7:0] v; initial begin deassign v[3:0]; end endmodule",
        "whole variable",
    );
    rejects(
        "module top; logic [7:0] q[3]; initial begin deassign q[1]; end endmodule",
        "whole variable",
    );
}

#[test]
fn deassign_and_assign_struct_field_rejected() {
    rejects(
        "module top; typedef struct { logic f; } st_t; st_t s; \
         initial begin deassign s.f; end endmodule",
        "whole variable",
    );
    rejects(
        "module top; typedef struct { logic f; } st_t; st_t s; \
         initial begin assign s.f = 1'b1; end endmodule",
        "whole variable",
    );
}

#[test]
fn whole_variable_and_driver_forms_accepted() {
    // Whole-variable deassign is legal.
    accepts("module top; logic [7:0] v; initial begin deassign v; end endmodule");
    // force may target a variable bit-select / struct member.
    accepts(
        "module top; logic [7:0] v; initial begin force v[0] = 1'b1; end endmodule",
    );
    accepts(
        "module top; typedef struct { logic f; } st_t; st_t s; \
         initial begin force s.f = 1'b1; end endmodule",
    );
    // release may target a variable bit-select / a net.
    accepts("module top; logic [7:0] v; initial begin release v[0]; end endmodule");
    accepts("module top; wire w; initial begin release w; end endmodule");
    // A hierarchical path through a module instance is a whole signal of that
    // scope, not a local struct field — legal.
    accepts(
        "module sub; logic x; endmodule \
         module top; sub u(); initial begin assign u.x = 1'b1; end endmodule",
    );
    accepts(
        "module sub; typedef struct { logic f; } st_t; st_t s; endmodule \
         module top; sub u(); initial begin assign u.s.f = 1'b1; end endmodule",
    );
}

#[test]
fn force_select_on_nettype_net_must_drive_whole_net() {
    // §10.6.2 + reference vlog-13224: forcing a bit/part-select of a
    // user-defined nettype net is illegal; the whole net must be driven.
    rejects(
        "module top; nettype logic [7:0] nt; nt wn; \
         initial begin force wn[3:0] = 4'b1010; end endmodule",
        "whole net",
    );
    rejects(
        "module top; nettype logic [7:0] nt; nt wn; \
         initial begin force wn[0] = 1'b1; end endmodule",
        "whole net",
    );
    // Whole-net force and nettype release-select are fine.
    accepts("module top; nettype logic [7:0] nt; nt wn; \
             initial begin force wn = 8'hAB; end endmodule");
    accepts("module top; nettype logic [7:0] nt; nt wn; \
             initial begin release wn[3:0]; end endmodule");
    // A regular net may still be forced on a select.
    accepts("module top; wire [7:0] wn; initial begin force wn[0] = 1'b1; end endmodule");
}

#[test]
fn procedural_assign_conflicts_with_continuous_assign() {
    rejects(
        "module top; logic v; assign v = 1'b1; initial begin assign v = 1'b0; end endmodule",
        "continuous and procedural drivers",
    );
    // A lone procedural assign (no module-level continuous driver) is fine.
    accepts("module top; logic v; initial begin assign v = 1'b0; end endmodule");
}