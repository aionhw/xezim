//! IEEE 1800-2023 §9.2.2.2, §7.4: an `always_comb` that reads a struct and
//! members of it (`info == '0`, `info.a`), or an unpacked array whole and an
//! element of it, depends on the struct or the array's cells, and not on the
//! top-level instance its flattened name starts with.
//!
//! The dependency builder asked whether a read had resolved by whether its
//! list of signal ids grew. A member read whose base the block had listed
//! already did not grow it, nor a whole array read after an element read,
//! nor one of an array that adds a range of cells or a packed-arena segment
//! rather than ids. Such a read went on to the fallbacks for a name that
//! resolved nowhere: one resolved the whole dotted name as a single segment
//! and came back with its first segment, the width-1 slot of the instance
//! (`dut` of `dut.s0.a`). Whether a block got it hung on the order of its
//! reads. A settle that defers a process write re-dirties the reads of the
//! entries it skips, so the slot then woke every such block of the instance
//! at once.
//!
//! The member fallback took such a read of a struct input port down to the
//! whole port, and the whole struct then brought in every member of it: a
//! block reading one element of a struct port depended on all the others.

use std::path::PathBuf;
use std::process::Command;

fn run(name: &str, src: &str, env: &[(&str, &str)]) -> String {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("struct_member_read_deps");
    std::fs::create_dir_all(&dir).unwrap();
    let sv = dir.join(format!("{name}.sv"));
    std::fs::write(&sv, src).unwrap();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_xezim"));
    for (k, v) in env {
        cmd.env(k, v);
    }
    let output = cmd
        .args([
            "--simulate",
            "-s",
            "top",
            "--no-cache",
            sv.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    let mut text = String::from_utf8_lossy(&output.stdout).to_string();
    text.push_str(&String::from_utf8_lossy(&output.stderr));
    assert!(output.status.success(), "run failed:\n{text}");
    text
}

/// Eight instances of a block that reads its struct port whole and by
/// member, inside the top-level instance `dut`, plus one that reads only
/// members and one whose struct is driven through a continuous assignment.
fn design() -> String {
    let n = 8;
    let decl: Vec<String> = (0..n).map(|i| format!("s{i}")).collect();
    let outs: Vec<String> = (0..n).map(|i| format!("o{i}")).collect();
    let init: String = (0..n)
        .map(|i| format!("s{i} = 8'h{:02x}; ", (0x12 * i) & 0xff))
        .collect();
    let leaves: String = (0..n)
        .map(|i| format!("  leaf u{i} (.info(s{i}), .sel(o{i}));\n"))
        .collect();
    format!(
        r#"
typedef struct packed {{ logic [3:0] a; logic [3:0] b; }} info_t;
module leaf (input info_t info, output logic [3:0] sel);
  always_comb begin
    sel = info.a ^ info.b;
    if (info == '0) sel = 4'hf;
  end
endmodule
module members_only (input info_t info, output logic [3:0] sel);
  always_comb sel = info.a + info.b;
endmodule
module mid;
  info_t {decl};
  info_t driven;
  logic [3:0] {outs}, om, od;
  int acc;
  assign driven = {{s0.b, s0.a}};
{leaves}  members_only um (.info(s1), .sel(om));
  leaf ud (.info(driven), .sel(od));
  initial begin
    {init}
    for (int k = 0; k < 40; k++) begin
      #1 s0 = 8'(k * 7);
      if (k % 5 == 0) s1 = 8'(k * 3);
      #0 acc += o0 + om + od;
    end
  end
endmodule
module top;
  mid dut ();
  initial #42 $display("T|%0d %h %h %h %h %h", dut.acc, dut.o0, dut.o1, dut.o7, dut.om, dut.od);
endmodule
"#,
        decl = decl.join(", "),
        outs = outs.join(", "),
    )
}

#[test]
fn member_reads_do_not_depend_on_the_instance_slot() {
    let o = run(
        "member_read_deps",
        &design(),
        &[("XEZIM_DUMP_COMB_SENS", "1")],
    );
    let sens: Vec<&str> = o.lines().filter(|l| l.starts_with("[COMB-SENS]")).collect();
    assert_eq!(sens.len(), 10, "{o}");
    for line in &sens {
        let rids = &line[line.find("rids=").expect("rids")..];
        assert!(
            !rids.contains("\"dut\""),
            "a block depends on the instance slot:\n{line}"
        );
        assert!(
            rids.contains("\"dut.s") || rids.contains("\"dut.driven\""),
            "{line}"
        );
    }
}

#[test]
fn blocks_reading_members_follow_their_struct() {
    let o = run("member_read_values", &design(), &[]);
    let t: Vec<&str> = o
        .lines()
        .filter_map(|l| l.find("T|").map(|i| &l[i..]))
        .collect();
    assert_eq!(t, ["T|1121 0 f 9 f 0"], "{o}");
}

/// Whole unpacked-array reads inside the top-level instance `dut`: after an
/// element read of the same array (in the block's own scope and through an
/// array port), and of an array large enough to be read as a range of cells.
const ARRAYS: &str = r#"
module child(input logic [7:0] m [8], output logic [7:0] o);
  always_comb begin
    o = m[0];
    if (m == '{default: 8'h00}) o = 8'hff;
  end
endmodule
module mid;
  logic [7:0] mem [8];
  logic [7:0] mem2 [8];
  logic [7:0] big [300];
  logic [7:0] o, o2, o4;
  int acc;
  child c0 (.m(mem), .o(o));
  always_comb o2 = (mem == mem2) ? mem[1] : mem2[2];
  always_comb begin
    o4 = 0;
    foreach (big[i]) o4 = o4 + big[i];
  end
  initial begin
    foreach (mem[i]) begin mem[i] = 8'(i); mem2[i] = 8'(i); end
    foreach (big[i]) big[i] = 8'(i);
    for (int k = 0; k < 20; k++) begin
      #1 mem[k % 8] = 8'(k * 5);
      big[k * 7 % 300] = 8'(k);
      #0 acc += o + o2 + o4;
    end
  end
endmodule
module top;
  mid dut ();
  initial #30 $display("T|%0d %h %h %h", dut.acc, dut.o, dut.o2, dut.o4);
endmodule
"#;

fn sens_lines(o: &str) -> Vec<&str> {
    o.lines().filter(|l| l.starts_with("[COMB-SENS]")).collect()
}

fn rids(line: &str) -> &str {
    &line[line.find("rids=").expect("rids")..]
}

#[test]
fn whole_array_reads_do_not_depend_on_the_instance_slot() {
    let o = run("array_read_deps", ARRAYS, &[("XEZIM_DUMP_COMB_SENS", "1")]);
    let sens = sens_lines(&o);
    assert_eq!(sens.len(), 3, "{o}");
    for line in &sens {
        assert!(
            !rids(line).contains("\"dut\""),
            "a block depends on the instance slot:\n{line}"
        );
    }
    let t: Vec<&str> = o
        .lines()
        .filter_map(|l| l.find("T|").map(|i| &l[i..]))
        .collect();
    assert_eq!(t, ["T|2915 50 02 be"], "{o}");
}

/// The arrays in the packed arena: a whole read adds a segment and no id.
/// (An element read of an arena array names no cell id; such a block runs
/// at every settle.)
#[test]
fn whole_packed_arena_reads_do_not_depend_on_the_instance_slot() {
    let o = run(
        "arena_read_deps",
        ARRAYS,
        &[
            ("XEZIM_DUMP_COMB_SENS", "1"),
            ("XEZIM_PACKED_MEM_MIN_CELLS", "4"),
        ],
    );
    let whole_only: Vec<&str> = sens_lines(&o)
        .into_iter()
        .filter(|l| l.contains("sens_reads={\"dut.big\"}"))
        .collect();
    assert_eq!(whole_only.len(), 1, "{o}");
    assert!(
        !rids(whole_only[0]).contains("\"dut\""),
        "{}",
        whole_only[0]
    );
    let t: Vec<&str> = o
        .lines()
        .filter_map(|l| l.find("T|").map(|i| &l[i..]))
        .collect();
    assert_eq!(t, ["T|2915 50 02 be"], "{o}");
}

/// A register block reading one element of an array inside a struct input
/// port (`hw_in.R[i0].f.next`) in each of four generate blocks.
const PORT_REGS: &str = r#"
package rp;
  typedef struct { logic next; } fld_t;
  typedef struct { fld_t f; } reg_t;
  typedef struct { logic wr_ack; logic rd_ack; } ack_t;
  typedef struct { ack_t A; reg_t C; reg_t R[4]; } in_t;
endpackage
module regs (input logic clk, input rp::in_t hw_in, input logic sel,
             output logic [3:0] q, output logic [1:0] ack);
  struct { struct { struct { logic value; } f; } R[4]; } st;
  struct { struct { struct { logic next; logic load; } f; } R[4]; } cmb;
  struct { logic R[4]; } strb;
  initial for (int i = 0; i < 4; i++) st.R[i].f.value = 0;
  always_comb for (int i = 0; i < 4; i++) strb.R[i] = sel && (i == 2);
  for (genvar i0 = 0; i0 < 4; i0++) begin
    always_comb begin
      automatic logic next_c;
      automatic logic load_c;
      next_c = st.R[i0].f.value;
      load_c = '0;
      if (strb.R[i0] && sel) begin
        next_c = 1'b1;
        load_c = '1;
      end else begin
        next_c = hw_in.R[i0].f.next;
        load_c = '1;
      end
      cmb.R[i0].f.next = next_c;
      cmb.R[i0].f.load = load_c;
    end
    always_ff @(posedge clk) if (cmb.R[i0].f.load) st.R[i0].f.value <= cmb.R[i0].f.next;
    assign q[i0] = st.R[i0].f.value;
  end
  always_comb begin
    ack = 0;
    ack[0] = hw_in.A.wr_ack;
    ack[1] = hw_in.A.rd_ack | hw_in.C.f.next;
  end
endmodule
"#;

/// The port driven member by member in the parent.
const PORT_WRAP: &str = r#"
module wrap (input logic clk, input logic [3:0] m, input logic sel, input logic w,
             output logic [3:0] q, output logic [1:0] ack);
  rp::in_t hw_in;
  regs u_regs (.clk(clk), .hw_in(hw_in), .sel(sel), .q(q), .ack(ack));
  for (genvar i = 0; i < 4; i++) assign hw_in.R[i].f.next = m[i];
  assign hw_in.C.f.next = w & m[3];
  assign hw_in.A.wr_ack = w;
  assign hw_in.A.rd_ack = !w && m[0];
endmodule
module top;
  logic clk = 0;
  logic [3:0] m = 0;
  logic sel = 0, w = 0;
  logic [3:0] q;
  logic [1:0] ack;
  logic [31:0] sig = 0;
  wrap dut (.clk(clk), .m(m), .sel(sel), .w(w), .q(q), .ack(ack));
  always #5 clk = !clk;
  always @(negedge clk) sig = {sig[27:0], q} ^ {sig[29:0], ack} ^ (sig >> 7);
  initial begin
    for (int k = 0; k < 400; k++) begin
      @(negedge clk);
      #1 m = m * 5 + 3 + k[3:0];
      if (k % 7 == 3) sel = !sel;
      if (k % 5 == 1) w = !w;
    end
    $display("T|%h %b %b", sig, q, ack);
    $finish;
  end
endmodule
"#;

fn port_struct() -> String {
    format!("{PORT_REGS}{PORT_WRAP}")
}

#[test]
fn element_reads_of_a_struct_port_depend_on_that_element_only() {
    let o = run(
        "port_struct_read_deps",
        &port_struct(),
        &[("XEZIM_DUMP_COMB_SENS", "1")],
    );
    let blocks: Vec<&str> = sens_lines(&o)
        .into_iter()
        .filter(|l| l.contains("scope='dut.u_regs.genblk1["))
        .collect();
    assert_eq!(blocks.len(), 4, "{o}");
    for line in &blocks {
        let i = line["[COMB-SENS] scope='dut.u_regs.genblk1[".len()..]
            .chars()
            .next()
            .unwrap();
        let r = rids(line);
        assert!(
            r.contains(&format!("\"dut.u_regs.hw_in.R[{i}].f.next\"")),
            "{line}"
        );
        assert!(!r.contains("\"dut\""), "the instance slot:\n{line}");
        assert!(
            !r.contains("\"dut.u_regs.hw_in\""),
            "the whole struct port:\n{line}"
        );
        assert!(!r.contains("hw_in.A."), "another member:\n{line}");
        for j in (0..4).filter(|&j| j.to_string() != i.to_string()) {
            assert!(
                !r.contains(&format!("hw_in.R[{j}]")),
                "another element:\n{line}"
            );
        }
    }
}

#[test]
fn blocks_reading_a_struct_port_element_follow_it() {
    let o = run("port_struct_read_values", &port_struct(), &[]);
    let t: Vec<&str> = o
        .lines()
        .filter_map(|l| l.find("T|").map(|i| &l[i..]))
        .collect();
    assert_eq!(t, ["T|422af092 1110 00"], "{o}");
}

/// The same register block under three parents: one driving the port member
/// by member, one assigning a whole struct to it, and one writing its struct
/// procedurally one member at a time. A member of what drives each of the
/// first two is forced for a while and released. The blocks list neither the
/// whole port nor its other members, so each of these writes has to reach
/// them through the member they read.
const PORT_WRITES: &str = r#"
module wrap_whole (input logic clk, input logic [3:0] m, input logic sel, input logic w,
                   output logic [3:0] q, output logic [1:0] ack);
  rp::in_t src, hw_in;
  regs u_regs (.clk(clk), .hw_in(hw_in), .sel(sel), .q(q), .ack(ack));
  always_comb begin
    for (int i = 0; i < 4; i++) src.R[i].f.next = m[i];
    src.C.f.next = w & m[3];
    src.A.wr_ack = w;
    src.A.rd_ack = !w && m[0];
  end
  assign hw_in = src;
endmodule
module wrap_proc (input logic clk, input logic [3:0] m, input logic sel, input logic w,
                  output logic [3:0] q, output logic [1:0] ack);
  rp::in_t hw_in;
  int k = 0;
  regs u_regs (.clk(clk), .hw_in(hw_in), .sel(sel), .q(q), .ack(ack));
  initial begin
    hw_in.A.wr_ack = 0;
    hw_in.A.rd_ack = 0;
    hw_in.C.f.next = 0;
    for (int i = 0; i < 4; i++) hw_in.R[i].f.next = 0;
  end
  always @(posedge clk) begin
    #2 hw_in.R[k % 4].f.next = m[k % 4];
    if (k % 3 == 0) hw_in.A.wr_ack = w;
    k++;
  end
endmodule
module top;
  logic clk = 0;
  logic [3:0] m = 0;
  logic sel = 0, w = 0;
  logic [3:0] q0, q1, q2;
  logic [1:0] a0, a1, a2;
  logic [31:0] s0 = 0, s1 = 0, s2 = 0;
  wrap dut (.clk(clk), .m(m), .sel(sel), .w(w), .q(q0), .ack(a0));
  wrap_whole dw (.clk(clk), .m(m), .sel(sel), .w(w), .q(q1), .ack(a1));
  wrap_proc dp (.clk(clk), .m(m), .sel(sel), .w(w), .q(q2), .ack(a2));
  always #5 clk = !clk;
  always @(negedge clk) begin
    s0 = {s0[27:0], q0} ^ {s0[29:0], a0} ^ (s0 >> 7);
    s1 = {s1[27:0], q1} ^ {s1[29:0], a1} ^ (s1 >> 7);
    s2 = {s2[27:0], q2} ^ {s2[29:0], a2} ^ (s2 >> 7);
  end
  initial begin
    for (int k = 0; k < 400; k++) begin
      @(negedge clk);
      #1 m = m * 5 + 3 + k[3:0];
      if (k % 7 == 3) sel = !sel;
      if (k % 5 == 1) w = !w;
      if (k == 100) force dut.hw_in.R[1].f.next = 1'b1;
      if (k == 160) release dut.hw_in.R[1].f.next;
      if (k == 200) force dw.src.R[3].f.next = 1'b0;
      if (k == 260) release dw.src.R[3].f.next;
    end
    $display("T|%h %h %h %b %b %b", s0, s1, s2, q0, q1, q2);
    $finish;
  end
endmodule
"#;

fn t_lines(o: &str) -> Vec<&str> {
    o.lines()
        .filter_map(|l| l.find("T|").map(|i| &l[i..]))
        .collect()
}

/// The values are the reference simulator's. Without the forces the first two
/// hashes are both 422af092, so each force shows.
#[test]
fn struct_port_readers_follow_whole_procedural_and_forced_writes() {
    let src = format!("{PORT_REGS}{PORT_WRAP}{PORT_WRITES}").replacen(
        "module top;",
        "module top_unused;",
        1,
    );
    let o = run("port_struct_writes", &src, &[]);
    assert_eq!(
        t_lines(&o),
        ["T|97dd7c3a effc1a89 08f8ebd0 1110 1110 0100"],
        "{o}"
    );
}

/// The same with the forces on the members of the ports themselves.
/// The reference simulator refuses a force on an input port (ASSIGNIN); the reader
/// sees what it sees when the member driving the port is forced.
#[test]
fn struct_port_readers_follow_a_force_on_a_port_member() {
    let src = format!("{PORT_REGS}{PORT_WRAP}{PORT_WRITES}")
        .replacen("module top;", "module top_unused;", 1)
        .replace("dut.hw_in.R[1]", "dut.u_regs.hw_in.R[1]")
        .replace("dw.src.R[3]", "dw.u_regs.hw_in.R[3]");
    let o = run("port_struct_port_force", &src, &[]);
    assert_eq!(
        t_lines(&o),
        ["T|97dd7c3a effc1a89 08f8ebd0 1110 1110 0100"],
        "{o}"
    );
}

/// Static properties of a class declared in the instance, and in a named
/// generate block of it: a read's only prefix in the signal table is the
/// instance's or the block's placeholder. A match on that alone left the
/// block with the placeholder for a dependency and without the property's.
/// The values are the reference simulator's.
const CLASS_STATICS: &str = r#"
module mid;
  class C; static int a, b; endclass
  int o1, o2, k;
  always_comb o1 = C::a + C::b;
  always_comb o2 = k + C::a + 2 * C::b;
  if (1) begin : g
    class E; static int a, b; endclass
    int o4;
    always_comb o4 = E::a + E::b;
    initial begin
      #5 E::a = 3; #1 $display("T|g %0d", o4);
      E::b = 4; #1 $display("T|h %0d", o4);
    end
  end
  initial begin
    #1 C::a = 5; #1 $display("T|a %0d %0d", o1, o2);
    C::b = 7; #1 $display("T|b %0d %0d", o1, o2);
  end
endmodule
module top;
  mid dut ();
endmodule
"#;

#[test]
fn class_static_properties_wake_their_readers() {
    let o = run("class_statics", CLASS_STATICS, &[]);
    assert_eq!(
        t_lines(&o),
        ["T|a 5 5", "T|b 12 19", "T|g 3", "T|h 7"],
        "{o}"
    );
}

#[test]
fn class_static_property_reads_do_not_depend_on_the_placeholder() {
    let o = run(
        "class_statics_deps",
        CLASS_STATICS,
        &[("XEZIM_DUMP_COMB_SENS", "1")],
    );
    let sens = sens_lines(&o);
    assert_eq!(sens.len(), 3, "{o}");
    for line in &sens {
        let r = rids(line);
        assert!(!r.contains("\"dut\""), "the instance placeholder:\n{line}");
        assert!(!r.contains("\"dut.g\""), "the block placeholder:\n{line}");
        assert!(r.contains("__xz_static"), "no static property:\n{line}");
    }
}

/// Compilation-unit variables that share their names with an instance, an
/// instance array and an interface instance of the top module, read in
/// another module (one block also reads a struct port whole and by member),
/// and a top-module variable named like the module. Elaboration makes no
/// placeholder for a name that already has a signal: the variable keeps
/// it, and its readers depend on it (§3.12.1, §23.6). The values are
/// The reference simulator's.
const CLASH: &str = r#"
logic uu, gg, ar, i0;
typedef struct packed { logic [3:0] a; logic [3:0] b; } info_t;
interface ifc; logic d; endinterface
module em; logic q; endmodule
module sub(input info_t info, output logic a, b, f, g, h, s);
  always_comb a = uu;
  always_comb b = $unit::uu;
  always_comb f = uu & gg;
  always_comb g = ar;
  always_comb h = i0;
  always_comb begin
    s = info.a[0] ^ uu;
    if (info == '0) s = ~uu;
  end
endmodule
module mid;
  info_t info;
  logic a, b, f, g, h, s;
  sub s0 (.*);
endmodule
module top;
  logic top, yt;
  always_comb yt = ~top;
  mid dut ();
  em uu ();
  em ar [2] ();
  ifc i0 ();
  task show(string t);
    #1 $display("T|%s %b%b%b%b%b%b%b", t, dut.a, dut.b, dut.f, dut.g, dut.h, dut.s, yt);
  endtask
  initial begin
    $unit::uu = 0; $unit::gg = 0; $unit::ar = 0; $unit::i0 = 0; top = 0; dut.info = '0;
    show("a");
    $unit::uu = 1; show("b");
    $unit::gg = 1; show("c");
    $unit::ar = 1; show("d");
    $unit::i0 = 1; show("e");
    dut.info = 8'h10; show("f");
    top = 1; show("g");
    $unit::uu = 0; show("h");
  end
endmodule
"#;

#[test]
fn unit_variables_named_like_instances_wake_their_readers() {
    for env in [
        &[][..],
        &[("XEZIM_COMPILE_METHODS", "0")][..],
        &[("XEZIM_TWO_STATE", "0")][..],
    ] {
        let o = run("unit_clash", CLASH, env);
        assert_eq!(
            t_lines(&o),
            [
                "T|a 0000011",
                "T|b 1100001",
                "T|c 1110001",
                "T|d 1111001",
                "T|e 1111101",
                "T|f 1111101",
                "T|g 1111100",
                "T|h 0001110",
            ],
            "{env:?}\n{o}"
        );
    }
}

#[test]
fn unit_variables_named_like_instances_are_not_placeholders() {
    let o = run("unit_clash_deps", CLASH, &[("XEZIM_DUMP_COMB_SENS", "1")]);
    let sens = sens_lines(&o);
    assert_eq!(sens.len(), 7, "{o}");
    for (writes, deps) in [
        ("yt", &["top"][..]),
        ("dut.s0.a", &["uu"][..]),
        ("dut.s0.b", &["uu"][..]),
        ("dut.s0.f", &["uu", "gg"][..]),
        ("dut.s0.g", &["ar"][..]),
        ("dut.s0.h", &["i0"][..]),
        ("dut.s0.s", &["uu", "dut.info"][..]),
    ] {
        let key = format!("writes={{\"{writes}\"}}");
        let line = sens.iter().find(|l| l.contains(&key)).expect(&key);
        let r = rids(line);
        assert!(!r.contains("\"dut\""), "the instance placeholder:\n{line}");
        for d in deps {
            assert!(r.contains(&format!("\"{d}\"")), "no {d}:\n{line}");
        }
    }
}

/// A static property of a class declared in an instance that shares its
/// name with a vector compilation-unit variable (`dut`), which the block
/// also reads, and `$unit::x` reads in the top module of compilation-unit
/// variables named like an interface instance (`m`), like an instance
/// (`uu`) and like nothing (`top_u`). A read past the variable (`dut.C.a`)
/// names an item of the instance, as a vector has no members; `$unit::x`
/// names the variable, which keeps the name `x` (§3.12.1, §8.9, §23.6).
/// The values are the reference simulator's.
const UNIT_SCOPES: &str = r#"
logic [1:0] dut;
logic m, uu, top_u;
typedef struct packed { logic [3:0] a; logic [3:0] b; } info_t;
interface ifc; info_t st; endinterface
module em; logic q; endmodule
module leaf;
  class C; static int a, b; endclass
  int o;
  always_comb o = C::a + C::b + 32'(dut);
  initial begin #2 C::a = 5; #2 C::b = 7; end
endmodule
module top;
  logic t, y2, y3;
  leaf dut ();
  ifc m ();
  em uu ();
  if (1) begin : g
    logic [3:0] q;
    always_comb q = 4'($unit::m) + m.st.a;
  end
  always_comb y2 = $unit::uu ^ t;
  always_comb y3 = $unit::top_u;
  task show(string s);
    $display("T|%s %0d %h %b%b", s, dut.o, g.q, y2, y3);
  endtask
  initial begin
    $unit::dut = 0; $unit::m = 0; $unit::uu = 0; $unit::top_u = 0; t = 0; m.st = '0;
    #1 show("a");
    #2 show("b");
    #2 show("c");
    $unit::dut = 2; #1 show("d");
    $unit::m = 1; #1 show("e");
    m.st = 8'h30; #1 show("f");
    $unit::uu = 1; #1 show("g");
    t = 1; #1 show("h");
    $unit::top_u = 1; #1 show("i");
  end
endmodule
"#;

#[test]
fn reads_past_unit_variables_and_unit_reads_wake_their_readers() {
    for env in [
        &[][..],
        &[("XEZIM_COMPILE_METHODS", "0")][..],
        &[("XEZIM_TWO_STATE", "0")][..],
    ] {
        let o = run("unit_scopes", UNIT_SCOPES, env);
        assert_eq!(
            t_lines(&o),
            [
                "T|a 0 0 00",
                "T|b 5 0 00",
                "T|c 12 0 00",
                "T|d 14 0 00",
                "T|e 14 1 00",
                "T|f 14 4 00",
                "T|g 14 4 10",
                "T|h 14 4 00",
                "T|i 14 4 01",
            ],
            "{env:?}\n{o}"
        );
    }
}

#[test]
fn reads_past_unit_variables_and_unit_reads_depend_on_what_they_name() {
    for env in [
        &[][..],
        &[("XEZIM_COMPILE_METHODS", "0")][..],
        &[("XEZIM_TWO_STATE", "0")][..],
    ] {
        let env = [env, &[("XEZIM_DUMP_COMB_SENS", "1")]].concat();
        let o = run("unit_scopes_deps", UNIT_SCOPES, &env);
        let sens = sens_lines(&o);
        assert_eq!(sens.len(), 4, "{env:?}\n{o}");
        for (writes, deps) in [
            (
                "dut.o",
                &["__xz_static.dut.C::a", "__xz_static.dut.C::b", "dut"][..],
            ),
            ("g.q", &["m", "m.st"][..]),
            ("y2", &["uu", "t"][..]),
            ("y3", &["top_u"][..]),
        ] {
            let key = format!("writes={{\"{writes}\"}}");
            let line = sens.iter().find(|l| l.contains(&key)).expect(&key);
            let r = rids(line);
            for d in deps {
                assert!(r.contains(&format!("\"{d}\"")), "no {d}:\n{line}");
            }
        }
    }
}

/// Reads past variables that can have members: a packed union through a
/// chain of typedefs, a variable of a type parameter, an unpacked struct
/// and an array of them, an array of packed structs, an enum method, a
/// queue method, a virtual interface and a class handle. Each still
/// depends on its variable (§7.3, §6.20.3, §7.2, §7.4, §6.19.5, §7.10.2,
/// §25.9, §8.4). The values are the reference simulator's.
const MEMBER_HOLDERS: &str = r#"
typedef struct packed { logic [3:0] a; logic [3:0] b; } info_t;
typedef union packed { logic [7:0] w; info_t s; } un_t;
typedef un_t un2_t;
typedef struct { logic [3:0] a; logic [3:0] b; } up_t;
typedef enum logic [1:0] { A, B, C } e_t;
interface ifc; logic [3:0] d; endinterface
class H; int v; endclass
module top #(parameter type T = info_t);
  un2_t un;
  T tp;
  up_t us;
  up_t ua [2];
  info_t pa [2];
  e_t e;
  int q [$];
  ifc i ();
  virtual ifc vi;
  H h;
  logic [3:0] y1, y2, y3, y4, y5, y6, y7, y8;
  int y9;
  always_comb y1 = un.s.b;
  always_comb y2 = tp.a;
  always_comb y3 = us.b;
  always_comb y4 = ua[1].a;
  always_comb y5 = pa[1].b;
  always_comb y6 = 4'(e.next());
  always_comb y7 = 4'(q.size());
  always_comb y8 = vi.d;
  always_comb y9 = h.v;
  task show(string s);
    $display("T|%s %h%h%h%h%h%h%h", s, y1, y2, y3, y4, y5, y6, y7);
  endtask
  initial begin
    h = new; vi = i;
    un = '0; tp = '0; us = '{0, 0}; ua[0] = '{0, 0}; ua[1] = '{0, 0}; pa[0] = '0; pa[1] = '0; e = A; i.d = 0;
    #1 show("a");
    un.s.b = 4'h3; #1 show("b");
    tp.a = 4'h5; #1 show("c");
    us.b = 4'h7; #1 show("d");
    ua[1].a = 4'h9; #1 show("e");
    pa[1] = 8'h0b; #1 show("f");
    e = B; #1 show("g");
    q.push_back(1); q.push_back(2); #1 show("h");
  end
endmodule
"#;

#[test]
fn reads_past_member_holders_wake_their_readers() {
    for env in [
        &[][..],
        &[("XEZIM_COMPILE_METHODS", "0")][..],
        &[("XEZIM_TWO_STATE", "0")][..],
    ] {
        let o = run("member_holders", MEMBER_HOLDERS, env);
        assert_eq!(
            t_lines(&o),
            [
                "T|a 0000010",
                "T|b 3000010",
                "T|c 3500010",
                "T|d 3570010",
                "T|e 3579010",
                "T|f 3579b10",
                "T|g 3579b20",
                "T|h 3579b22",
            ],
            "{env:?}\n{o}"
        );
    }
}

#[test]
fn reads_past_member_holders_depend_on_them() {
    for env in [
        &[][..],
        &[("XEZIM_COMPILE_METHODS", "0")][..],
        &[("XEZIM_TWO_STATE", "0")][..],
    ] {
        let env = [env, &[("XEZIM_DUMP_COMB_SENS", "1")]].concat();
        let o = run("member_holders_deps", MEMBER_HOLDERS, &env);
        let sens = sens_lines(&o);
        assert_eq!(sens.len(), 9, "{env:?}\n{o}");
        for (writes, dep) in [
            ("y1", "un"),
            ("y2", "tp"),
            ("y3", "us.b"),
            ("y4", "ua[1].a"),
            ("y5", "pa[1]"),
            ("y6", "e"),
            ("y7", "q.size"),
            ("y8", "vi"),
            ("y9", "h"),
        ] {
            let key = format!("writes={{\"{writes}\"}}");
            let line = sens.iter().find(|l| l.contains(&key)).expect(&key);
            assert!(
                rids(line).contains(&format!("\"{dep}\"")),
                "no {dep}:\n{line}"
            );
        }
    }
}

/// Blocks of the top module that write a compilation-unit variable as `x`
/// and read it back as `$unit::x` (§3.12.1), each beside a twin that names a
/// variable of the same shape without the prefix: a whole write and read, a
/// member written twice and read, and a member written beside another one
/// read. A counter in each block counts its runs. A generate block and an
/// instance that declare their own `acc` read the compilation-unit one. The
/// values are the reference simulator's (whose settle does not converge with the
/// counters, so they are left out of its run).
const UNIT_SELF: &str = r#"
logic [7:0] acc, b0;
typedef struct packed { logic [3:0] op; logic [3:0] rs; } d_t;
d_t dec, ded, dm, dn;
module leaf(input logic [7:0] a, output logic [7:0] y);
  logic [7:0] acc;
  always_comb begin acc = a; y = $unit::acc ^ acc; end
endmodule
module top;
  logic [7:0] a [4]; logic [7:0] y1, y2, y7, y8; logic [3:0] x, y3, y4, y5, y6;
  if (1) begin : cnt int c0 = 0, c1 = 0, c2 = 0, c3 = 0, c4 = 0, c5 = 0; end
  always_comb begin acc = 0; for (int i = 0; i < 4; i++) acc = acc + a[i]; y1 = $unit::acc + 1; cnt.c0++; end
  always_comb begin b0 = 0; for (int i = 0; i < 4; i++) b0 = b0 ^ a[i]; y2 = b0 + 1; cnt.c1++; end
  always_comb begin dec.op = 0; dec.op = x; y3 = $unit::dec.op; cnt.c2++; end
  always_comb begin ded.op = 0; ded.op = x; y4 = ded.op; cnt.c3++; end
  always_comb begin dm.op = x; y5 = $unit::dm.rs; cnt.c4++; end
  always_comb begin dn.op = x; y6 = dn.rs; cnt.c5++; end
  leaf u (.a(a[0]), .y(y7));
  if (1) begin : g
    logic [7:0] acc;
    always_comb begin acc = a[1]; y8 = $unit::acc ^ acc; end
  end
  initial begin
    x = 0; dm.rs = 0; dn.rs = 0;
    for (int i = 0; i < 4; i++) a[i] = 8'(i + 1);
    for (int k = 0; k < 3; k++) begin
      #1 $display("T|%0d %h %h %h %h %h %h", k, y1, y2, y4, y6, y7, y8);
      $display("N|%0d %0d %0d %0d %0d %0d %0d", k, cnt.c0, cnt.c1, cnt.c2, cnt.c3, cnt.c4, cnt.c5);
      a[k] = a[k] + 8'h31; x = x + 3; dm.rs = 4'(k + 5); dn.rs = 4'(k + 5);
    end
    $finish;
  end
endmodule
"#;

#[test]
fn unit_reads_of_variables_a_block_writes_do_not_wake_it() {
    for env in [
        &[][..],
        &[("XEZIM_COMPILE_METHODS", "0")][..],
        &[("XEZIM_TWO_STATE", "0")][..],
    ] {
        let o = run("unit_self", UNIT_SELF, env);
        assert_eq!(
            t_lines(&o),
            [
                "T|0 0b 05 0 0 0b 08",
                "T|1 3c 38 3 5 09 39",
                "T|2 6d 07 6 6 5e 5f",
            ],
            "{env:?}\n{o}"
        );
        let runs: Vec<Vec<u32>> = o
            .lines()
            .filter_map(|l| l.find("N|").map(|i| &l[i + 2..]))
            .map(|l| l.split(' ').skip(1).map(|n| n.parse().unwrap()).collect())
            .collect();
        assert_eq!(runs.len(), 3, "{env:?}\n{o}");
        for r in &runs {
            // Each block runs as often as its twin without the prefix.
            assert_eq!((r[0], r[2], r[4]), (r[1], r[3], r[5]), "{env:?}\n{o}");
        }
    }
}

fn writes_of<'a>(sens: &[&'a str], name: &str) -> &'a str {
    let key = format!("\"{name}\"");
    sens.iter()
        .copied()
        .find(|l| {
            let lo = l.find(" writes=").expect("writes");
            let hi = l.find(" sens_reads=").expect("sens_reads");
            l[lo..hi].contains(&key)
        })
        .expect(name)
}

