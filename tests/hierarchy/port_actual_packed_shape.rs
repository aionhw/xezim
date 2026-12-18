//! §7.4.1, §23.3.3: an input port connected to an ELEMENT of a parent's
//! multi-dimensional packed array keeps the formal's declared packed shape.
//! Substituting the actual (`v[1]`) for a flat formal (`input [247:0] p_i`)
//! re-interpreted the child's bit part-select `p_i[i*62 +: 62]` as an
//! ELEMENT select over the parent's remaining `[3:0]` dimension, so every
//! element read the same bits (the srb payload port of a slice stayed X and
//! poisoned the response-buffer clock gates — a full-design hello-world
//! hang). The formal now keeps its own net, driven by the connection assign.

use xezim::simulate;

fn out_of(sim: &xezim::compiler::Simulator) -> String {
    sim.output
        .iter()
        .map(|o| o.message.as_str())
        .collect::<Vec<_>>()
        .join("\n")
}

const EXPECT: &str = "R 0000001111111111 0000007c00019f00";

const CHILD: &str = r#"
module child (input wire logic [4*62-1:0] p_i, output logic [3:0][61:0] loc_o);
  logic [3:0][61:0] loc;
  for (genvar i = 0; i < 4; i++) begin : g
    assign loc[i] = p_i[i*62 +: 62];
  end
  assign loc_o = loc;
endmodule
"#;

const STIM: &str = r#"
  initial begin
    v = 'x; #1; v[1][2] = 62'h7c00019f00; v[0][2] = 62'h1111111111; #1;
    $display("R %h %h", l0[2], l1[2]); $finish;
  end
endmodule
"#;

fn run(src: &str) -> String {
    out_of(&simulate(src, 100).expect("sim"))
}

#[test]
fn flat_port_on_multidim_element_genvar_partsel() {
    let src = format!(
        "{CHILD}\nmodule top;\n  logic [1:0][3:0][61:0] v;\n  logic [3:0][61:0] l0, l1;\n  child u0 (.p_i(v[0]), .loc_o(l0));\n  child u1 (.p_i(v[1]), .loc_o(l1));\n{STIM}"
    );
    let out = run(&src);
    assert!(out.contains(EXPECT), "element-internal offset kept:\n{out}");
}

#[test]
fn flat_port_on_multidim_element_explicit_assigns() {
    let child = r#"
module child (input wire logic [4*62-1:0] p_i, output logic [3:0][61:0] loc_o);
  logic [3:0][61:0] loc;
  assign loc[0] = p_i[0*62 +: 62];
  assign loc[1] = p_i[1*62 +: 62];
  assign loc[2] = p_i[2*62 +: 62];
  assign loc[3] = p_i[3*62 +: 62];
  assign loc_o = loc;
endmodule
"#;
    let src = format!(
        "{child}\nmodule top;\n  logic [1:0][3:0][61:0] v;\n  logic [3:0][61:0] l0, l1;\n  child u0 (.p_i(v[0]), .loc_o(l0));\n  child u1 (.p_i(v[1]), .loc_o(l1));\n{STIM}"
    );
    let out = run(&src);
    assert!(out.contains(EXPECT), "explicit assigns keep offsets:\n{out}");
}

#[test]
fn flat_port_on_multidim_element_downward_partsel() {
    let child = r#"
module child (input wire logic [4*62-1:0] p_i, output logic [3:0][61:0] loc_o);
  logic [3:0][61:0] loc;
  for (genvar i = 0; i < 4; i++) begin : g
    assign loc[i] = p_i[(i+1)*62-1 -: 62];
  end
  assign loc_o = loc;
endmodule
"#;
    let src = format!(
        "{child}\nmodule top;\n  logic [1:0][3:0][61:0] v;\n  logic [3:0][61:0] l0, l1;\n  child u0 (.p_i(v[0]), .loc_o(l0));\n  child u1 (.p_i(v[1]), .loc_o(l1));\n{STIM}"
    );
    let out = run(&src);
    assert!(out.contains(EXPECT), "-: select keeps offsets:\n{out}");
}

#[test]
fn flat_port_on_multidim_element_dynamic_partsel() {
    // A run-time base index: the child reads a window chosen at run time.
    let child = r#"
module child (input wire logic [4*62-1:0] p_i, input logic [1:0] sel, output logic [61:0] w_o);
  assign w_o = p_i[sel*62 +: 62];
endmodule
"#;
    let src = format!(
        "{child}\nmodule top;\n  logic [1:0][3:0][61:0] v;\n  logic [1:0] sel; logic [61:0] w0, w1;\n  child u0 (.p_i(v[0]), .sel(sel), .w_o(w0));\n  child u1 (.p_i(v[1]), .sel(sel), .w_o(w1));\n  initial begin\n    v = 'x; sel = 2; #1; v[1][2] = 62'h7c00019f00; v[0][2] = 62'h1111111111; #1;\n    $display(\"R %h %h\", w0, w1); $finish;\n  end\nendmodule\n"
    );
    let out = run(&src);
    assert!(out.contains(EXPECT), "dynamic base keeps offsets:\n{out}");
}