#[test]
fn unit_reads_of_variables_a_block_writes_are_not_dependencies() {
    for env in [
        &[][..],
        &[("XEZIM_COMPILE_METHODS", "0")][..],
        &[("XEZIM_TWO_STATE", "0")][..],
    ] {
        let env = [env, &[("XEZIM_DUMP_COMB_SENS", "1")]].concat();
        let o = run("unit_self_deps", UNIT_SELF, &env);
        let sens = sens_lines(&o);
        for (writes, deps, not) in [
            ("y1", &["a[0]", "a[3]"][..], &["acc"][..]),
            ("y3", &["x"][..], &["dec"][..]),
            // A member the block does not write is read through the struct.
            ("y5", &["x", "dm"][..], &[][..]),
            // The scope's own `acc` is another variable.
            ("y8", &["a[1]", "acc"][..], &[][..]),
            ("u.y", &["a[0]", "acc"][..], &[][..]),
        ] {
            let line = writes_of(&sens, writes);
            let r = rids(line);
            for d in deps {
                assert!(r.contains(&format!("\"{d}\"")), "{env:?} no {d}:\n{line}");
            }
            for d in not {
                assert!(!r.contains(&format!("\"{d}\"")), "{env:?} {d}:\n{line}");
            }
        }
    }
}