#[test]
fn onedim_packed_element_port_stays_correct() {
    // Control: a ONE-dimensional packed parent was already correct; the
    // shape guard must not regress it.
    let src = format!(
        "{CHILD}\nmodule top;\n  logic [1:0][247:0] v;\n  logic [3:0][61:0] l0, l1;\n  child u0 (.p_i(v[0]), .loc_o(l0));\n  child u1 (.p_i(v[1]), .loc_o(l1));\n  initial begin\n    v = 'x; #1; v[1][185:124] = 62'h7c00019f00; v[0][185:124] = 62'h1111111111; #1;\n    $display(\"R %h %h\", l0[2], l1[2]); $finish;\n  end\nendmodule\n"
    );
    let out = run(&src);
    assert!(out.contains(EXPECT), "one-dim parent unchanged:\n{out}");
}

#[test]
fn matching_multidim_formal_still_substitutes() {
    // Control: formal and actual with the SAME packed shape keep working
    // (element selects inside the child).
    let child = r#"
module child (input wire logic [3:0][61:0] p_i, output logic [3:0][61:0] loc_o);
  logic [3:0][61:0] loc;
  for (genvar i = 0; i < 4; i++) begin : g
    assign loc[i] = p_i[i];
  end
  assign loc_o = loc;
endmodule
"#;
    let src = format!(
        "{child}\nmodule top;\n  logic [1:0][3:0][61:0] v;\n  logic [3:0][61:0] l0, l1;\n  child u0 (.p_i(v[0]), .loc_o(l0));\n  child u1 (.p_i(v[1]), .loc_o(l1));\n{STIM}"
    );
    let out = run(&src);
    assert!(out.contains(EXPECT), "same-shape port unchanged:\n{out}");
}

#[test]
fn dynamic_actual_element_index_keeps_formal_shape() {
    // The port actual itself indexes the multi-dimensional parent with a
    // RUN-TIME index: the remaining shape is independent of the index value.
    let src = format!(
        "{CHILD}\nmodule top;\n  logic [1:0][3:0][61:0] v;\n  logic [3:0][61:0] l0, l1;\n  logic sel;\n  child u0 (.p_i(v[0]), .loc_o(l0));\n  child u1 (.p_i(v[sel]), .loc_o(l1));\n  initial begin\n    v = 'x; sel = 1; #1; v[1][2] = 62'h7c00019f00; v[0][2] = 62'h1111111111; #1;\n    $display(\"R %h %h\", l0[2], l1[2]); $finish;\n  end\nendmodule\n"
    );
    let out = run(&src);
    assert!(out.contains(EXPECT), "dynamic actual index keeps offsets:\n{out}");
}

#[test]
fn two_level_port_chain_keeps_shape() {
    // The formal of an intermediate module relays the connection: both
    // levels must keep the declared flat shape.
    let child = r#"
module leaf (input wire logic [247:0] p_i, output logic [3:0][61:0] loc_o);
  logic [3:0][61:0] loc;
  for (genvar i = 0; i < 4; i++) begin : g
    assign loc[i] = p_i[i*62 +: 62];
  end
  assign loc_o = loc;
endmodule
module mid (input wire logic [247:0] m_i, output logic [3:0][61:0] m_o);
  leaf u (.p_i(m_i), .loc_o(m_o));
endmodule
"#;
    let src = format!(
        "{child}\nmodule top;\n  logic [1:0][3:0][61:0] v;\n  logic [1:0][3:0][61:0] l;\n  mid u0 (.m_i(v[0]), .m_o(l[0]));\n  mid u1 (.m_i(v[1]), .m_o(l[1]));\n  initial begin\n    v = 'x; #1; v[1][2] = 62'h7c00019f00; v[0][2] = 62'h1111111111; #1;\n    $display(\"R %h %h\", l[0][2], l[1][2]); $finish;\n  end\nendmodule\n"
    );
    let out = run(&src);
    assert!(out.contains(EXPECT), "two-level chain keeps offsets:\n{out}");
}

#[test]
fn struct_array_relay_to_flat_port_keeps_shape() {
    // A packed struct-array local relays cast element writes into a flat
    // formal (the noram -> srb shape).
    let child = r#"
typedef struct packed { logic [61:0] f; } payld_t;
module leaf (input wire logic [247:0] p_i, output logic [3:0][61:0] loc_o);
  logic [3:0][61:0] loc;
  for (genvar i = 0; i < 4; i++) begin : g
    assign loc[i] = p_i[i*62 +: 62];
  end
  assign loc_o = loc;
endmodule
module mid (input wire logic [247:0] m_i, output logic [3:0][61:0] m_o);
  payld_t [3:0] local_arr;
  for (genvar i = 0; i < 4; i++) begin : g_cast
    assign local_arr[i] = payld_t'(m_i[i*62 +: 62]);
  end
  leaf u (.p_i(local_arr), .loc_o(m_o));
endmodule
"#;
    let src = format!(
        "{child}\nmodule top;\n  logic [1:0][3:0][61:0] v;\n  logic [1:0][3:0][61:0] l;\n  mid u0 (.m_i(v[0]), .m_o(l[0]));\n  mid u1 (.m_i(v[1]), .m_o(l[1]));\n  initial begin\n    v = 'x; #1; v[1][2] = 62'h7c00019f00; v[0][2] = 62'h1111111111; #1;\n    $display(\"R %h %h\", l[0][2], l[1][2]); $finish;\n  end\nendmodule\n"
    );
    let out = run(&src);
    assert!(out.contains(EXPECT), "struct relay keeps offsets:\n{out}");
}
