//! IEEE 1800-2023 §10.6.2: `force` / `release` of a bit- or part-select of
//! a variable, a member of a packed struct variable, or a bit of an unpacked
//! array element. The forced bits hold against every store; the other bits
//! take stores as usual; a release leaves the variable's value until its
//! next store. §10.6.2 says such a target "shall not be a bit-select or a
//! part-select of a variable"; xezim, like Icarus and Verilator,
//! accepts it, and these tests pin that extension to their values. Such a
//! force used to be held only against the next store, or not at all.
use xezim::simulate;

fn t_lines(sim: &xezim::compiler::Simulator) -> Vec<String> {
    sim.output
        .iter()
        .map(|o| o.message.trim_end().to_string())
        .filter(|l| l.starts_with("T|"))
        .collect()
}

fn check(src: &str, expected: &[&str]) {
    let sim = simulate(src, 1_000_000).expect("sim");
    assert_eq!(t_lines(&sim), expected);
}

/// `check`, failing instead of hanging when the simulation does not end
/// within a minute.
fn check_ends(src: &'static str, expected: &[&str]) {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let lines = t_lines(&simulate(src, 1_000_000).expect("sim"));
        let _ = tx.send(lines);
    });
    let lines = rx
        .recv_timeout(std::time::Duration::from_secs(60))
        .expect("the simulation ends");
    assert_eq!(lines, expected);
}

/// Members of a packed struct variable, nested members, a bit and a part of a
/// member, a member reached by a hierarchical name, a member of a struct net,
/// two members forced and released separately, 2-state members, parts of
/// vectors and a force with no other store. Icarus and Verilator agree.
#[test]
fn force_struct_member_shapes_hold_and_release() {
    const SRC: &str = r#"
typedef struct packed { logic [1:0] x, y; } p_t;
typedef struct packed { logic a; struct packed { logic [1:0] b; logic c; } n; } nest_t;
typedef struct packed { logic [7:4] hi; logic [3:0] lo; } r_t;
typedef struct packed { bit [1:0] x; logic [1:0] y; } t2_t;
typedef struct packed { bit [1:0] x, y; } b2_t;
module sub(input logic clk, input logic [3:0] d);
  p_t st = 0;
  always @(posedge clk) st <= d;
endmodule
module top;
  logic clk = 0; logic [3:0] d = 0; logic [7:0] d8 = 0; logic [1:0] fx = 2'b01;
  p_t st = 0, bm = 0, tm = 0, fe = 0, bs = 0, s3 = 0, iw = 0;
  nest_t nv = 0; r_t pm = 0; t2_t ts = 0; b2_t tb = 0;
  logic [3:0] v = 0, w2 = 0;
  wire p_t sn;
  assign sn = d;
  sub u(clk, d);
  always @(posedge clk) st <= d;
  always @(posedge clk) nv <= d;
  always @(posedge clk) bm <= d;
  always @(posedge clk) pm <= d8;
  always @(posedge clk) tm <= d;
  always @(posedge clk) fe <= d;
  always @(posedge clk) bs = d;
  always @(posedge clk) s3.x <= d[3:2];
  always @(posedge clk) ts <= d;
  always @(posedge clk) tb <= d;
  always @(posedge clk) v <= d;
  always @(posedge clk) w2 <= d;
  task tick; #1 clk = 1; #1 clk = 0; endtask
  task show(string s);
    $display("T|%s st=%b nv=%b bm=%b pm=%h u.st=%b sn=%b tm=%b fe=%b bs=%b s3=%b ts=%b tb=%b v=%b w2=%b iw=%b",
             s, st, nv, bm, pm, u.st, sn, tm, fe, bs, s3, ts, tb, v, w2, iw);
  endtask
  initial begin
    tick;
    force st.x = 2'b10; force nv.n.b = 2'b01; force bm.x[1] = 1'b1; force pm.hi[6:5] = 2'b11;
    force u.st.y = 2'b11; force sn.x = 2'b01; force tm.x = 2'b11; force tm.y = 2'b00;
    force fe.x = 2'b01; force bs.y = 2'b10; force s3.x = 2'b10; force ts.x = 2'b11; force tb.y = 2'b10;
    force v[3:2] = 2'b10; force w2[1] = 1'b1; force iw.y = 2'b01;
    #0 show("forced");
    tick; show("held0");
    d = 4'h5; d8 = 8'h5a; tick; show("held5");
    fx = 2'b10; #0 show("fxchg");
    iw = 4'hf; #0 show("iwrite");
    iw.y = 2'b10; iw.x = 2'b00; #0 show("iwrite2");
    d = 4'ha; d8 = 8'ha5; tick; show("helda");
    release tm.x; #0 show("reltmx");

    d = 4'h3; tick; show("reltmx_d3");
    release st.x; release nv.n.b; release bm.x[1]; release pm.hi[6:5]; release u.st.y; release sn.x;
    release tm.y; release fe.x; release bs.y; release s3.x; release ts.x; release tb.y;
    release v[3:2]; release w2[1]; release iw.y;
    #0 show("released");
    tick; show("rel_t");
    d = 4'hc; d8 = 8'h3c; tick; show("rel_c");
    $finish;
  end
endmodule
"#;
    check(
        SRC,
        &[
            "T|forced st=1000 nv=0010 bm=1000 pm=60 u.st=0011 sn=0100 tm=1100 fe=0100 bs=0010 s3=1000 ts=1100 tb=0010 v=1000 w2=0010 iw=0001",
            "T|held0 st=1000 nv=0010 bm=1000 pm=60 u.st=0011 sn=0100 tm=1100 fe=0100 bs=0010 s3=1000 ts=1100 tb=0010 v=1000 w2=0010 iw=0001",
            "T|held5 st=1001 nv=0011 bm=1101 pm=7a u.st=0111 sn=0101 tm=1100 fe=0101 bs=0110 s3=1000 ts=1101 tb=0110 v=1001 w2=0111 iw=0001",
            "T|fxchg st=1001 nv=0011 bm=1101 pm=7a u.st=0111 sn=0101 tm=1100 fe=0101 bs=0110 s3=1000 ts=1101 tb=0110 v=1001 w2=0111 iw=0001",
            "T|iwrite st=1001 nv=0011 bm=1101 pm=7a u.st=0111 sn=0101 tm=1100 fe=0101 bs=0110 s3=1000 ts=1101 tb=0110 v=1001 w2=0111 iw=1101",
            "T|iwrite2 st=1001 nv=0011 bm=1101 pm=7a u.st=0111 sn=0101 tm=1100 fe=0101 bs=0110 s3=1000 ts=1101 tb=0110 v=1001 w2=0111 iw=0001",
            "T|helda st=1010 nv=1010 bm=1010 pm=e5 u.st=1011 sn=0110 tm=1100 fe=0110 bs=1010 s3=1000 ts=1110 tb=1010 v=1010 w2=1010 iw=0001",
            "T|reltmx st=1010 nv=1010 bm=1010 pm=e5 u.st=1011 sn=0110 tm=1100 fe=0110 bs=1010 s3=1000 ts=1110 tb=1010 v=1010 w2=1010 iw=0001",
            "T|reltmx_d3 st=1011 nv=0011 bm=1011 pm=e5 u.st=0011 sn=0111 tm=0000 fe=0111 bs=0010 s3=1000 ts=1111 tb=0010 v=1011 w2=0011 iw=0001",
            "T|released st=1011 nv=0011 bm=1011 pm=e5 u.st=0011 sn=0011 tm=0000 fe=0111 bs=0010 s3=1000 ts=1111 tb=0010 v=1011 w2=0011 iw=0001",
            "T|rel_t st=0011 nv=0011 bm=0011 pm=a5 u.st=0011 sn=0011 tm=0011 fe=0011 bs=0011 s3=0000 ts=0011 tb=0011 v=0011 w2=0011 iw=0001",
            "T|rel_c st=1100 nv=1100 bm=1100 pm=3c u.st=1100 sn=1100 tm=1100 fe=1100 bs=1100 s3=1100 ts=1100 tb=1100 v=1100 w2=1100 iw=0001",
        ],
    );
}

/// A forced part follows a change of its forcing expression. Expected values
/// from Verilator (Icarus does not force a part-select of a variable).
#[test]
fn forced_part_follows_its_expression() {
    const SRC: &str = r#"
typedef struct packed { logic [1:0] x, y; } p_t;
module top;
  logic clk = 0; logic [3:0] d = 0; logic [1:0] fx = 2'b01, gx = 2'b10;
  p_t fe = 0, fg = 0; logic [3:0] fv = 0;
  always @(posedge clk) fe <= d;
  always @(posedge clk) fg = d;
  always @(posedge clk) fv <= d;
  task tick; #1 clk = 1; #1 clk = 0; endtask
  task show(string s); $display("T|%s fe=%b fg=%b fv=%b", s, fe, fg, fv); endtask
  initial begin
    tick;
    force fe.x = fx; force fg.y = fx ^ gx; force fv[2:1] = gx;
    #0 show("forced");
    d = 4'h5; tick; show("held5");
    fx = 2'b10; #0 show("fxchg");
    gx = 2'b11; #0 show("gxchg");
    d = 4'ha; tick; show("helda");
    fx = 2'b00; tick; show("fx0");
    release fe.x; release fg.y; release fv[2:1]; #0 show("released");
    d = 4'h3; tick; show("rel3");
    $finish;
  end
endmodule
"#;
    check(
        SRC,
        &[
            "T|forced fe=0100 fg=0011 fv=0100",
            "T|held5 fe=0101 fg=0111 fv=0101",
            "T|fxchg fe=1001 fg=0100 fv=0101",
            "T|gxchg fe=1001 fg=0101 fv=0111",
            "T|helda fe=1010 fg=1001 fv=1110",
            "T|fx0 fe=0010 fg=1011 fv=1110",
            "T|released fe=0010 fg=1011 fv=1110",
            "T|rel3 fe=0011 fg=0011 fv=0011",
        ],
    );
}

/// x and z forced into a 2-state member (or 2-state vector) read as 0; a
/// 4-state member keeps them. Expected values from Icarus (Verilator is
/// 2-state).
#[test]
fn forced_two_state_member_holds_no_x_or_z() {
    const SRC: &str = r#"
typedef struct packed { bit [1:0] x; logic [1:0] y; } t2_t;
typedef struct packed { bit [1:0] x, y; } b2_t;
typedef struct packed { logic [1:0] x, y; } p_t;
module top;
  logic clk = 0; logic [3:0] d = 0;
  t2_t ts = 0; b2_t tb = 0; p_t tl = 0; bit [3:0] bv = 0;
  always @(posedge clk) ts <= d;
  always @(posedge clk) tb <= d;
  always @(posedge clk) tl <= d;
  always @(posedge clk) bv <= d;
  task tick; #1 clk = 1; #1 clk = 0; endtask
  task show(string s); $display("T|%s ts=%b tb=%b tl=%b bv=%b", s, ts, tb, tl, bv); endtask
  initial begin
    tick;
    force ts.x = 2'bx1; force ts.y = 2'bz0; force tb.y = 2'b1z; force tl.x = 2'bxz; force bv[2:1] = 2'bx1;
    #0 show("forced");
    d = 4'h5; tick; show("held5");
    d = 4'ha; tick; show("helda");
    release ts.x; release ts.y; release tb.y; release tl.x; release bv[2:1]; #0 show("released");
    d = 4'h3; tick; show("rel3");
    $finish;
  end
endmodule
"#;
    check(
        SRC,
        &[
            "T|forced ts=01z0 tb=0010 tl=xz00 bv=0010",
            "T|held5 ts=01z0 tb=0110 tl=xz01 bv=0011",
            "T|helda ts=01z0 tb=1010 tl=xz10 bv=1010",
            "T|released ts=01z0 tb=1010 tl=xz10 bv=1010",
            "T|rel3 ts=0011 tb=0011 tl=0011 bv=0011",
        ],
    );
}

/// Parts of plain vector variables. Icarus and Verilator agree.
#[test]
fn forced_vector_part_holds_against_its_flop() {
    const SRC: &str = r#"
module top;
  logic clk = 0; logic [3:0] d = 0; logic [3:0] v = 0, w2 = 0; logic [1:0] fx = 2'b10;
  always @(posedge clk) v <= d;
  always @(posedge clk) w2 <= d;
  task tick; #1 clk = 1; #1 clk = 0; endtask
  initial begin
    tick; force v[3:2] = 2'b10; force w2[1] = 1'b1; tick; $display("T|held d=0 v=%b w2=%b", v, w2);
    d = 4'h5; tick; $display("T|held d=5 v=%b w2=%b", v, w2);
    release v[3:2]; release w2[1]; tick; $display("T|released v=%b w2=%b", v, w2); $finish;
  end
endmodule
"#;
    check(
        SRC,
        &[
            "T|held d=0 v=1000 w2=0010",
            "T|held d=5 v=1001 w2=0111",
            "T|released v=0101 w2=0101",
        ],
    );
}

/// The repro: a member and a part of struct variables written by flops.
/// Expected values from Icarus.
#[test]
fn forced_member_holds_against_its_flop() {
    const SRC: &str = r#"
module top;
  logic clk = 0; logic [3:0] d = 0; struct packed { logic [1:0] x, y; } st = 0, s2 = 0; typedef struct packed { logic [1:0] x, y; } t_t; t_t s3 = 0;
  always @(posedge clk) st <= d; always @(posedge clk) s2 <= d; always @(posedge clk) s3.x <= d[3:2];
  task tick; #1 clk = 1; #1 clk = 0; endtask
  initial begin tick; force st.x = 2'b10; force s2[3:2] = 2'b10; force s3.x = 2'b10; tick; $display("T|held d=0 st=%b s2=%b s3=%b", st, s2, s3); d = 4'h5; tick; $display("T|held d=5 st=%b s2=%b s3=%b", st, s2, s3);
    release st.x; release s2[3:2]; release s3.x; tick; $display("T|released st=%b s2=%b s3=%b", st, s2, s3); $finish; end
endmodule
"#;
    check(
        SRC,
        &[
            "T|held d=0 st=1000 s2=1000 s3=1000",
            "T|held d=5 st=1001 s2=1001 s3=1000",
            "T|released st=0101 s2=0101 s3=0100",
        ],
    );
}

/// Every kind of store into a variable forced in part keeps the forced bits
/// and lands on the others: blocking stores of parts and run-time bits, a
/// run-time indexed part-select, a task's store, a whole store, a continuous
/// assignment to a variable and an output port. Only a change of an
/// unforced bit wakes a process waiting on the variable, a member or an edge
/// of a bit. After the release a variable keeps its value until its next
/// store; a continuously assigned variable takes its driver at once.
/// Expected values from Icarus (Verilator agrees but for its own time-0
/// wakeup and the output port after the release).
#[test]
fn part_forced_variable_store_paths_and_wakeups() {
    const SRC: &str = r#"
typedef struct packed { logic [1:0] x, y; } p_t;
module src2(input logic clk, input logic [3:0] d, output p_t o);
  always @(posedge clk) o <= d;
endmodule
module top;
  logic clk = 0; logic [3:0] d = 0; int j = 1;
  // Store paths into a variable forced in part.
  logic [7:0] bc = 0, bd = 0, br = 0, iv = 0, tk = 0, cm = 0;
  logic [3:0] ca;
  p_t po;
  assign ca = d;
  src2 u2(clk, d, po);
  always @(posedge clk) begin bc[1:0] = d[1:0]; bc[7:6] = d[3:2]; end
  always @(posedge clk) bd[j] = d[0];
  always @(posedge clk) br[j +: 3] = d[2:0];
  task automatic wr(input logic [3:0] v); tk[3:0] = v; tk[7] = v[3]; endtask
  // Sensitivity: only bits that change may wake a process.
  p_t ev = 0; int nev = 0, nevx = 0, nevy = 0; logic [1:0] sy;
  always @(ev) nev++;
  always @(posedge ev.x[1]) nevx++;
  always @(ev.y) nevy++;
  always @* sy = ev.y;
  task tick; #1 clk = 1; #1 clk = 0; endtask
  task show(string s);
    $display("T|%s bc=%h bd=%h br=%h iv=%h tk=%h cm=%h ca=%h po=%b ev=%b sy=%b n=%0d %0d %0d",
             s, bc, bd, br, iv, tk, cm, ca, po, ev, sy, nev, nevx, nevy);
  endtask
  initial begin
    tick;
    force bc[3:0] = 4'ha; force bd[2:1] = 2'b01; force br[2] = 1'b1; force iv[5:2] = 4'h5;
    force tk[1:0] = 2'b10; force cm[7:4] = 4'h3; force ca[1] = 1'b0; force po.x = 2'b11;
    force ev.x = 2'b10;
    #0 show("forced");
    d = 4'hf; tick; show("df");
    j = 3; d = 4'h6; tick; show("d6");
    iv = 8'hff; #0 show("ivff"); iv[3] = 1'b0; iv[0] = 1'b0; #0 show("iv3"); iv[j] = 1'b0; iv[j +: 4] = 4'h9; #0 show("ivj");
    wr(4'h9); cm = {4'hc, 4'hc}; #0 show("calls");
    ev.x = 2'b00; #0 show("evx"); ev = 4'b0110; #0 show("ev6"); ev.y = 2'b01; #0 show("evy");
    release bc[3:0]; release bd[2:1]; release br[2]; release iv[5:2]; release tk[1:0]; release cm[7:4];
    release ca[1]; release po.x; release ev.x;
    #0 show("released");
    ev.y = 2'b11; #0 show("evy2");
    d = 4'h1; tick; show("rel1");
    $finish;
  end
endmodule
"#;
    check(
        SRC,
        &[
            "T|forced bc=0a bd=02 br=04 iv=14 tk=02 cm=30 ca=0 po=1100 ev=1000 sy=00 n=1 1 0",
            "T|df bc=ca bd=02 br=0e iv=14 tk=02 cm=30 ca=d po=1111 ev=1000 sy=00 n=1 1 0",
            "T|d6 bc=4a bd=02 br=36 iv=14 tk=02 cm=30 ca=4 po=1110 ev=1000 sy=00 n=1 1 0",
            "T|ivff bc=4a bd=02 br=36 iv=d7 tk=02 cm=30 ca=4 po=1110 ev=1000 sy=00 n=1 1 0",
            "T|iv3 bc=4a bd=02 br=36 iv=d6 tk=02 cm=30 ca=4 po=1110 ev=1000 sy=00 n=1 1 0",
            "T|ivj bc=4a bd=02 br=36 iv=d6 tk=02 cm=30 ca=4 po=1110 ev=1000 sy=00 n=1 1 0",
            "T|calls bc=4a bd=02 br=36 iv=d6 tk=8a cm=3c ca=4 po=1110 ev=1000 sy=00 n=1 1 0",
            "T|evx bc=4a bd=02 br=36 iv=d6 tk=8a cm=3c ca=4 po=1110 ev=1000 sy=00 n=1 1 0",
            "T|ev6 bc=4a bd=02 br=36 iv=d6 tk=8a cm=3c ca=4 po=1110 ev=1010 sy=10 n=2 1 1",
            "T|evy bc=4a bd=02 br=36 iv=d6 tk=8a cm=3c ca=4 po=1110 ev=1001 sy=01 n=3 1 2",
            "T|released bc=4a bd=02 br=36 iv=d6 tk=8a cm=3c ca=6 po=0110 ev=1001 sy=01 n=3 1 2",
            "T|evy2 bc=4a bd=02 br=36 iv=d6 tk=8a cm=3c ca=6 po=0110 ev=1011 sy=11 n=4 1 3",
            "T|rel1 bc=09 bd=0a br=0e iv=d6 tk=8a cm=3c ca=1 po=0001 ev=1011 sy=11 n=4 1 3",
        ],
    );
}

/// A whole force over part forces, part forces over a whole force (a release
/// of the part leaves the rest forced), overlapping parts (the later one
/// wins on the overlap; a release frees all of its bits), wide and signed
/// structs, on variables and nets. Expected values from Icarus (Verilator
/// does not re-drive the net after the releases).
#[test]
fn whole_and_part_forces_in_either_order() {
    const SRC1: &str = r#"
typedef struct packed { logic [1:0] x, y; } p_t;
typedef struct packed signed { logic [39:0] a; logic [39:0] b; } w_t;
typedef struct packed signed { logic [3:0] h; logic [3:0] l; } s_t;
module top;
  logic clk = 0; logic [3:0] d = 0; logic [79:0] d80 = 0; logic [7:0] d8 = 0;
  // Whole over part, part over whole, overlapping parts.
  p_t wp = 0, pw = 0; logic [7:0] ov = 0;
  always @(posedge clk) wp <= d;
  always @(posedge clk) pw <= d;
  always @(posedge clk) ov <= {d, d};
  // Wide and signed structs.
  w_t wv = 0; s_t sv = 0;
  always @(posedge clk) wv <= d80;
  always @(posedge clk) sv <= d8;
  task tick; #1 clk = 1; #1 clk = 0; endtask
  task show(string s);
    $display("T|%s wp=%b pw=%b ov=%h wv=%h sv=%0d sv.h=%0d", s, wp, pw, ov, wv, sv, $signed(sv.h));
  endtask
  initial begin
    tick;
    force wp.x = 2'b11; force wp = 4'b0000;
    force pw = 4'b1111; force pw.x = 2'b00;
    force ov[7:2] = 6'h3f; force ov[4:0] = 5'h00;
    force wv.a[38:35] = 4'hf; force wv.b[3:0] = 4'h5;
    force sv.h = 4'b1000;
    #0 show("forced");
    d = 4'h5; d80 = {40'h12_3456_789a, 40'hbc_def0_1234}; d8 = 8'h3c; tick; show("held5");
    release ov[4:0]; #0 show("relov");
    d = 4'ha; tick; show("helda");
    release pw.x; #0 show("relpwx");
    d = 4'h6; tick; show("held6");
    release wp; release pw; release ov[7:2]; release wv.a[38:35]; release wv.b[3:0]; release sv.h;
    #0 show("released");
    d = 4'h3; d80 = 0; d8 = 8'h81; tick; show("rel3");
    $finish;
  end
endmodule
"#;
    check(
        SRC1,
        &[
            "T|forced wp=0000 pw=0011 ov=e0 wv=78000000000000000005 sv=-128 sv.h=-8",
            "T|held5 wp=0000 pw=0011 ov=e0 wv=7a3456789abcdef01235 sv=-116 sv.h=-8",
            "T|relov wp=0000 pw=0011 ov=e0 wv=7a3456789abcdef01235 sv=-116 sv.h=-8",
            "T|helda wp=0000 pw=0011 ov=ea wv=7a3456789abcdef01235 sv=-116 sv.h=-8",
            "T|relpwx wp=0000 pw=0011 ov=ea wv=7a3456789abcdef01235 sv=-116 sv.h=-8",
            "T|held6 wp=0000 pw=0111 ov=e6 wv=7a3456789abcdef01235 sv=-116 sv.h=-8",
            "T|released wp=0000 pw=0111 ov=e6 wv=7a3456789abcdef01235 sv=-116 sv.h=-8",
            "T|rel3 wp=0011 pw=0011 ov=33 wv=00000000000000000000 sv=-127 sv.h=-8",
        ],
    );
    const SRC2: &str = r#"
typedef struct packed { logic [1:0] x, y; } p_t;
module top;
  logic [3:0] d = 0;
  wire p_t pn;
  assign pn = d;
  wire [7:0] wn;
  assign wn = {d, d};
  p_t pv = 0; logic [7:0] wv = 0;
  task show(string s); $display("T|%s pn=%b wn=%h pv=%b wv=%h", s, pn, wn, pv, wv); endtask
  initial begin
    #1 force pn = 4'b1111; force pn.x = 2'b00; force wn[7:1] = 7'h7f; force wn[3:0] = 4'h0;
    force pv = 4'b1111; force pv.x = 2'b00; force wv[7:1] = 7'h7f; force wv[3:0] = 4'h0;
    #0 show("forced");
    d = 4'h5; pv = 4'h5; wv = 8'h55; #1 show("d5");
    release pn.x; release wn[3:0]; release pv.x; release wv[3:0]; #0 show("relx");
    d = 4'ha; pv = 4'ha; wv = 8'haa; #1 show("da");
    release pn; release wn[7:1]; release pv; release wv[7:1];
    #0 show("released");
    d = 4'h3; pv = 4'h3; wv = 8'h33; #1 show("d3");
    $finish;
  end
endmodule
"#;
    check(
        SRC2,
        &[
            "T|forced pn=0011 wn=f0 pv=0011 wv=f0",
            "T|d5 pn=0011 wn=f0 pv=0011 wv=f0",
            "T|relx pn=0111 wn=f5 pv=0011 wv=f0",
            "T|da pn=1011 wn=fa pv=1011 wv=fa",
            "T|released pn=1010 wn=aa pv=1011 wv=fa",
            "T|d3 pn=0011 wn=33 pv=0011 wv=33",
        ],
    );
}

/// Bits of elements of unpacked arrays, against blocking stores of the
/// whole element and of run-time bits (compiled), an NBA of the whole
/// element, and a release. Neither reference forces part of an array
/// element; the expected values apply the rules the other tests check.
#[test]
fn forced_bits_of_unpacked_array_elements() {
    const SRC1: &str = r#"
typedef struct packed { logic [1:0] x, y; } p_t;
module top;
  logic clk = 0; logic [3:0] d = 0; int i = 1, j = 2, ne = 0;
  logic [7:0] a [0:1], b [0:1];
  wire p_t pn;
  assign pn = d;
  wire [7:0] wn;
  assign wn = {d, d};
  always @(posedge clk) begin a[i][j] = 1'b1; a[i][j + 4] = 1'b1; b[i] <= {d, d}; end
  always @(a[1]) ne++;
  task tick; #1 clk = 1; #1 clk = 0; endtask
  task show(string s); $display("T|%s a=%h b=%h pn=%b wn=%h ne=%0d", s, a[1], b[1], pn, wn, ne); endtask
  initial begin
    a[0] = 0; a[1] = 8'hff; b[0] = 0; b[1] = 0;
    #1 force a[1][3] = 1'b0; force a[1][6] = 1'b0; force b[1][7:4] = 4'h9;
    force pn = 4'b1111; force pn.x = 2'b00; force wn[7:1] = 7'h7f; force wn[3:0] = 4'h0;
    #0 show("forced");
    a[1] = 8'h00; #0 show("a00");
    j = 3; d = 4'h5; tick; show("j3");
    j = 0; tick; show("j0");
    a[1][3] = 1'b1; a[1][7] = 1'b1; #0 show("a37");
    release pn.x; release wn[3:0]; #0 show("relx");
    d = 4'ha; tick; show("da");
    release a[1][3]; release a[1][6]; release b[1][7:4]; release pn; release wn[7:1];
    #0 show("released");
    j = 6; d = 4'h3; tick; show("rel");
    $finish;
  end
endmodule
"#;
    check(
        SRC1,
        &[
            "T|forced a=b7 b=90 pn=0011 wn=f0 ne=2",
            "T|a00 a=00 b=90 pn=0011 wn=f0 ne=3",
            "T|j3 a=80 b=95 pn=0011 wn=f0 ne=4",
            "T|j0 a=91 b=95 pn=0011 wn=f0 ne=5",
            "T|a37 a=91 b=95 pn=0011 wn=f0 ne=5",
            "T|relx a=91 b=95 pn=0111 wn=f5 ne=5",
            "T|da a=91 b=9a pn=1011 wn=fa ne=5",
            "T|released a=91 b=9a pn=1010 wn=aa ne=5",
            "T|rel a=d1 b=33 pn=0011 wn=33 ne=6",
        ],
    );
    const SRC2: &str = r#"
module top;
  int i = 1, j = 2;
  logic [7:0] bl [0:9999];
  initial begin
    bl[1] = 8'hff;
    #1 force bl[1][3] = 1'b0;
    #0 $display("T|forced bl=%h", bl[1]);
    bl[1] = 8'h00; #0 $display("T|w00 bl=%h", bl[1]);
    j = 3; bl[i][j] = 1'b1; bl[i][7] = 1'b1;
    #0 $display("T|j3 bl=%h", bl[1]);
    release bl[1][3];
    #0 $display("T|rel bl=%h", bl[1]);
    bl[i][j] = 1'b1; #0 $display("T|after bl=%h", bl[1]);
    $finish;
  end
endmodule
"#;
    check(
        SRC2,
        &[
            "T|forced bl=f7",
            "T|w00 bl=00",
            "T|j3 bl=80",
            "T|rel bl=80",
            "T|after bl=88",
        ],
    );
}

/// A force of part of a variable that an `always_comb` or `always @*` block
/// writes leaves the block to run on its own: neither the force nor a later
/// input change runs it again, so `n` counts each run once and the
/// `$display` prints once. Its stores keep the forced bits, and a release
/// leaves the value until the next store. Expected values from Icarus.
#[test]
fn part_force_leaves_a_procedural_writer_to_run_on_its_own() {
    const SRC: &str = r#"
typedef struct packed { logic [3:0] x, y; } p_t;
module top;
  logic [3:0] a = 1, b = 2; p_t cb, cc, cd; int n = 0;
  p_t ga; assign ga.x = a & b, ga.y = a ^ b;
  p_t gb; assign gb = {a, b} & {b, a};
  p_t al = 0; logic t = 0;
  always_comb begin cb = {a, b}; n++; end
  always_comb cc = {a, b};
  always_comb begin cd = {a, b}; $display("T|run %h %h", a, b); end
  always @(t) al = {a, b};
  task show(string s);
    #1 $display("T|%-4s cb=%h cc=%h cd=%h ga=%h gb=%h al=%h n=%0d", s, cb, cc, cd, ga, gb, al, n);
  endtask
  initial begin
    show("0");
    force cb.x = 4'hf; force cc.x = 4'he; force cd.x = 4'hd; force ga.x = 4'h3; force gb.x = 4'h4; force al.x = 4'h5;
    show("f");
    a = 4; show("a4"); b = 7; show("b7"); a = 6; show("a6");
    release cb.x; show("rcb"); release cc.x; show("rcc"); release cd.x; show("rcd"); release al.x; show("ral");
    $finish;
  end
endmodule
"#;
    check(
        SRC,
        &[
            "T|run 1 2",
            "T|0    cb=12 cc=12 cd=12 ga=03 gb=00 al=00 n=1",
            "T|f    cb=f2 cc=e2 cd=d2 ga=33 gb=40 al=50 n=1",
            "T|run 4 2",
            "T|a4   cb=f2 cc=e2 cd=d2 ga=36 gb=40 al=50 n=2",
            "T|run 4 7",
            "T|b7   cb=f7 cc=e7 cd=d7 ga=33 gb=44 al=50 n=3",
            "T|run 6 7",
            "T|a6   cb=f7 cc=e7 cd=d7 ga=31 gb=46 al=50 n=4",
            "T|rcb  cb=f7 cc=e7 cd=d7 ga=31 gb=46 al=50 n=4",
            "T|rcc  cb=f7 cc=e7 cd=d7 ga=31 gb=46 al=50 n=4",
            "T|rcd  cb=f7 cc=e7 cd=d7 ga=31 gb=46 al=50 n=4",
            "T|ral  cb=f7 cc=e7 cd=d7 ga=31 gb=46 al=50 n=4",
        ],
    );
}

/// The forcing expression of a part takes the forced bits as its context
/// (§10.7, §11.6.1): `a + b` keeps its carry in an 8-bit member, `~a` is
/// 8 bits wide, a 12-bit part keeps the whole product, also on a net. The
/// forced bits follow a change of `a`. Expected values from Verilator (Icarus
/// evaluates the expression once).
#[test]
fn part_forcing_expression_takes_the_width_of_its_bits() {
    const SRC: &str = r#"
typedef struct packed { logic [7:0] x, y; } p_t;
module top;
  logic [3:0] a = 4'h9, b = 4'h9; p_t c = 0, d = 0, e = 0; logic [15:0] big = 0;
  wire [15:0] wn; assign wn = 16'h0;
  logic signed [3:0] s = -4'sd3; logic [7:0] sv = 0;
  task show(string n); #0 $display("T|%-3s c=%h d=%h e=%h big=%h wn=%h sv=%h", n, c, d, e, big, wn, sv); endtask
  initial begin
    #1 force c.x = a + b; force d.x = (a + b) >> 1; force e.x = ~a; force big[15:4] = a * b;
    force wn[11:4] = a + b; force sv[7:0] = s; show("f");
    a = 4'hf; #1 show("a");
    c = 16'hffff; d = 0; big = 0; #0 show("w");
    $finish;
  end
endmodule
"#;
    check(
        SRC,
        &[
            "T|f   c=1200 d=0900 e=f600 big=0510 wn=0120 sv=fd",
            "T|a   c=1800 d=0c00 e=f000 big=0870 wn=0180 sv=fd",
            "T|w   c=18ff d=0c00 e=f000 big=0870 wn=0180 sv=fd",
        ],
    );
}

/// §10.6.1, §10.6.2: a procedural `assign` drives the bits a force of part
/// of the variable leaves free, whichever comes first; the release of the
/// last forced part gives the variable back to the assign, which then still
/// drops stores; a `deassign` under the part force leaves the value to the
/// stores. Expected values from Icarus, except `pe`: Icarus evaluates the
/// assign's expression once, so its values after `fx` changes are from the
/// LRM.
#[test]
fn procedural_assign_drives_the_bits_a_part_force_leaves() {
    const SRC: &str = r#"
typedef struct packed { logic [7:0] x, y; } p_t;
module top;
  logic [7:0] fx = 8'h11; p_t pa = 0, pd = 0, pe = 0, pf = 0;
  task show(string n); #0 $display("T|%-4s pa=%h pd=%h pe=%h pf=%h", n, pa, pd, pe, pf); endtask
  initial begin
    #1 assign pa = 16'h1234; force pa.x = 8'hee; show("pa"); pa = 0; show("paw");
    release pa.x; show("par"); pa = 16'h7; show("pah"); deassign pa; pa = 16'h8; show("pad");
    force pd.y = 8'haa; assign pd = 16'h5678; show("pd"); release pd.y; show("pdr");
    pd = 16'h9; show("pdw"); deassign pd; pd = 1; show("pdd");
    assign pe = {fx, fx}; force pe.x = 8'h33; show("pe"); fx = 8'h22; #1 show("pef");
    release pe.x; show("per"); fx = 8'h44; #1 show("pex");
    assign pf = 16'h1234; force pf.x = 8'hee; deassign pf; pf = 16'hffff; show("pf");
    release pf.x; pf = 16'habcd; show("pfr");
    $finish;
  end
endmodule
"#;
    check(
        SRC,
        &[
            "T|pa   pa=ee34 pd=0000 pe=0000 pf=0000",
            "T|paw  pa=ee34 pd=0000 pe=0000 pf=0000",
            "T|par  pa=1234 pd=0000 pe=0000 pf=0000",
            "T|pah  pa=1234 pd=0000 pe=0000 pf=0000",
            "T|pad  pa=0008 pd=0000 pe=0000 pf=0000",
            "T|pd   pa=0008 pd=56aa pe=0000 pf=0000",
            "T|pdr  pa=0008 pd=5678 pe=0000 pf=0000",
            "T|pdw  pa=0008 pd=5678 pe=0000 pf=0000",
            "T|pdd  pa=0008 pd=0001 pe=0000 pf=0000",
            "T|pe   pa=0008 pd=0001 pe=3311 pf=0000",
            "T|pef  pa=0008 pd=0001 pe=3322 pf=0000",
            "T|per  pa=0008 pd=0001 pe=2222 pf=0000",
            "T|pex  pa=0008 pd=0001 pe=4444 pf=0000",
            "T|pf   pa=0008 pd=0001 pe=4444 pf=eeff",
            "T|pfr  pa=0008 pd=0001 pe=4444 pf=abcd",
        ],
    );
}

/// §10.6.2: a release re-evaluates the released signal's own drivers and
/// nothing else. A whole or part release of a variable or net driven by an
/// `assign` left `cb`, an `always_comb` variable that a force and release
/// left at `f2` and then `ee`, alone, though the drivers read the same `a`
/// and `b`; this re-ran `cb`'s block before, also for a whole release. A
/// constant driver takes its value back, a driver whose input changed under
/// the force gives its current value and its readers wake, and a release in
/// an edge block or in a level-sensitive block run while settling re-drives
/// as well. Expected values from Icarus, except `r` after the part release
/// of `w` (Icarus gives x; Verilator, 4).
#[test]
fn release_reevaluates_only_the_released_signals_drivers() {
    const SRC: &str = r#"
typedef struct packed { logic [3:0] x, y; } p_t;
module top;
  logic [3:0] a = 1, b = 2, e1 = 3, e2 = 4; logic clk = 0, rel = 0, go = 0;
  p_t cb; int n = 0;
  always_comb begin cb = {a, b}; n++; end
  p_t ga; assign ga.x = a & b, ga.y = a ^ b;
  wire [7:0] gw; assign gw = {a | b, a};
  logic [3:0] c; assign c = 4'h5;
  wire [3:0] cw; assign cw = 4'h6;
  wire [3:0] w; assign w = a;
  wire [3:0] r; assign r = w + 1;
  int nw = 0; always @(w) nw++;
  wire [3:0] we; assign we = e1;
  wire [3:0] ws; assign ws = e2;
  wire [3:0] rws; assign rws = ws + 1;
  always @(posedge clk) if (rel) release we;
  always @* if (go) release ws;
  task show(string s);
    #1 $display("T|%-4s cb=%h n=%0d ga=%h gw=%h c=%h cw=%h w=%h r=%h nw=%0d we=%h ws=%h rws=%h",
                s, cb, n, ga, gw, c, cw, w, r, nw, we, ws, rws);
  endtask
  initial begin
    #1 nw = 0; show("0");
    force cb.x = 4'hf; show("fcb"); release cb.x; show("rcb");
    force ga.x = 4'hc; show("fga"); release ga.x; show("rga");
    force cb = 8'hee; show("fcbw"); release cb; show("rcbw");
    force ga = 8'h0; show("fgaw"); release ga; show("rgaw");
    force gw = 0; show("fgw"); release gw; show("rgw");
    force gw[3:0] = 4'h9; show("fgwp"); release gw[3:0]; show("rgwp");
    force c = 0; show("fc"); release c; show("rc");
    force c[1:0] = 2'b10; show("fcp"); release c[1:0]; show("rcp");
    force cw = 0; show("fcw"); release cw; show("rcw");
    force ga.x = 4'hc; a = 5; show("fga5"); release ga.x; show("rga5");
    force w = 0; show("fw"); a = 7; show("a7"); release w; show("rw");
    force w[1:0] = 0; a = 3; show("fwp"); release w[1:0]; show("rwp");
    force we = 4'hd; e1 = 9; show("fwe"); rel = 1; #1 clk = 1; #1 clk = 0; rel = 0; show("rwe");
    force ws = 4'hd; e2 = 8; show("fws"); go = 1; show("rws"); go = 0; show("end");
    $finish;
  end
endmodule
"#;
    check(
        SRC,
        &[
            "T|0    cb=12 n=1 ga=03 gw=31 c=5 cw=6 w=1 r=2 nw=0 we=3 ws=4 rws=5",
            "T|fcb  cb=f2 n=1 ga=03 gw=31 c=5 cw=6 w=1 r=2 nw=0 we=3 ws=4 rws=5",
            "T|rcb  cb=f2 n=1 ga=03 gw=31 c=5 cw=6 w=1 r=2 nw=0 we=3 ws=4 rws=5",
            "T|fga  cb=f2 n=1 ga=c3 gw=31 c=5 cw=6 w=1 r=2 nw=0 we=3 ws=4 rws=5",
            "T|rga  cb=f2 n=1 ga=03 gw=31 c=5 cw=6 w=1 r=2 nw=0 we=3 ws=4 rws=5",
            "T|fcbw cb=ee n=1 ga=03 gw=31 c=5 cw=6 w=1 r=2 nw=0 we=3 ws=4 rws=5",
            "T|rcbw cb=ee n=1 ga=03 gw=31 c=5 cw=6 w=1 r=2 nw=0 we=3 ws=4 rws=5",
            "T|fgaw cb=ee n=1 ga=00 gw=31 c=5 cw=6 w=1 r=2 nw=0 we=3 ws=4 rws=5",
            "T|rgaw cb=ee n=1 ga=03 gw=31 c=5 cw=6 w=1 r=2 nw=0 we=3 ws=4 rws=5",
            "T|fgw  cb=ee n=1 ga=03 gw=00 c=5 cw=6 w=1 r=2 nw=0 we=3 ws=4 rws=5",
            "T|rgw  cb=ee n=1 ga=03 gw=31 c=5 cw=6 w=1 r=2 nw=0 we=3 ws=4 rws=5",
            "T|fgwp cb=ee n=1 ga=03 gw=39 c=5 cw=6 w=1 r=2 nw=0 we=3 ws=4 rws=5",
            "T|rgwp cb=ee n=1 ga=03 gw=31 c=5 cw=6 w=1 r=2 nw=0 we=3 ws=4 rws=5",
            "T|fc   cb=ee n=1 ga=03 gw=31 c=0 cw=6 w=1 r=2 nw=0 we=3 ws=4 rws=5",
            "T|rc   cb=ee n=1 ga=03 gw=31 c=5 cw=6 w=1 r=2 nw=0 we=3 ws=4 rws=5",
            "T|fcp  cb=ee n=1 ga=03 gw=31 c=6 cw=6 w=1 r=2 nw=0 we=3 ws=4 rws=5",
            "T|rcp  cb=ee n=1 ga=03 gw=31 c=5 cw=6 w=1 r=2 nw=0 we=3 ws=4 rws=5",
            "T|fcw  cb=ee n=1 ga=03 gw=31 c=5 cw=0 w=1 r=2 nw=0 we=3 ws=4 rws=5",
            "T|rcw  cb=ee n=1 ga=03 gw=31 c=5 cw=6 w=1 r=2 nw=0 we=3 ws=4 rws=5",
            "T|fga5 cb=52 n=2 ga=c7 gw=75 c=5 cw=6 w=5 r=6 nw=1 we=3 ws=4 rws=5",
            "T|rga5 cb=52 n=2 ga=07 gw=75 c=5 cw=6 w=5 r=6 nw=1 we=3 ws=4 rws=5",
            "T|fw   cb=52 n=2 ga=07 gw=75 c=5 cw=6 w=0 r=1 nw=2 we=3 ws=4 rws=5",
            "T|a7   cb=72 n=3 ga=25 gw=77 c=5 cw=6 w=0 r=1 nw=2 we=3 ws=4 rws=5",
            "T|rw   cb=72 n=3 ga=25 gw=77 c=5 cw=6 w=7 r=8 nw=3 we=3 ws=4 rws=5",
            "T|fwp  cb=32 n=4 ga=21 gw=33 c=5 cw=6 w=0 r=1 nw=4 we=3 ws=4 rws=5",
            "T|rwp  cb=32 n=4 ga=21 gw=33 c=5 cw=6 w=3 r=4 nw=5 we=3 ws=4 rws=5",
            "T|fwe  cb=32 n=4 ga=21 gw=33 c=5 cw=6 w=3 r=4 nw=5 we=d ws=4 rws=5",
            "T|rwe  cb=32 n=4 ga=21 gw=33 c=5 cw=6 w=3 r=4 nw=5 we=9 ws=4 rws=5",
            "T|fws  cb=32 n=4 ga=21 gw=33 c=5 cw=6 w=3 r=4 nw=5 we=9 ws=d rws=e",
            "T|rws  cb=32 n=4 ga=21 gw=33 c=5 cw=6 w=3 r=4 nw=5 we=9 ws=8 rws=9",
            "T|end  cb=32 n=4 ga=21 gw=33 c=5 cw=6 w=3 r=4 nw=5 we=9 ws=8 rws=9",
        ],
    );
}

/// A bit-select, a part-select or a packed member among the members of a
/// forced concatenation is a part force of its variable: its bits take
/// their bits of the forcing expression against every store, and a release
/// of the concatenation or of the part lifts them. Before, such a member
/// was written once and the next store took it. The values are Icarus 13's
/// up to `mixr`; Icarus evaluates the forcing expression once, so the lines
/// after it, where the parts follow `a`, `b` and `c` in the width of the
/// whole concatenation, are Verilator's.
#[test]
fn parts_of_variables_hold_as_members_of_a_concatenation() {
    const SRC: &str = r#"
typedef struct packed { logic [3:0] x, y; } p_t;
module top;
  p_t k1 = 0, k2 = 0, k3 = 0, k4 = 0, k5 = 0, k7 = 0, k8 = 0;
  logic [7:0] v = 0, w = 0, q = 0;
  logic [3:0] a = 4'ha, c = 4'hf, d = 4'h1; logic [7:0] b = 8'hbc;
  int nv = 0; always @(v) nv++;
  initial begin
    #1;
    force {k1.x, k2} = 12'habc; k1 = 0; k2 = 0; #1 $display("T|cat %h %h", k1, k2);
    force {v[7:4], w[3:0]} = 8'hbb; v = 0; w = 0; #1 $display("T|sel %h %h nv=%0d", v, w, nv);
    force {k5.x, k5.y} = 8'h3c; k5 = 0; #1 $display("T|both %h", k5);
    force {q[7:4], k5} = 12'h9de; q = 0; k5 = 0; #1 $display("T|mix %h %h", q, k5);
    release {k1.x, k2}; k1 = 8'h55; k2 = 8'h66; #1 $display("T|catr %h %h", k1, k2);
    release w[3:0]; w = 8'h44; v = 8'h33; #1 $display("T|selr %h %h nv=%0d", v, w, nv);
    release q[7:4]; release k5; q = 1; k5 = 2; #1 $display("T|mixr %h %h", q, k5);
    force {k3.x, k4} = {a, b}; k3 = 0; k4 = 0; #1 $display("T|e0 %h %h", k3, k4);
    a = 5; b = 8'h12; #1 $display("T|e1 %h %h", k3, k4);
    force {k7.y, k8.x} = c + d; k7 = 0; k8 = 0; #1 $display("T|w0 %h %h", k7, k8);
    c = 4'he; #1 $display("T|w1 %h %h", k7, k8);
    $finish;
  end
endmodule
"#;
    check(
        SRC,
        &[
            "T|cat a0 bc",
            "T|sel b0 0b nv=1",
            "T|both 3c",
            "T|mix 90 de",
            "T|catr 55 66",
            "T|selr b3 44 nv=2",
            "T|mixr 01 02",
            "T|e0 a0 bc",
            "T|e1 50 12",
            "T|w0 01 00",
            "T|w1 00 f0",
        ],
    );
}

/// A release of part of a signal that a force holds whole releases those
/// bits only: a variable's keep their value until the next store, a net's
/// take its drivers' value, and the other bits stay forced and follow the
/// forcing expression, also when the force was of a concatenation. Before,
/// such a release did nothing. The values are Icarus 13's up to `wall`;
/// Icarus evaluates the forcing expression once, so the lines after it are
/// Verilator's.
#[test]
fn release_of_part_of_a_whole_force_leaves_the_rest_forced() {
    const SRC: &str = r#"
typedef struct packed { logic [3:0] x, y; } p_t;
module top;
  p_t k6 = 0, k8 = 0, k9 = 0, k10 = 0;
  logic [7:0] r = 0; logic [3:0] a = 4'h5; logic [7:0] b = 8'h12;
  logic [7:0] src = 8'h12; wire [7:0] n = src; wire [7:0] m = src;
  initial begin
    #1;
    force k6 = 8'h77; release k6.x; k6 = 8'h11; #1 $display("T|wrel %h", k6);
    force r = 8'h77; release r[1:0]; r = 8'h00; #1 $display("T|wsel %h", r);
    force n = 8'h77; release n[7:4]; #1 src = 8'hab; #1 $display("T|wnet %h", n);
    release k6; release r; release n; k6 = 8'h22; r = 8'h33; #1 $display("T|wall %h %h %h", k6, r, n);
    force k8 = {a, b[3:0]}; release k8.x; k8 = 8'h00; #1 $display("T|r0 %h", k8);
    b = 8'h09; #1 $display("T|r1 %h", k8);
    force m = src + 8'h01; release m[3:0]; #1 src = 8'h40; #1 $display("T|r2 %h", m);
    force {k9.x, k10} = {a, b}; release k10.y; k10 = 0; b = 8'h3c; #1 $display("T|r3 %h %h", k9, k10);
    $finish;
  end
endmodule
"#;
    check(
        SRC,
        &[
            "T|wrel 17",
            "T|wsel 74",
            "T|wnet a7",
            "T|wall 22 33 ab",
            "T|r0 02",
            "T|r1 09",
            "T|r2 40",
            "T|r3 50 30",
        ],
    );
}

/// An element, a slice or a bit of a vector with more than one packed
/// dimension is a part force of its signal: descending (`m0`), ascending
/// (`m1`), offset (`m2`) and three dimensions (`m3`), an ascending inner
/// dimension (`m4`), a packed struct member with two (`s1.p`), a net (`n2`)
/// and an element of an unpacked array (`u0[1]`). Each is forced alone,
/// over a whole force and in nested concatenations, then stored to, its
/// forcing expression changed, and released. Before, such a force was
/// written once and the next store took it. The values are a bit-level
/// model of §10.6.2; neither Icarus 13 nor Verilator 5.046 runs the design.
#[test]
fn selects_into_packed_dimensions_hold() {
    const SRC: &str = r#"
module top; typedef struct packed {logic [2:0] x; logic [4:0] y;} st_t; typedef struct packed {logic [1:0][2:0] p; logic [1:0] q;} s2_t; logic [7:0] a = 8'h3c, b = 8'h95, d0 = 8'h5a;
logic [7:0] v0; logic [0:7] v1; logic [11:4] v2; st_t s0; wire [7:0] n0; wire [7:0] n1; logic [1:0][3:0] m0; logic [0:1][3:0] m1; logic [2:1][5:2] m2; logic [1:0][1:0][1:0] m3; logic [1:0][0:3] m4; s2_t s1; wire [1:0][3:0] n2; logic [1:0][3:0] u0 [0:1];
 assign n0 = d0; assign n1 = ~d0 + 8'd1; assign n2 = d0 ^ 8'h0f;
 initial begin v0 = 8'h11; v1 = 8'h22; v2 = 8'h44; s0 = 8'h88; m0 = 8'hf0; m1 = 8'h0f; m2 = 8'h33; m3 = 8'hcc; m4 = 8'h5a; s1 = 8'ha5; u0[0] = 8'h00; u0[1] = 8'h69; #1;
  force m0[1][2:1] = a + b;
  #1 $display("T|0 %h %h %h %h %h %h %h %h %h %h %h %h %h %h", v0, v1, v2, s0, n0, n1, m0, m1, m2, m3, m4, s1, n2, u0[1]);
  a = 8'h21; b = 8'h12;
  #1 $display("T|1 %h %h %h %h %h %h %h %h %h %h %h %h %h %h", v0, v1, v2, s0, n0, n1, m0, m1, m2, m3, m4, s1, n2, u0[1]);
  force {v1, m0[0][2:1]} = {16'h00a5, a + b};
  #1 $display("T|2 %h %h %h %h %h %h %h %h %h %h %h %h %h %h", v0, v1, v2, s0, n0, n1, m0, m1, m2, m3, m4, s1, n2, u0[1]);
  m0 = 8'h1e;
  #1 $display("T|3 %h %h %h %h %h %h %h %h %h %h %h %h %h %h", v0, v1, v2, s0, n0, n1, m0, m1, m2, m3, m4, s1, n2, u0[1]);
  release m0[1][2:1];
  #1 $display("T|4 %h %h %h %h %h %h %h %h %h %h %h %h %h %h", v0, v1, v2, s0, n0, n1, m0, m1, m2, m3, m4, s1, n2, u0[1]);
  release {v1, m0[0][2:1]};
  #1 $display("T|5 %h %h %h %h %h %h %h %h %h %h %h %h %h %h", v0, v1, v2, s0, n0, n1, m0, m1, m2, m3, m4, s1, n2, u0[1]);
  force m0 = {a, b};
  #1 $display("T|6 %h %h %h %h %h %h %h %h %h %h %h %h %h %h", v0, v1, v2, s0, n0, n1, m0, m1, m2, m3, m4, s1, n2, u0[1]);
  force m0[1] = 16'hddee;
  #1 $display("T|7 %h %h %h %h %h %h %h %h %h %h %h %h %h %h", v0, v1, v2, s0, n0, n1, m0, m1, m2, m3, m4, s1, n2, u0[1]);
  m0 = 8'h00;
  #1 $display("T|8 %h %h %h %h %h %h %h %h %h %h %h %h %h %h", v0, v1, v2, s0, n0, n1, m0, m1, m2, m3, m4, s1, n2, u0[1]);
  release m0[0];
  #1 $display("T|9 %h %h %h %h %h %h %h %h %h %h %h %h %h %h", v0, v1, v2, s0, n0, n1, m0, m1, m2, m3, m4, s1, n2, u0[1]);
  m0 = 8'h00;
  #1 $display("T|10 %h %h %h %h %h %h %h %h %h %h %h %h %h %h", v0, v1, v2, s0, n0, n1, m0, m1, m2, m3, m4, s1, n2, u0[1]);
  release m0[1];
  #1 $display("T|11 %h %h %h %h %h %h %h %h %h %h %h %h %h %h", v0, v1, v2, s0, n0, n1, m0, m1, m2, m3, m4, s1, n2, u0[1]);
  force {m0[0], v1} = {16'h0000, {b, a} ^ 16'h0ff0};
  #1 $display("T|12 %h %h %h %h %h %h %h %h %h %h %h %h %h %h", v0, v1, v2, s0, n0, n1, m0, m1, m2, m3, m4, s1, n2, u0[1]);
  m0 = 8'hff;
  #1 $display("T|13 %h %h %h %h %h %h %h %h %h %h %h %h %h %h", v0, v1, v2, s0, n0, n1, m0, m1, m2, m3, m4, s1, n2, u0[1]);
  force m1 = {a, b};
  #1 $display("T|14 %h %h %h %h %h %h %h %h %h %h %h %h %h %h", v0, v1, v2, s0, n0, n1, m0, m1, m2, m3, m4, s1, n2, u0[1]);
  force m1[1] = 16'hddee;
  #1 $display("T|15 %h %h %h %h %h %h %h %h %h %h %h %h %h %h", v0, v1, v2, s0, n0, n1, m0, m1, m2, m3, m4, s1, n2, u0[1]);
  release m1[0];
  #1 $display("T|16 %h %h %h %h %h %h %h %h %h %h %h %h %h %h", v0, v1, v2, s0, n0, n1, m0, m1, m2, m3, m4, s1, n2, u0[1]);
  m1 = 8'h00;
  #1 $display("T|17 %h %h %h %h %h %h %h %h %h %h %h %h %h %h", v0, v1, v2, s0, n0, n1, m0, m1, m2, m3, m4, s1, n2, u0[1]);
  force m2[1][4:3] = a * b;
  #1 $display("T|18 %h %h %h %h %h %h %h %h %h %h %h %h %h %h", v0, v1, v2, s0, n0, n1, m0, m1, m2, m3, m4, s1, n2, u0[1]);
  m2 = 8'hff;
  #1 $display("T|19 %h %h %h %h %h %h %h %h %h %h %h %h %h %h", v0, v1, v2, s0, n0, n1, m0, m1, m2, m3, m4, s1, n2, u0[1]);
  force m2[2] = {b, a} ^ 16'h0ff0;
  #1 $display("T|20 %h %h %h %h %h %h %h %h %h %h %h %h %h %h", v0, v1, v2, s0, n0, n1, m0, m1, m2, m3, m4, s1, n2, u0[1]);
  force m3[1][0][1] = 16'h0001;
  #1 $display("T|21 %h %h %h %h %h %h %h %h %h %h %h %h %h %h", v0, v1, v2, s0, n0, n1, m0, m1, m2, m3, m4, s1, n2, u0[1]);
  force m3[0][1] = 16'h0002;
  #1 $display("T|22 %h %h %h %h %h %h %h %h %h %h %h %h %h %h", v0, v1, v2, s0, n0, n1, m0, m1, m2, m3, m4, s1, n2, u0[1]);
  m3 = 8'h00;
  #1 $display("T|23 %h %h %h %h %h %h %h %h %h %h %h %h %h %h", v0, v1, v2, s0, n0, n1, m0, m1, m2, m3, m4, s1, n2, u0[1]);
  force m4[0][1:2] = 16'h0002;
  #1 $display("T|24 %h %h %h %h %h %h %h %h %h %h %h %h %h %h", v0, v1, v2, s0, n0, n1, m0, m1, m2, m3, m4, s1, n2, u0[1]);
  m4 = 8'h00;
  #1 $display("T|25 %h %h %h %h %h %h %h %h %h %h %h %h %h %h", v0, v1, v2, s0, n0, n1, m0, m1, m2, m3, m4, s1, n2, u0[1]);
  force s1.p[1] = 16'h0005;
  #1 $display("T|26 %h %h %h %h %h %h %h %h %h %h %h %h %h %h", v0, v1, v2, s0, n0, n1, m0, m1, m2, m3, m4, s1, n2, u0[1]);
  force s1.p[0][1:0] = a + b;
  #1 $display("T|27 %h %h %h %h %h %h %h %h %h %h %h %h %h %h", v0, v1, v2, s0, n0, n1, m0, m1, m2, m3, m4, s1, n2, u0[1]);
  s1 = 8'h00;
  #1 $display("T|28 %h %h %h %h %h %h %h %h %h %h %h %h %h %h", v0, v1, v2, s0, n0, n1, m0, m1, m2, m3, m4, s1, n2, u0[1]);
  force n2[0][2:1] = a + b;
  #1 $display("T|29 %h %h %h %h %h %h %h %h %h %h %h %h %h %h", v0, v1, v2, s0, n0, n1, m0, m1, m2, m3, m4, s1, n2, u0[1]);
  d0 = 8'hc3;
  #1 $display("T|30 %h %h %h %h %h %h %h %h %h %h %h %h %h %h", v0, v1, v2, s0, n0, n1, m0, m1, m2, m3, m4, s1, n2, u0[1]);
  force u0[1][1][2:1] = 16'h0003;
  #1 $display("T|31 %h %h %h %h %h %h %h %h %h %h %h %h %h %h", v0, v1, v2, s0, n0, n1, m0, m1, m2, m3, m4, s1, n2, u0[1]);
  u0[1] = 8'h00;
  #1 $display("T|32 %h %h %h %h %h %h %h %h %h %h %h %h %h %h", v0, v1, v2, s0, n0, n1, m0, m1, m2, m3, m4, s1, n2, u0[1]);
  force {m3[1], {s1.p[1], u0[1][0]}} = {16'h0000, a + b};
  #1 $display("T|33 %h %h %h %h %h %h %h %h %h %h %h %h %h %h", v0, v1, v2, s0, n0, n1, m0, m1, m2, m3, m4, s1, n2, u0[1]);
  a = 8'h0f; b = 8'h01;
  #1 $display("T|34 %h %h %h %h %h %h %h %h %h %h %h %h %h %h", v0, v1, v2, s0, n0, n1, m0, m1, m2, m3, m4, s1, n2, u0[1]);
  release {m3[1], {s1.p[1], u0[1][0]}};
  #1 $display("T|35 %h %h %h %h %h %h %h %h %h %h %h %h %h %h", v0, v1, v2, s0, n0, n1, m0, m1, m2, m3, m4, s1, n2, u0[1]);
  m3 = 8'hff;
  #1 $display("T|36 %h %h %h %h %h %h %h %h %h %h %h %h %h %h", v0, v1, v2, s0, n0, n1, m0, m1, m2, m3, m4, s1, n2, u0[1]);
  release m0[0];
  #1 $display("T|37 %h %h %h %h %h %h %h %h %h %h %h %h %h %h", v0, v1, v2, s0, n0, n1, m0, m1, m2, m3, m4, s1, n2, u0[1]);
  release m2[1][4:3];
  #1 $display("T|38 %h %h %h %h %h %h %h %h %h %h %h %h %h %h", v0, v1, v2, s0, n0, n1, m0, m1, m2, m3, m4, s1, n2, u0[1]);
  release n2[0][2:1];
  #1 $display("T|39 %h %h %h %h %h %h %h %h %h %h %h %h %h %h", v0, v1, v2, s0, n0, n1, m0, m1, m2, m3, m4, s1, n2, u0[1]);
  m0 = 8'h00;
  #1 $display("T|40 %h %h %h %h %h %h %h %h %h %h %h %h %h %h", v0, v1, v2, s0, n0, n1, m0, m1, m2, m3, m4, s1, n2, u0[1]);
  d0 = 8'h00;
  #1 $display("T|41 %h %h %h %h %h %h %h %h %h %h %h %h %h %h", v0, v1, v2, s0, n0, n1, m0, m1, m2, m3, m4, s1, n2, u0[1]);
  release m1;
  #1 $display("T|42 %h %h %h %h %h %h %h %h %h %h %h %h %h %h", v0, v1, v2, s0, n0, n1, m0, m1, m2, m3, m4, s1, n2, u0[1]);
  release m2[2];
  #1 $display("T|43 %h %h %h %h %h %h %h %h %h %h %h %h %h %h", v0, v1, v2, s0, n0, n1, m0, m1, m2, m3, m4, s1, n2, u0[1]);
  release s1.p[0][1:0];
  #1 $display("T|44 %h %h %h %h %h %h %h %h %h %h %h %h %h %h", v0, v1, v2, s0, n0, n1, m0, m1, m2, m3, m4, s1, n2, u0[1]);
  release u0[1][1][2:1];
  #1 $display("T|45 %h %h %h %h %h %h %h %h %h %h %h %h %h %h", v0, v1, v2, s0, n0, n1, m0, m1, m2, m3, m4, s1, n2, u0[1]);
  m2 = 8'h11;
  #1 $display("T|46 %h %h %h %h %h %h %h %h %h %h %h %h %h %h", v0, v1, v2, s0, n0, n1, m0, m1, m2, m3, m4, s1, n2, u0[1]);
  s1 = 8'h44;
  #1 $display("T|47 %h %h %h %h %h %h %h %h %h %h %h %h %h %h", v0, v1, v2, s0, n0, n1, m0, m1, m2, m3, m4, s1, n2, u0[1]);
  u0[1] = 8'h55;
  #1 $display("T|48 %h %h %h %h %h %h %h %h %h %h %h %h %h %h", v0, v1, v2, s0, n0, n1, m0, m1, m2, m3, m4, s1, n2, u0[1]);
  release m3;
  #1 $display("T|49 %h %h %h %h %h %h %h %h %h %h %h %h %h %h", v0, v1, v2, s0, n0, n1, m0, m1, m2, m3, m4, s1, n2, u0[1]);
  release m4[0][1:2];
  #1 $display("T|50 %h %h %h %h %h %h %h %h %h %h %h %h %h %h", v0, v1, v2, s0, n0, n1, m0, m1, m2, m3, m4, s1, n2, u0[1]);
  m4 = 8'h33;
  #1 $display("T|51 %h %h %h %h %h %h %h %h %h %h %h %h %h %h", v0, v1, v2, s0, n0, n1, m0, m1, m2, m3, m4, s1, n2, u0[1]);
  $finish; end
endmodule
"#;
    check(
        SRC,
        &[
            "T|0 11 22 44 88 5a a6 b0 0f 33 cc 5a a5 55 69",
            "T|1 11 22 44 88 5a a6 f0 0f 33 cc 5a a5 55 69",
            "T|2 11 4c 44 88 5a a6 f6 0f 33 cc 5a a5 55 69",
            "T|3 11 4c 44 88 5a a6 7e 0f 33 cc 5a a5 55 69",
            "T|4 11 4c 44 88 5a a6 7e 0f 33 cc 5a a5 55 69",
            "T|5 11 4c 44 88 5a a6 7e 0f 33 cc 5a a5 55 69",
            "T|6 11 4c 44 88 5a a6 12 0f 33 cc 5a a5 55 69",
            "T|7 11 4c 44 88 5a a6 e2 0f 33 cc 5a a5 55 69",
            "T|8 11 4c 44 88 5a a6 e2 0f 33 cc 5a a5 55 69",
            "T|9 11 4c 44 88 5a a6 e2 0f 33 cc 5a a5 55 69",
            "T|10 11 4c 44 88 5a a6 e0 0f 33 cc 5a a5 55 69",
            "T|11 11 4c 44 88 5a a6 e0 0f 33 cc 5a a5 55 69",
            "T|12 11 d1 44 88 5a a6 ed 0f 33 cc 5a a5 55 69",
            "T|13 11 d1 44 88 5a a6 fd 0f 33 cc 5a a5 55 69",
            "T|14 11 d1 44 88 5a a6 fd 12 33 cc 5a a5 55 69",
            "T|15 11 d1 44 88 5a a6 fd 1e 33 cc 5a a5 55 69",
            "T|16 11 d1 44 88 5a a6 fd 1e 33 cc 5a a5 55 69",
            "T|17 11 d1 44 88 5a a6 fd 0e 33 cc 5a a5 55 69",
            "T|18 11 d1 44 88 5a a6 fd 0e 35 cc 5a a5 55 69",
            "T|19 11 d1 44 88 5a a6 fd 0e fd cc 5a a5 55 69",
            "T|20 11 d1 44 88 5a a6 fd 0e 1d cc 5a a5 55 69",
            "T|21 11 d1 44 88 5a a6 fd 0e 1d ec 5a a5 55 69",
            "T|22 11 d1 44 88 5a a6 fd 0e 1d e8 5a a5 55 69",
            "T|23 11 d1 44 88 5a a6 fd 0e 1d 28 5a a5 55 69",
            "T|24 11 d1 44 88 5a a6 fd 0e 1d 28 5c a5 55 69",
            "T|25 11 d1 44 88 5a a6 fd 0e 1d 28 04 a5 55 69",
            "T|26 11 d1 44 88 5a a6 fd 0e 1d 28 04 a5 55 69",
            "T|27 11 d1 44 88 5a a6 fd 0e 1d 28 04 ad 55 69",
            "T|28 11 d1 44 88 5a a6 fd 0e 1d 28 04 ac 55 69",
            "T|29 11 d1 44 88 5a a6 fd 0e 1d 28 04 ac 57 69",
            "T|30 11 d1 44 88 c3 3d fd 0e 1d 28 04 ac ce 69",
            "T|31 11 d1 44 88 c3 3d fd 0e 1d 28 04 ac ce 69",
            "T|32 11 d1 44 88 c3 3d fd 0e 1d 28 04 ac ce 60",
            "T|33 11 d1 44 88 c3 3d fd 0e 1d 08 04 6c ce 63",
            "T|34 11 ff 44 88 c3 3d fe 0e ff 08 04 20 c8 60",
            "T|35 11 ff 44 88 c3 3d fe 0e ff 08 04 20 c8 60",
            "T|36 11 ff 44 88 c3 3d fe 0e ff fb 04 20 c8 60",
            "T|37 11 ff 44 88 c3 3d fe 0e ff fb 04 20 c8 60",
            "T|38 11 ff 44 88 c3 3d fe 0e ff fb 04 20 c8 60",
            "T|39 11 ff 44 88 c3 3d fe 0e ff fb 04 20 cc 60",
            "T|40 11 ff 44 88 c3 3d 00 0e ff fb 04 20 cc 60",
            "T|41 11 ff 44 88 00 00 00 0e ff fb 04 20 0f 60",
            "T|42 11 ff 44 88 00 00 00 0e ff fb 04 20 0f 60",
            "T|43 11 ff 44 88 00 00 00 0e ff fb 04 20 0f 60",
            "T|44 11 ff 44 88 00 00 00 0e ff fb 04 20 0f 60",
            "T|45 11 ff 44 88 00 00 00 0e ff fb 04 20 0f 60",
            "T|46 11 ff 44 88 00 00 00 0e 11 fb 04 20 0f 60",
            "T|47 11 ff 44 88 00 00 00 0e 11 fb 04 44 0f 60",
            "T|48 11 ff 44 88 00 00 00 0e 11 fb 04 44 0f 55",
            "T|49 11 ff 44 88 00 00 00 0e 11 fb 04 44 0f 55",
            "T|50 11 ff 44 88 00 00 00 0e 11 fb 04 44 0f 55",
            "T|51 11 ff 44 88 00 00 00 0e 11 fb 33 44 0f 55",
        ],
    );
}

/// §10.6.2, §7.4.5, §7.2.1: a member of an element of a packed array of
/// packed structs, and a bit or part of the member, is held over a force of
/// the element and alone, and released alone. Icarus agrees.
#[test]
fn member_of_a_packed_array_element_holds() {
    const SRC: &str = r#"
typedef struct packed { logic [2:0] x; logic y; } e_t;
module top;
  e_t [1:0] p = 0, q = 0;
  initial begin
    #1 force p[1] = 4'hb; force p[1].x = 3'h0; #1 $display("T|1 %h", p);
    release p[1].x; release p[1].y; #1 p = 0; #1 $display("T|2 %h", p);
    force p[1].x = 3'h5; force p[0] = 4'h9; p = 0; #1 $display("T|3 %h", p);
    force p[0].x[2:1] = 2'b00; p = 8'hff; #1 $display("T|4 %h", p);
    release p; p = 0; #1 $display("T|5 %h", p);
    force p[1].x[0] = 1'b1; p = 0; #1 $display("T|6 %h", p);
    release p[1].x[0]; p = 0; #1 $display("T|7 %h", p);
    force q[1].x = 3'h6; q = 8'hff; #1 $display("T|8 %h", q);
    q[1] = 4'h0; q[1].x = 3'h1; #1 $display("T|9 %h", q);
    release q[1].x; q = 0; #1 $display("T|10 %h", q);
    $finish;
  end
endmodule
"#;
    check(
        SRC,
        &[
            "T|1 10", "T|2 00", "T|3 a9", "T|4 b1", "T|5 00", "T|6 20", "T|7 00", "T|8 df",
            "T|9 cf", "T|10 00",
        ],
    );
}

/// §10.6.2: an index that calls a function is evaluated once, when the force
/// or release runs, and the select is looked up with its value, in a member
/// of a concatenation too. §11.5.1: a part-select partly outside the declared
/// range holds only its bits inside, at the matching bits of the value, and
/// its release releases only those: on a vector with two packed dimensions,
/// constant and indexed, an element range, one dimension descending and
/// ascending, and a net. A select wholly outside holds nothing. The
/// references reject these forces; the values follow §11.5.1.
#[test]
fn call_index_and_partly_out_of_range_selects() {
    const SRC: &str = r#"
module top;
  logic [1:0][3:0] m = 0, k = 0; logic [3:0] b = 4'hf; int calls = 0;
  typedef struct packed { logic [2:0] x; logic y; } e_t;
  e_t [1:0] p = 0;
  logic [7:0] v0 = 0, v1 = 0, v2 = 0; logic [0:7] a0 = 0; wire [7:0] w0; logic [7:0] d = 0;
  assign w0 = d;
  function automatic int idx(); calls++; return 1; endfunction
  initial begin
    #1 force m[1] = 4'hb; force m[idx()] = 4'h2; #1 $display("T|1 %h %0d", m, calls);
    release m[idx()]; m = 0; #1 $display("T|2 %h %0d", m, calls);
    force m[idx()] = b; b = 4'h2; #1 b = 4'h8; #1 m = 0; #1 $display("T|3 %h %0d", m, calls);
    force m[idx()][idx() +: 2] = 2'b01; m = 0; #1 $display("T|4 %h %0d", m, calls);
    release m[idx()]; m = 8'h5a; #1 $display("T|5 %h %0d", m, calls);
    force p[idx()].x = 3'h3; p = 0; #1 $display("T|6 %h %0d", p, calls);
    release p[idx()].x; p = 0; #1 $display("T|7 %h %0d", p, calls);
    force {m[idx()], v0[idx()]} = 5'h1f; m = 0; v0 = 0; #1 $display("T|8 %h %h %0d", m, v0, calls);
    release {m[idx()], v0[idx()]}; m = 0; v0 = 0; #1 $display("T|9 %h %h %0d", m, v0, calls);
    force k[1] = 4'hb; force k[1][5:2] = 4'h0; k = 0; #1 $display("T|10 %h", k);
    release k[1][5:2]; k = 0; #1 $display("T|11 %h", k);
    force k[2:1] = 8'h7c; k = 0; #1 $display("T|12 %h", k);
    force k[1][2 +: 4] = 4'h5; k = 0; #1 $display("T|13 %h", k);
    release k[1][2 +: 4]; k = 0; #1 $display("T|14 %h", k);
    release k[2:1]; k = 0; #1 $display("T|15 %h", k);
    force k[0][-1:-2] = 2'b11; force k[3] = 4'hf; k = 0; #1 $display("T|16 %h", k);
    k[1][5:2] = 4'hf; #1 $display("T|17 %h", k);
    force v0[9:6] = 4'hf; force v1[1:-2] = 4'hf; force v2[6 +: 4] = 4'hf; force a0[-2:1] = 4'hf; force w0[9:6] = 4'hf;
    #1 v0 = 0; v1 = 0; v2 = 0; a0 = 0; d = 8'h00;
    #1 $display("T|18 %h %h %h %h %h", v0, v1, v2, a0, w0);
    release v0[9:6]; release v1[1:-2]; release v2[6 +: 4]; release a0[-2:1]; release w0[9:6];
    #1 v0 = 0; v1 = 0; v2 = 0; a0 = 0; d = 8'h11;
    #1 $display("T|19 %h %h %h %h %h", v0, v1, v2, a0, w0);
    $finish;
  end
endmodule
"#;
    check(
        SRC,
        &[
            "T|1 20 1",
            "T|2 00 2",
            "T|3 80 3",
            "T|4 a0 5",
            "T|5 5a 6",
            "T|6 60 7",
            "T|7 00 8",
            "T|8 f0 02 10",
            "T|9 00 00 12",
            "T|10 30",
            "T|11 30",
            "T|12 c0",
            "T|13 40",
            "T|14 00",
            "T|15 00",
            "T|16 00",
            "T|17 c0",
            "T|18 c0 03 c0 c0 c0",
            "T|19 00 00 00 00 11",
        ],
    );
}

/// §10.6.2, §23.3.3.2: an input port connected to a variable is a
/// continuous assignment from the variable to the port net, so a force of
/// the port net holds the net alone: the variable takes its stores, and the
/// release gives the net the variable's value again. One and two packed
/// dimensions, a `wire` port, whole and part forces, a member of a
/// concatenation, and the flops of two instances, of which only the one
/// whose port is forced takes the forced bits. Verilator 5.046 agrees;
/// Icarus 13 collapses the port into the variable and shows the forced bits
/// in the variable too.
#[test]
fn forced_port_net_keeps_the_stores_of_its_variable() {
    const SRC: &str = r#"
module s1(input logic [7:0] ip, output logic [7:0] op); assign op = ip; endmodule
module s2(input logic [1:0][3:0] ip, output logic [1:0][3:0] op); assign op = ip; endmodule
module s3(input wire [1:0][3:0] ip, output wire [1:0][3:0] op); assign op = ip; endmodule
module leaf(input logic clk, input logic [1:0][3:0] d, output logic [1:0][3:0] q);
  always_ff @(posedge clk) q <= d;
endmodule
module top;
  logic clk = 0;
  logic [7:0] m1 = 8'h20, e = 8'h11; logic [1:0][3:0] m2 = 8'h20, m3 = 8'h20, d = 8'h11;
  wire [7:0] o1, r; wire [1:0][3:0] o2, o3, q, q2;
  s1 a(m1, o1); s2 b(m2, o2); s3 c(m3, o3); s1 v(e, r);
  leaf u(clk, d, q); leaf u2(clk, d, q2);
  task tick; #1 clk = 1; #1 clk = 0; endtask
  initial begin
    #1 force a.ip[3:0] = 4'hc; force b.ip[0] = 4'hc; force c.ip[0] = 4'hc;
    #1 $display("T|1 %h %h %h %h %h %h %h %h %h", a.ip, b.ip, c.ip, o1, o2, o3, m1, m2, m3);
    m1 = 8'h99; m2 = 8'h99; m3 = 8'h99;
    #1 $display("T|2 %h %h %h %h %h %h %h %h %h", a.ip, b.ip, c.ip, o1, o2, o3, m1, m2, m3);
    release a.ip[3:0]; release b.ip[0]; release c.ip[0];
    #1 $display("T|3 %h %h %h %h %h %h %h %h %h", a.ip, b.ip, c.ip, o1, o2, o3, m1, m2, m3);
    force v.ip = 8'haa; #1 e = 8'h22; #1 $display("T|4 %h %h %h", v.ip, r, e);
    release v.ip; #1 $display("T|5 %h %h %h", v.ip, r, e);
    force v.ip[3:0] = 4'hc; #1 e = 8'h33; #1 $display("T|6 %h %h %h", v.ip, r, e);
    force v.ip[7:4] = 4'hd; e = 8'h44; #1 $display("T|7 %h %h %h", v.ip, r, e);
    release v.ip[3:0]; #1 $display("T|8 %h %h %h", v.ip, r, e);
    e = 8'h55; #1 $display("T|9 %h %h %h", v.ip, r, e);
    release v.ip; #1 $display("T|10 %h %h %h", v.ip, r, e);
    force {v.ip[1:0], b.ip[1]} = 6'h3f; e = 8'h00; m2 = 8'h00; #1 $display("T|11 %h %h %h %h", v.ip, e, b.ip, m2);
    release {v.ip[1:0], b.ip[1]}; #1 $display("T|12 %h %h %h %h", v.ip, e, b.ip, m2);
    tick; force u.d[1] = 4'ha; tick; $display("T|13 %h %h %h %h", u.d, q, d, q2);
    d = 8'h22; tick; $display("T|14 %h %h %h %h", u.d, q, d, q2);
    release u.d[1]; #1 $display("T|15 %h %h", u.d, d);
    d = 8'h33; tick; $display("T|16 %h %h %h %h", u.d, q, d, q2);
    $finish;
  end
endmodule
"#;
    check(
        SRC,
        &[
            "T|1 2c 2c 2c 2c 2c 2c 20 20 20",
            "T|2 9c 9c 9c 9c 9c 9c 99 99 99",
            "T|3 99 99 99 99 99 99 99 99 99",
            "T|4 aa aa 22",
            "T|5 22 22 22",
            "T|6 3c 3c 33",
            "T|7 dc dc 44",
            "T|8 d4 d4 44",
            "T|9 d5 d5 55",
            "T|10 55 55 55",
            "T|11 03 00 f0 00",
            "T|12 00 00 00 00",
            "T|13 a1 a1 11 11",
            "T|14 a2 a2 22 22",
            "T|15 22 22",
            "T|16 33 33 33 33",
        ],
    );
}

/// §23.3.3: a store into the variable reaches it under the force even when it
/// equals the forced value: whole and part blocking stores, an
/// `always_comb` block, and whole and part nonblocking stores. Icarus agrees
/// (with `always @*` for `always_comb`).
#[test]
fn forced_port_net_takes_stores_equal_to_the_forced_value() {
    const SRC: &str = r#"
module leaf2(input logic [1:0][3:0] d, output logic [1:0][3:0] o); assign o = d; endmodule
module top;
  logic clk = 0; logic [7:0] a = 8'h3c, b = 8'h95;
  logic [1:0][3:0] c1 = 8'h5c, c2 = 8'h5c, c3, c4 = 8'h5c, c5 = 8'h5c, c6 = 8'h5c; wire [1:0][3:0] o1, o2, o3, o4, o5, o6;
  leaf2 u1(c1, o1); leaf2 u2(c2, o2); leaf2 u3(c3, o3); leaf2 u4(c4, o4); leaf2 u5(c5, o5); leaf2 u6(c6, o6);
  always_comb c3 = {a[3:0], b[3:0]};
  always @(posedge clk) c4 <= a;
  always @(posedge clk) c5[1] <= a[3:0];
  initial begin #1;
    force u1.d = 8'h12; force u2.d[1] = 4'h1; force u3.d = 8'h75; force u4.d = 8'h27; force u5.d = 8'h75; force u6.d[0] = 4'h7;
    #1 c1 = 8'h12; c2[1] = 4'h1; c6 = 8'h97; a = 8'h27; b = 8'h65;
    #1 clk = 1; #1 c6[0] = 4'h7;
    #1 release u1.d; release u2.d; release u3.d; release u4.d; release u5.d; release u6.d;
    #1 $display("T|1 %h %h %h %h %h %h", c1, c2, c3, c4, c5, c6);
    $finish;
  end
endmodule
"#;
    check(SRC, &["T|1 12 1c 75 27 7c 97"]);
}

/// §11.5.1: an x or z index selects nothing, so a force or a release of the
/// select does nothing, on a variable and on a net: an index from a
/// function call (evaluated once), a variable index, a member of a
/// concatenation and an indexed part-select's base. An index out of the
/// range does nothing either. Such an index used to force bit 0.
#[test]
fn x_or_z_index_forces_and_releases_nothing() {
    const SRC: &str = r#"
module top;
  logic [7:0] z1 = 0, z2 = 0, z3 = 0, z4 = 0, z5 = 0, z6 = 8'h55, z7 = 0; logic [1:0][3:0] m = 0, m2 = 0;
  integer kx; int calls = 0; wire [7:0] w; logic [7:0] d = 0; assign w = d;
  function automatic logic [31:0] xf(int n); calls++; return 'x; endfunction
  function automatic int ix(int n); return n; endfunction
  initial begin #1;
    force z1[xf(0)] = 1; #1 $display("T|1 %h", z1); z1 = 8'h3c; #1 $display("T|2 %h", z1);
    force z2[kx] = 1; #1 $display("T|3 %h", z2); z2 = 8'h3c; #1 $display("T|4 %h", z2);
    force z3[ix(9)] = 1; #1 $display("T|5 %h", z3); z3 = 8'h3c; #1 $display("T|6 %h", z3);
    force z4[9] = 1; #1 $display("T|7 %h", z4); z4 = 8'h3c; #1 $display("T|8 %h", z4);
    force m[xf(0)] = 4'h5; m = 8'h77; #1 $display("T|9 %h", m);
    force m2[kx] = 4'h5; m2 = 8'h77; #1 $display("T|10 %h", m2);
    force w[xf(0)] = 1; d = 8'h3c; #1 $display("T|11 %h", w);
    force w[kx] = 1; d = 8'hc3; #1 $display("T|12 %h", w);
    force {z5[xf(0)], z6[1:0]} = 3'h7; z5 = 8'h3c; z6 = 0; #1 $display("T|13 %h %h", z5, z6);
    force z7[xf(0) +: 2] = 3; z7 = 8'h3c; #1 $display("T|14 %h", z7);
    release z7[xf(0) +: 2]; release z2[kx]; release {z5[kx], z6[1:0]}; z7 = 8'h3d; z5 = 8'h01; z6 = 8'h04;
    #1 $display("T|15 %h %h %h %0d", z7, z5, z6, calls);
    $finish;
  end
endmodule
"#;
    check(
        SRC,
        &[
            "T|1 00",
            "T|2 3c",
            "T|3 00",
            "T|4 3c",
            "T|5 00",
            "T|6 3c",
            "T|7 00",
            "T|8 3c",
            "T|9 77",
            "T|10 77",
            "T|11 3c",
            "T|12 c3",
            "T|13 3c 03",
            "T|14 3c",
            "T|15 3d 01 04 6",
        ],
    );
}

/// §23.2.2.3, §23.3.3.2: a force of an input port, whole or in part, holds
/// the port alone and leaves the variable connected to it its stores, which
/// the port takes again on the release, however the port is declared: with
/// a typedef, a struct, an enum, a type parameter, `reg`, no type, `wire
/// logic`, `var` (a variable its connection drives continuously, §10.6.2)
/// or `int`. Only the ports in the net table used to. A force of a member of
/// a struct port (`u2.d.x`) still leaves the port sharing its variable's
/// storage, so the variable shows the forced member too; the first line
/// leaves `s` out. Verilator 5.046 agrees; Icarus 13 collapses every port
/// into its variable.
#[test]
fn forced_port_of_any_declaration_keeps_the_stores_of_its_variable() {
    const SRC: &str = r#"
package p; typedef logic [7:0] b_t; typedef struct packed { logic [3:0] x, y; } s_t; typedef enum logic [1:0] {A, B, C} e_t; endpackage
module m1(input p::b_t d); endmodule
module m2(input p::s_t d); endmodule
module m3(input p::e_t d); endmodule
module m4 #(type T = logic [7:0]) (input T d); endmodule
module m5(input reg [7:0] d); endmodule
module m6(d); input [7:0] d; endmodule
module m7(input wire logic [7:0] d); endmodule
module m8(input var logic [7:0] d); endmodule
module li(input int d, output [31:0] o); assign o = d; endmodule
module top; import p::*;
  logic [7:0] a = 1, b = 1, d = 1, e = 1, f = 1, g = 1, h = 1; s_t s = 1; e_t c = A; int i = 5; wire [31:0] oi;
  m1 u1(a); m2 u2(s); m3 u3(c); m4 u4(d); m5 u5(e); m6 u6(f); m7 u7(g); m8 u8(h); m1 u9(b); li u10(i, oi);
  initial begin #1;
    force u1.d[7:4] = 4'ha; force u2.d.x = 4'ha; force u3.d = C; force u4.d[7:4] = 4'ha; force u5.d[7:4] = 4'ha;
    force u6.d[7:4] = 4'ha; force u7.d[7:4] = 4'ha; force u8.d[7:4] = 4'ha; force u9.d = 8'haa; force u10.d = -3;
    a = 8'h22; s = 8'h22; c = B; d = 8'h22; e = 8'h22; f = 8'h22; g = 8'h22; h = 8'h22; b = 8'h22; i = 9;
    #1 $display("T|1 %h %h %h %h %h %h %h %h %0d %0d", a, c, d, e, f, g, h, b, i, oi);
    s.x = 4'h7; s.y = 4'h1; i = 14;
    release u1.d[7:4]; release u2.d.x; release u3.d; release u4.d[7:4]; release u5.d[7:4];
    release u6.d[7:4]; release u7.d[7:4]; release u8.d[7:4]; release u9.d; release u10.d;
    #1 $display("T|2 %h %h %h %h %h %h %h %h %h %0d %0d", a, s, c, d, e, f, g, h, b, i, oi);
    $finish;
  end
endmodule
"#;
    check(
        SRC,
        &[
            "T|1 22 1 22 22 22 22 22 22 9 4294967293",
            "T|2 22 71 1 22 22 22 22 22 22 14 14",
        ],
    );
}

/// §10.6.2, §23.3.3: a force that names only members of a struct port
/// (`force u.d.x`) leaves the port sharing the storage of the variable
/// connected to it. The variable's stores under such a force are kept
/// underneath (`PartialForce::stored`), and once the members are released
/// the port and the variable have them; they were lost. Only those lines
/// are printed: they are the same when the port is a copy of the variable
/// (§23.3.3.2), as Verilator 5.046 makes it. Icarus 13 agrees.
#[test]
fn member_forces_of_a_shared_struct_port_keep_the_variable_stores() {
    const SRC: &str = r#"
package p; typedef struct packed { logic [3:0] x, y; } s_t; endpackage
module m(input p::s_t d, output [7:0] q); assign q = d; endmodule
module top; import p::*;
  s_t s = 8'h11; wire [7:0] q;
  m u(s, q);
  initial begin
    #1 force u.d.x = 4'ha;
    s = 8'h22;
    #1 force u.d.y = 4'hb;
    s.y = 4'h3;
    #1 release u.d.x;
    s.x = 4'h4;
    #1 release u.d.y;
    #1 $display("T|1 %h %h %h", s, u.d, q);
    force u.d.y = 4'h5;
    s = 8'h66;
    #1 release u.d.y;
    #1 $display("T|2 %h %h %h", s, u.d, q);
    $finish;
  end
endmodule
"#;
    check(SRC, &["T|1 43 43 43", "T|2 66 66 66"]);
}

/// §23.3.3: a delayed nonblocking store into the variable reaches it under
/// the force even when it equals the forced value, whole or in part, from
/// a clocked block or an initial one. It used to be lost. Icarus agrees.
#[test]
fn forced_port_net_takes_delayed_stores_equal_to_the_forced_value() {
    const SRC: &str = r#"
module lv(input logic [7:0] d, output [7:0] o); assign o = d; endmodule
module top;
  logic ck = 0; logic [7:0] a = 0, v1 = 8'h11, v2 = 8'h11, v3 = 8'h11, v4 = 8'h11; wire [7:0] o1, o2, o3, o4;
  lv u1(v1, o1); lv u2(v2, o2); lv u3(v3, o3); lv u4(v4, o4);
  always @(posedge ck) begin v1 <= #1 a; v2[7:4] <= #1 a[7:4]; v3 <= a; end
  initial begin #1;
    force u1.d = 8'h55; force u2.d[7:4] = 4'h5; force u3.d = 8'h55; a = 8'h55; #1 ck = 1; #3 ck = 0;
    release u1.d; release u2.d; release u3.d; #1 $display("T|1 %h %h %h %h %h %h", v1, v2, v3, o1, o2, o3);
    v4 <= #2 8'h66; force u4.d = 8'h66; #3 release u4.d; #1 $display("T|2 %h %h", v4, o4);
    $finish;
  end
endmodule
"#;
    check(SRC, &["T|1 55 51 55 55 51 55", "T|2 66 66"]);
}
/// §7.2.1, §23.3.3.2: a store to a member of a packed struct variable under
/// a force of the port it drives reaches the variable, whole or part force,
/// with a value equal to the forced one or not, in every store form: the
/// port is a copy of the variable, so the force holds the port alone, and
/// the release gives the port the stores; they used to be lost. Verilator
/// 5.046 agrees; Icarus 13 rejects the select at a run-time index.
#[test]
fn forced_port_keeps_the_member_stores_of_its_struct_variable() {
    const SRC: &str = r#"
module lf(input logic [7:0] d, output [7:0] q); assign q = d; endmodule
module ls(input struct packed { logic [3:0] x, y; } d, output [7:0] q); assign q = d; endmodule
module top;
  typedef struct packed { logic [3:0] x, y; } s_t;
  typedef struct packed { struct packed { logic [1:0] x, y; } a; logic [3:0] b; } n_t;
  s_t s1 = 8'hff, s2 = 8'hff, s3 = 8'hff, s4 = 8'hff, s5 = 8'hff, s6 = 8'hff, s7 = 8'hff, s8 = 8'hff, s9 = 8'hff, p = 8'hff;
  n_t n1 = 8'hff, n2 = 8'hff, n3 = 8'hff; logic [3:0] o; int i = 1;
  wire [7:0] q1, q2, q3, q4, q5, q6, q7, q8, q9, qn1, qn2, qn3, qp;
  lf u1(s1, q1), u2(s2, q2), u3(s3, q3), u4(s4, q4), u5(s5, q5), u7(s7, q7), u8(s8, q8), u9(s9, q9), un1(n1, qn1), un2(n2, qn2), un3(n3, qn3), up(p, qp);
  ls u6(s6, q6);
  task automatic tk(output logic [3:0] z); z = 4'h6; endtask
  initial begin
    force u1.d = 8'h00; force u2.d = 8'h00; force u3.d = 8'h00; force u4.d = 8'h00; force u5.d = 8'h00; force u6.d = 8'h00;
    force u7.d = 8'h00; force u8.d = 8'h00; force u9.d = 8'h00; force un1.d = 8'h00; force un2.d = 8'h00; force un3.d = 8'h00;
    force up.d[3:0] = 4'h0;
    #1 s1.y = 4'h7; s2.y = 4'h0; s3.x[1:0] = 2'b01; s4.y[i] = 1'b0; {s5.y, o} = 8'h53; s6.x = 4'h0; s6.y = 4'h7; s7.y <= 4'h3;
    s8.y <= #1 4'h0; tk(s9.y); n1.a.y = 2'b10; n2.b[i] = 1'b0; n3.a = 4'h0; p.y = 4'h5; p.x = 4'h2;
    #2 $display("T|1 %h %h %h %h %h %h %h %h %h %h %h %h %h", s1, s2, s3, s4, s5, s6, s7, s8, s9, n1, n2, n3, p);
    release u1.d; release u2.d; release u3.d; release u4.d; release u5.d; release u6.d; release u7.d;
    release u8.d; release u9.d; release un1.d; release un2.d; release un3.d; release up.d[3:0];
    #1 $display("T|2 %h %h %h %h %h %h %h %h %h %h %h %h %h", s1, s2, s3, s4, s5, s6, s7, s8, s9, n1, n2, n3, p);
    $display("T|3 %h %h %h %h %h %h %h %h %h %h %h %h %h", q1, q2, q3, q4, q5, q6, q7, q8, q9, qn1, qn2, qn3, qp);
    $finish;
  end
endmodule
"#;
    check(
        SRC,
        &[
            "T|1 f7 f0 df fd f5 07 f3 f0 f6 ef fd 0f 25",
            "T|2 f7 f0 df fd f5 07 f3 f0 f6 ef fd 0f 25",
            "T|3 f7 f0 df fd f5 07 f3 f0 f6 ef fd 0f 25",
        ],
    );
}

/// §7.2.1, §23.3.3: the same from a clocked block and a level-sensitive one,
/// a member select or bit, nested, and delayed. Icarus agrees.
#[test]
fn forced_port_keeps_member_stores_from_clocked_and_level_sensitive_blocks() {
    const SRC: &str = r#"
module lf(input logic [7:0] d, output [7:0] q); assign q = d; endmodule
module top;
  typedef struct packed { logic [3:0] x, y; } s_t;
  typedef struct packed { struct packed { logic [1:0] x, y; } a; logic [3:0] b; } n_t;
  s_t f1 = 8'hff, f2 = 8'hff, f3 = 8'hff, f4 = 8'hff, c1 = 8'hff, c2 = 8'hff, c3 = 8'hff, c4 = 8'hff;
  n_t fn = 8'hff, cn = 8'hff; logic ck = 0, lv = 0; int i = 1;
  wire [7:0] qf1, qf2, qf3, qf4, qc1, qc2, qc3, qc4, qfn, qcn;
  lf uf1(f1, qf1), uf2(f2, qf2), uf3(f3, qf3), uf4(f4, qf4), ufn(fn, qfn);
  lf uc1(c1, qc1), uc2(c2, qc2), uc3(c3, qc3), uc4(c4, qc4), ucn(cn, qcn);
  always @(posedge ck) begin f1.x[1:0] = 2'b10; f2.y[i] = 1'b0; fn.b[i] = 1'b0; f3.y <= #1 4'h0; f4.x[3:2] = 2'b00; end
  always @(lv) if (lv) begin c1.x[1:0] = 2'b00; c2.y[i +: 2] = 2'b01; cn.b[i] = 1'b0; c3.y <= #1 4'h5; c4.y[i] = 1'b0; end
  initial begin
    force uf1.d = 8'h00; force uf2.d = 8'h00; force uf3.d = 8'h00; force uf4.d[7:4] = 4'h0; force ufn.d = 8'h00;
    force uc1.d = 8'h00; force uc2.d[3:0] = 4'h0; force uc3.d = 8'h00; force uc4.d = 8'h00; force ucn.d = 8'h00;
    #1 ck = 1; lv = 1;
    #3 release uf1.d; release uf2.d; release uf3.d; release uf4.d[7:4]; release ufn.d;
    release uc1.d; release uc2.d[3:0]; release uc3.d; release uc4.d; release ucn.d;
    #1 $display("T|1 %h %h %h %h %h %h %h %h %h %h", f1, f2, f3, f4, fn, c1, c2, c3, c4, cn);
    $display("T|2 %h %h %h %h %h %h %h %h %h %h", qf1, qf2, qf3, qf4, qfn, qc1, qc2, qc3, qc4, qcn);
    $finish;
  end
endmodule
"#;
    check(
        SRC,
        &[
            "T|1 ef fd f0 3f fd cf fb f5 fd fd",
            "T|2 ef fd f0 3f fd cf fb f5 fd fd",
        ],
    );
}
/// §13.3, §23.9: a local, formal, loop variable, block local, class
/// property or method local, or package function result named like a
/// variable behind a forced port is storage of its own: a whole or part
/// store to it leaves the variable alone, which keeps its own stores. A task
/// called by hierarchical name stores into its own module's variable, and
/// `top.s` from a task with a local `s` into the module's. A static or
/// automatic local used to be taken for the variable. Verilator gives the
/// same values without the forces.
#[test]
fn forced_port_variable_is_not_its_same_named_locals_and_formals() {
    const SRC: &str = r#"
// stores to locals, formals and other scopes named like a variable behind a forced port
package pk; function automatic logic [15:0] m(input logic [15:0] v); m = v; m[3:0] = 4'h0; endfunction endpackage
module pm(input logic [15:0] p); endmodule
module other; logic [15:0] s = 16'h1234; pm i(.p(s));
  task tk(input logic [15:0] v); s = v; s[3:0] = 4'he; endtask
endmodule
module mm; logic [15:0] s = 16'h1234; pm i(.p(s)); initial begin #3 s = 16'h0e0e; s[15:12] = 4'h7; end endmodule
module top;
  logic [15:0] a = 16'h1234, b = 16'h1234, c = 16'h1234, d = 16'h1234, e = 16'h1234, f = 16'h1234, g = 16'h1234;
  logic [15:0] h = 16'h1234, k = 16'h1234, m = 16'h1234, q = 16'h1234, w = 16'h1234, x = 16'h1234, y = 16'h1234, z = 16'h1234, s = 16'h1234, n = 16'h1234;
  logic [15:0] hr = 16'h0, r, o, gg = 16'h5, ww; logic ck = 0;
  pm ia(.p(a)), ib(.p(b)), ic(.p(c)), id(.p(d)), ie(.p(e)), if_(.p(f)), ig(.p(g)), ih(.p(h)), ik(.p(k)), im(.p(m)), iq(.p(q)), iw(.p(w)), ix(.p(x)), iy(.p(y)), iz(.p(z)), is(.p(s)), in_(.p(n));
  other ot(); mm m1(), m2();
  class C; logic [15:0] x; function void st(logic [15:0] v); x = v; x[15:8] = 8'hee; endfunction
    function void lo(logic [15:0] v); logic [15:0] y; y = v; y[7:0] = 8'h00; x = y; endfunction endclass
  C cc = new;
  task ta(input logic [15:0] v, output logic [15:0] rr); logic [15:0] a; a = v; a[7:0] = 8'hee; {a[15:8], o} = {8'h0e, 16'h0}; rr = a; endtask
  task automatic tb(input logic [15:0] v, output logic [15:0] rr); logic [15:0] b; b = v; b[3:0] = 4'h0; rr = b; endtask
  function logic [15:0] fc(input logic [15:0] v); logic [15:0] c; c = v; c[15:12] = 4'he; return c; endfunction
  function automatic logic [15:0] fd(input logic [15:0] v); logic [15:0] d; d = v; d[7:4] = 4'h0; return d; endfunction
  task te(input logic [15:0] e, output logic [15:0] rr); e = e + 1; e[15:12] = 4'h0; rr = e; endtask
  task tf(output logic [15:0] f); f = 16'h0; f[3:0] = 4'he; endtask
  task tg(inout logic [15:0] g); g = g + 16'h10; g[15:12] = 4'he; endtask
  task automatic th(ref logic [15:0] h); h = 16'h4321; h[3:0] = 4'he; endtask
  task automatic tk2(ref logic [15:0] zz); zz = 16'h5678; zz[3:0] = 4'he; endtask
  task tq(output logic [15:0] rr); rr = 0; for (logic [15:0] q = 0; q < 3; q++) rr = rr + q; endtask
  task ts(input logic [15:0] v); logic [15:0] s; s = 16'h0; top.s[7:0] = v[7:0]; endtask
  always @(posedge ck) begin logic [15:0] w; w = 16'h0; w[3:0] = 4'h5; ww <= w; end
  logic [15:0] arr [3];
  initial begin
    #1 force ia.p = 16'heeee; force ib.p = 16'heeee; force ic.p[7:0] = 8'hee; force id.p = 16'heeee; force ie.p = 16'heeee; force if_.p = 16'heeee;
    force ig.p[15:8] = 8'hee; force ih.p = 16'heeee; force ik.p = 16'heeee; force im.p = 16'heeee; force iq.p = 16'heeee; force iw.p = 16'heeee;
    force ix.p = 16'heeee; force iy.p = 16'heeee; force iz.p = 16'heeee; force is.p = 16'heeee; force ot.i.p = 16'heeee; force m1.i.p = 16'heeee; force in_.p[3:0] = 4'he;
    #1 ta(16'h3333, r); $display("T|1 %h %h", r, o); tb(16'h4444, r); $display("T|2 %h", r); r = fc(16'h5555); $display("T|3 %h", r); r = fd(16'h6666); $display("T|4 %h", r);
    te(16'h7777, r); $display("T|5 %h", r); tf(r); $display("T|6 %h", r); tg(gg); $display("T|7 %h", gg); th(hr); $display("T|8 %h", hr); tk2(k); r = pk::m(16'h9999); $display("T|9 %h", r);
    tq(r); $display("T|10 %h", r); foreach (arr[x]) arr[x] = x; $display("T|11 %h %h", arr[1], arr[2]); begin logic [15:0] y; y = 16'h1111; y[7:0] = 8'hee; $display("T|12 %h", y); end
    begin : nb logic [15:0] z; z = 16'h2222; z[15:8] = 8'hee; $display("T|13 %h", z); end cc.st(16'h3434); $display("T|14 %h", cc.x); cc.lo(16'h5656); $display("T|15 %h", cc.x);
    ot.tk(16'h6767); r = 0; for (logic [15:0] n = 1; n < 4; n++) r = r + n; $display("T|20 %h", r); ts(16'h0089); ck = 1; #1 $display("T|16 %h", ww);
    #2 release ia.p; release ib.p; release ic.p[7:0]; release id.p; release ie.p; release if_.p; release ig.p[15:8]; release ih.p; release ik.p; release im.p;
    release iq.p; release iw.p; release ix.p; release iy.p; release iz.p; release is.p; release ot.i.p; release m1.i.p; release in_.p[3:0];
    #1 $display("T|17 %h %h %h %h %h %h %h %h", a, b, c, d, e, f, g, h); $display("T|18 %h %h %h %h %h %h %h %h", k, m, q, w, x, y, z, s);
    $display("T|19 %h %h %h %h", ot.s, m1.s, m2.s, n); $finish;
  end
endmodule
"#;
    check(
        SRC,
        &[
            "T|1 0eee 0000",
            "T|2 4440",
            "T|3 e555",
            "T|4 6606",
            "T|5 0778",
            "T|6 000e",
            "T|7 e015",
            "T|8 432e",
            "T|9 9990",
            "T|10 0003",
            "T|11 0001 0002",
            "T|12 11ee",
            "T|13 ee22",
            "T|14 ee34",
            "T|15 5600",
            "T|20 0006",
            "T|16 0005",
            "T|17 1234 1234 1234 1234 1234 1234 1234 1234",
            "T|18 567e 1234 1234 1234 1234 1234 1234 1289",
            "T|19 676e 7e0e 7e0e 1234",
        ],
    );
}

/// §13.3, §7.2.1: the same for member, select, concatenation and
/// nonblocking stores to struct locals and formals, under a whole or a part
/// force. Verilator gives the same values without the forces.
#[test]
fn forced_port_variable_is_not_its_same_named_struct_locals() {
    const SRC: &str = r#"
// member, concatenation and nonblocking stores to struct locals and formals named like a variable behind a forced port
typedef struct packed { logic [7:0] x, y; } st_t;
module pm(input st_t p); endmodule
module top;
  st_t a = 16'h1234, b = 16'h1234, c = 16'h1234, d = 16'h1234, e = 16'h1234, f = 16'h1234; st_t r, ra, rb; logic [7:0] o; logic ck = 0; int i = 1;
  pm ia(.p(a)), ib(.p(b)), ic(.p(c)), id(.p(d)), ie(.p(e)), if_(.p(f));
  task ta(input logic [7:0] v); st_t a; a = 16'h0; a.y = v; a.x[3:0] = 4'he; {a.x[7:4], o} = 12'h0ee; a.y <= 8'hee; #1 ra = a; endtask
  task automatic tb(input logic [7:0] v, output st_t rr); st_t b; b = 16'heeee; b.x = v; b.y[i] = 1'b0; {o, b.y[7:4]} = 12'h00e; rr = b; endtask
  function automatic st_t fc(st_t c, logic [7:0] v); c.y = v; c.x[7:4] = 4'h0; return c; endfunction
  task td(output st_t d); d = 16'h0; d.x = 8'hee; d.y[0] = 1'b1; endtask
  task automatic te(ref st_t e); e.y = 8'h21; e.x[3:0] = 4'he; endtask
  always @(posedge ck) begin st_t f; f = 16'h0; f.y = 8'hee; f.x[i] = 1'b1; rb <= f; end
  initial begin
    #1 force ia.p = 16'heeee; force ib.p[7:0] = 8'hee; force ic.p = 16'heeee; force id.p[15:8] = 8'hee; force ie.p = 16'heeee; force if_.p = 16'heeee;
    #1 ta(8'h33); $display("T|1 %h %h", ra, o); tb(8'h44, r); $display("T|2 %h %h", r, o); r = fc(16'h5555, 8'h66); $display("T|3 %h", r);
    td(r); $display("T|4 %h", r); te(e); ck = 1; #1 $display("T|5 %h", rb);
    #2 release ia.p; release ib.p[7:0]; release ic.p; release id.p[15:8]; release ie.p; release if_.p;
    #1 $display("T|6 %h %h %h %h %h %h", a, b, c, d, e, f); $finish;
  end
endmodule
"#;
    check(
        SRC,
        &[
            "T|1 0eee ee",
            "T|2 44ec 00",
            "T|3 0566",
            "T|4 ee01",
            "T|5 02ee",
            "T|6 1234 1234 1234 1234 1e21 1234",
        ],
    );
}

/// §13.5.2, §23.3.3: a store through a `ref` formal bound to a variable
/// behind a forced port reaches the variable, whole or in part, equal to the
/// forced value or not, as an output or inout copy-out does. A whole store
/// used to keep only the bits that differ from the forced value. Verilator
/// gives the same values without the forces.
#[test]
fn forced_port_variable_takes_stores_through_a_ref_formal() {
    const SRC: &str = r#"
// stores through formals whose actual is a variable behind a forced port
module pm(input logic [15:0] p); endmodule
module top;
  logic [15:0] a = 16'h1234, b = 16'h1234, c = 16'h1234, d = 16'h1234, e = 16'h1234, f = 16'h1234, g = 16'h1234, h = 16'h1234;
  pm ia(.p(a)), ib(.p(b)), ic(.p(c)), id(.p(d)), ie(.p(e)), if_(.p(f)), ig(.p(g)), ih(.p(h));
  task automatic t1(ref logic [15:0] z); z = 16'h5678; endtask
  task automatic t2(ref logic [15:0] z); z[3:0] = 4'h9; endtask
  task automatic t3(ref logic [15:0] z); z = 16'h5678; #1 z[3:0] = 4'h9; endtask
  task automatic t4(ref logic [15:0] z); z = 16'heeee; endtask
  task t5(output logic [15:0] z); z = 16'h4321; z[7:0] = 8'hee; endtask
  task t6(inout logic [15:0] z); z = 16'heeee; z[15:12] = 4'h1; endtask
  function automatic void f7(output logic [15:0] z); z = 16'heeee; endfunction

  initial begin
    #1 force ia.p = 16'heeee; force ib.p = 16'heeee; force ic.p[7:0] = 8'hee; force id.p = 16'heeee; force ie.p[15:8] = 8'hee; force if_.p = 16'heeee;
    force ig.p = 16'heeee; force ih.p = 16'heeee;
    #1 t1(a); t2(b); t3(c); t4(d); t5(e); t6(f); f7(g);
    #2 release ia.p; release ib.p; release ic.p[7:0]; release id.p; release ie.p[15:8]; release if_.p; release ig.p; release ih.p;
    #1 $display("T|1 %h %h %h %h %h %h %h", a, b, c, d, e, f, g); $finish;
  end
endmodule
"#;
    check(SRC, &["T|1 5678 1239 5679 eeee 43ee 1eee eeee"]);
}
/// §13.5.2, §23.3.3: the same through a `ref`, output or inout formal named
/// like the variable it is bound to, whole, in part or by member. The
/// output and inout copy-outs used to be lost. Verilator gives the same
/// values without the forces.
#[test]
fn forced_port_variable_takes_stores_through_same_named_formals() {
    const SRC: &str = r#"
// formals named like the variable behind a forced port, bound to that variable
typedef struct packed { logic [7:0] x, y; } st_t;
module pm(input logic [15:0] p); endmodule
module top;
  logic [15:0] a = 16'h1234, b = 16'h1234, c = 16'h1234, d = 16'h1234, e = 16'h1234, f = 16'h1234; st_t g = 16'h1234, h = 16'h1234;
  pm ia(.p(a)), ib(.p(b)), ic(.p(c)), id(.p(d)), ie(.p(e)), if_(.p(f)), ig(.p(g)), ih(.p(h));
  task automatic ta(ref logic [15:0] a); a = 16'h5678; a[3:0] = 4'he; endtask
  task automatic tb(ref logic [15:0] b); b[11:8] = 4'he; endtask
  task tc(output logic [15:0] c); c = 16'h4321; c[7:0] = 8'hee; endtask
  task td(inout logic [15:0] d); d = 16'heeee; d[15:12] = 4'h1; endtask
  function automatic void fe(output logic [15:0] e); e = 16'heeee; endfunction
  task automatic tf(input logic [15:0] v, ref logic [15:0] f); f = v; endtask
  task automatic tg(ref st_t g); g.y = 8'hee; g.x[3:0] = 4'h0; endtask
  task th(output st_t h); h = 16'h0; h.x = 8'h5a; endtask
  initial begin
    #1 force ia.p = 16'heeee; force ib.p = 16'heeee; force ic.p[7:0] = 8'hee; force id.p = 16'heeee; force ie.p[15:8] = 8'hee; force if_.p = 16'heeee;
    force ig.p = 16'heeee; force ih.p[15:8] = 8'hee;
    #1 ta(a); tb(b); tc(c); td(d); fe(e); tf(16'heeee, f); tg(g); th(h);
    #2 release ia.p; release ib.p; release ic.p[7:0]; release id.p; release ie.p[15:8]; release if_.p; release ig.p; release ih.p[15:8];
    #1 $display("T|1 %h %h %h %h %h %h %h %h", a, b, c, d, e, f, g, h); $finish;
  end
endmodule
"#;
    check(SRC, &["T|1 567e 1e34 43ee 1eee eeee eeee 10ee 5a00"]);
}

/// §6.6.1, §10.6.2: a release of part of a net that nothing drives gives the
/// released bits the net's undriven value, z or the pull of a tri0 or tri1,
/// as a release of the whole net does; a variable keeps the forced value
/// until its next store, and a driven net takes its driver's value. The
/// released bits used to keep the forced value. Icarus gives the same
/// values.
#[test]
fn released_bits_of_an_undriven_net_take_its_undriven_value() {
    const SRC: &str = r#"
// part releases of nets that nothing drives, and of driven ones
module top;
  wire [1:0] w; wire [3:0] n; tri0 [1:0] p0; tri1 [1:0] p1; wand [1:0] wa; uwire [1:0] uw;
  logic [1:0] v = 2'b00; wire [1:0] dr; logic [1:0] ds = 2'b01; assign dr = ds;
  wire [3:0] t; tri0 [3:0] t0; tri1 [3:0] t1;
  initial begin
    #1 force w = 2'b11; release w[0]; #1 $display("T|1 %b", w); release w; #1 $display("T|2 %b", w);
    force n = 4'b1010; #1 release n[2:1]; #1 $display("T|3 %b", n); release n[3]; #1 $display("T|4 %b", n);
    force p0 = 2'b11; force p1 = 2'b00; force wa = 2'b01; #1 release p0[1]; release p1[0]; release wa[0];
    #1 $display("T|5 %b %b %b", p0, p1, wa);
    force v = 2'b11; #1 release v[0]; #1 $display("T|6 %b", v);
    force dr = 2'b10; #1 release dr[0]; #1 $display("T|7 %b", dr); ds = 2'b10; #1 $display("T|8 %b", dr);
    release dr[1]; ds = 2'b01; #1 $display("T|9 %b", dr);
    force uw = 2'b11; #1 release uw[1]; #1 $display("T|10 %b", uw);
    force t[2:1] = 2'b10; force t0[0] = 1; force t1[3:2] = 0; #1 $display("T|11 %b %b %b", t, t0, t1);
    release t[1]; release t0; release t1[2]; #1 $display("T|12 %b %b %b", t, t0, t1);
    $finish;
  end
endmodule
"#;
    check(
        SRC,
        &[
            "T|1 1z",
            "T|2 zz",
            "T|3 1zz0",
            "T|4 zzz0",
            "T|5 01 01 0z",
            "T|6 11",
            "T|7 11",
            "T|8 10",
            "T|9 01",
            "T|10 z1",
            "T|11 z10z 0001 0011",
            "T|12 z1zz 0000 0111",
        ],
    );
}

/// §10.6.2: a force or release picks the bits it holds when it runs. An
/// index that is a variable (`force a[i][0] = d;`), in an element of an
/// array of more than one dimension, of an array of structs, of a whole
/// element and of a member of a concatenation, is taken then: a later
/// change of the index moves neither the force nor its release, which
/// takes the value the index has when the release runs. The force used to
/// follow the index. Values from the LRM: neither reference accepts such a
/// target.
#[test]
fn force_and_release_take_their_indices_when_they_run() {
    const SRC: &str = r#"
// force targets whose indices are variables: the statement picks the bits
module top;
  typedef struct packed { logic [3:0] x, y; } s_t;
  int i = 0, k = 1, j = 0; logic d = 0;
  logic [3:0] a [0:1]; logic [3:0] b [0:1][0:1]; s_t s [0:1]; logic [7:0] v = 0; logic [3:0] e [0:1]; logic [3:0] c [0:1];
  initial begin
    a[0] = 4'hf; a[1] = 0; b[0][0] = 4'hf; b[0][1] = 4'hf; b[1][0] = 0; b[1][1] = 0; s[0] = 8'hff; s[1] = 0;
    e[0] = 0; e[1] = 0; c[0] = 0; c[1] = 0;
    #1 force a[i][0] = d; force b[i][k][1] = d; force s[i].x[3] = d; force v[k] = ~d; force e[j] = {4{d}};
    force {c[i][3], c[k][0]} = {d, ~d};
    #1 $display("T|1 %b %b %b %b %b %b %b %b %b", a[0], a[1], b[0][1], b[1][0], s[0], v, e[0], c[0], c[1]);
    i = 1; k = 0; j = 1; #1 $display("T|2 %b %b %b %b %b %b %b %b %b", a[0], a[1], b[0][1], b[1][0], s[0], v, e[0], c[0], c[1]);
    d = 1; #1 $display("T|3 %b %b %b %b %b %b %b %b %b %b %b", a[0], a[1], b[0][1], b[1][0], s[0], s[1], v, e[0], e[1], c[0], c[1]);
    // the index of a release is taken when the release runs
    release a[i][0]; release e[j]; release {c[i][3], c[k][0]}; d = 0;
    #1 $display("T|4 %b %b %b %b %b %b", a[0], a[1], e[0], e[1], c[0], c[1]);
    i = 0; k = 1; j = 0; release a[i][0]; release b[i][k][1]; release s[i].x[3]; release v[k]; release e[j]; release {c[i][3], c[k][0]};
    d = 1; a[0] = 4'h5; e[0] = 4'h6; c[0] = 4'h7; c[1] = 4'h8;
    #1 $display("T|5 %b %b %b %b %b %b %b", a[0], b[0][1], s[0], v, e[0], c[0], c[1]);
    $finish;
  end
endmodule
"#;
    check(
        SRC,
        &[
            "T|1 1110 0000 1101 0000 01111111 00000010 0000 0000 0001",
            "T|2 1110 0000 1101 0000 01111111 00000010 0000 0000 0001",
            "T|3 1111 0000 1111 0000 11111111 00000000 00000000 1111 0000 1000 0000",
            "T|4 1110 0000 0000 0000 0000 0001",
            "T|5 0101 1101 01111111 00000010 0110 0111 1000",
        ],
    );
}

/// §10.6.2: a forcing expression is evaluated when the force runs, and again
/// only when what it reads changes. A function with a side effect runs once
/// for a part force, for a concatenation target, whose members take their
/// bits of that one value, and for a net, and not again for a force of the
/// other bits, a release of some of them or a release of part of a whole
/// force. It used to run once per member and again at each later force or
/// release of the signal. Values from the LRM: Icarus evaluates a forcing
/// expression only once.
#[test]
fn forcing_expression_runs_once_per_change_of_its_reads() {
    const SRC: &str = r#"
// a forcing expression with a side effect is evaluated once per statement
module top;
  int calls = 0; logic [3:0] v = 0; logic [3:0] w = 0; logic [7:0] x = 0; wire [7:0] n; int src = 1;
  function automatic logic [7:0] next(); calls++; return 8'(calls * 8'h11); endfunction
  function automatic logic [7:0] f(int a); calls++; return 8'(a); endfunction
  initial begin
    #1 force {v[0], w} = next(); #1 $display("T|1 %h %h calls=%0d", v, w, calls); release {v[0], w}; calls = 0;
    #1 force {v[3:2], w[1:0], x} = {next(), next()}; #1 $display("T|2 %h %h %h calls=%0d", v, w, x, calls); release {v[3:2], w[1:0], x}; calls = 0;
    #1 force x[3:0] = next(); #1 $display("T|3 %h calls=%0d", x, calls); release x[3:0]; calls = 0;
    #1 force x = next(); #1 $display("T|4 %h calls=%0d", x, calls); release x; calls = 0;
    #1 force n[5:2] = next(); #1 $display("T|5 %b calls=%0d", n, calls); release n[5:2]; calls = 0;
    #1 force {n[7:6], n[1:0]} = next(); #1 $display("T|6 %b calls=%0d", n, calls); release {n[7:6], n[1:0]}; calls = 0;
    // a part force of x, then of its other bits: the first expression is not run again
    #1 force x[3:0] = next(); force x[7:4] = next(); #1 $display("T|7 %h calls=%0d", x, calls);
    release x[3:0]; #1 $display("T|8 %h calls=%0d", x, calls); release x; calls = 0;
    // a whole force, then a part of it released: the rest keeps the value the force took
    #1 force x = next(); release x[0]; #1 $display("T|9 %h calls=%0d", x, calls); release x; calls = 0;
    // an expression that reads a variable runs again when the variable changes
    #1 force x[5:0] = f(src); #1 $display("T|10 %h calls=%0d", x, calls); src = 3; #1 $display("T|11 %h calls=%0d", x, calls);
    $finish;
  end
endmodule
"#;
    check(
        SRC,
        &[
            "T|1 1 1 calls=1",
            "T|2 1 2 11 calls=2",
            "T|3 11 calls=1",
            "T|4 11 calls=1",
            "T|5 zz0001zz calls=1",
            "T|6 00zzzz01 calls=1",
            "T|7 21 calls=2",
            "T|8 21 calls=2",
            "T|9 11 calls=1",
            "T|10 01 calls=1",
            "T|11 03 calls=2",
        ],
    );
}

/// §10.6, §23.3.3.2: a whole force of an input port connected to a variable
/// updates the gates that read the port before the next statement, as any
/// whole force does, and leaves the gate that reads the variable alone; a
/// force of an unpacked struct updates the gate that reads it so too. The
/// gates kept their old value until the time step ended. Icarus 13 and
/// Verilator 5.046 run the gates after the `$display`, which §4.7 allows,
/// and agree on the variable's gate; Icarus agrees on the values after the
/// release. Neither takes a force of an unpacked struct, which xezim takes
/// beyond §10.6.2 (whose left-hand side is a singular variable, a net or a
/// constant select of a net) as a whole force: that line rests on §10.6.2
/// and §4.7 alone.
#[test]
fn whole_port_and_unpacked_struct_forces_update_their_gates() {
    const SRC: &str = r#"
module sub(input logic [3:0] d, output wire g, h); not(g, d[0]); and(h, d[1], d[2]); endmodule
module top;
  typedef struct { logic [3:0] a; logic b; } us_t;
  logic [3:0] v = 0; wire g, h, t; not(t, v[0]); sub u(v, g, h);
  us_t us = '{4'h1, 1'b0}; wire nb; not(nb, us.b);
  initial begin
    #1 force u.d = 4'hf; $display("T|1 %b %b %b", g, h, t);
    force us = '{4'h7, 1'b1}; $display("T|2 %b", nb);
    #1 release u.d; release us; us.b = 0;
    #1 $display("T|3 %b %b %b %b", g, h, t, nb);
    $finish;
  end
endmodule
"#;
    check(SRC, &["T|1 0 1 1", "T|2 0", "T|3 1 0 1 1"]);
}

/// The hold form, `force b[k] = b[k];` with an index that changes later, as
/// UPF retention writes it in a loop over an array: the force holds the
/// element, bit, part or member bit it picked. A force whose right-hand side
/// is another element (`force c[n] = c[m];`) follows `m`. §10.6.2 rules out
/// such targets, so these values follow xezim's reading; Icarus gives the
/// same for the packed forms with constant indices.
#[test]
fn force_of_its_own_target_holds_what_it_picked() {
    const SRC: &str = r#"
module top;
  typedef struct packed { logic [3:0] f; logic [3:0] g; } s_t;
  logic [3:0] ar [0:3];
  logic [3:0] b [0:2];
  logic [3:0] c [0:2];
  logic [7:0] v, p;
  s_t s;
  longint i0;
  int k, j, m, n;
  // The hold loop UPF retention writes: elements 1 and 2 held.
  initial begin
    ar[0] = 1; ar[1] = 2; ar[2] = 3; ar[3] = 4;
    #1 for (i0 = 0; i0 <= 3; i0 = i0 + 1) if (i0 == 1 || i0 == 2) force ar[i0] = ar[i0];
    $display("T|1 %0d %0d %0d %0d i0=%0d", ar[0], ar[1], ar[2], ar[3], i0);
    i0 = 0;
    #1 $display("T|2 %0d %0d %0d %0d", ar[0], ar[1], ar[2], ar[3]);
    ar[0] = 9; ar[1] = 9; ar[2] = 9; ar[3] = 9;
    #1 $display("T|3 %0d %0d %0d %0d", ar[0], ar[1], ar[2], ar[3]);
    for (i0 = 0; i0 <= 3; i0 = i0 + 1) if (i0 == 1) release ar[i0];
    #1 $display("T|4 %0d %0d %0d %0d", ar[0], ar[1], ar[2], ar[3]);
    ar[1] = 7; ar[2] = 7;
    #1 $display("T|5 %0d %0d %0d %0d", ar[0], ar[1], ar[2], ar[3]);
  end
  // An element, a bit, a part-select and a member bit, each held, then the index moves.
  initial begin
    b[0] = 1; b[1] = 2; b[2] = 4; v = 8'h01; p = 8'h12; s = 8'h20; k = 0; j = 0;
    #10 force b[k] = b[k]; force v[k] = v[k]; force p[j +: 4] = p[j +: 4]; force s.f[k + 1] = s.f[k + 1];
    #1 k = 2; j = 4;
    #1 $display("T|6 %0d %0d %0d %h %h %h", b[0], b[1], b[2], v, p, s);
    b[0] = 8; b[2] = 5; v = 8'h00; p = 8'hff; s = 8'h00;
    #1 $display("T|7 %0d %0d %0d %h %h %h", b[0], b[1], b[2], v, p, s);
    release b[k]; release v[k]; release p[j +: 4]; release s.f[k + 1];
    #1 $display("T|8 %0d %0d %0d %h %h %h", b[0], b[1], b[2], v, p, s);
    k = 0; j = 0;
    release b[k]; release v[k]; release p[j +: 4]; release s.f[k + 1];
    b[0] = 6; v = 8'h00; p = 8'hff; s = 8'h00;
    #1 $display("T|9 %0d %0d %0d %h %h %h", b[0], b[1], b[2], v, p, s);
  end
  // Another element on the right: the force follows m.
  initial begin
    c[0] = 1; c[1] = 2; c[2] = 3; n = 0; m = 1;
    #20 force c[n] = c[m];
    #1 $display("T|10 %0d %0d %0d", c[0], c[1], c[2]);
    m = 2;
    #1 $display("T|11 %0d %0d %0d", c[0], c[1], c[2]);
    c[2] = 7;
    #1 $display("T|12 %0d %0d %0d", c[0], c[1], c[2]);
    n = 1; c[1] = 5;
    #1 $display("T|13 %0d %0d %0d", c[0], c[1], c[2]);
    release c[0];
    c[0] = 0;
    #1 $display("T|14 %0d %0d %0d", c[0], c[1], c[2]);
  end
endmodule
"#;
    check(
        SRC,
        &[
            "T|1 1 2 3 4 i0=4",
            "T|2 1 2 3 4",
            "T|3 9 2 3 9",
            "T|4 9 2 3 9",
            "T|5 9 7 3 9",
            "T|6 1 2 4 01 12 20",
            "T|7 1 2 5 01 f2 20",
            "T|8 1 2 5 01 f2 20",
            "T|9 6 2 5 00 ff 00",
            "T|10 2 2 3",
            "T|11 3 2 3",
            "T|12 7 2 7",
            "T|13 7 5 7",
            "T|14 0 5 7",
        ],
    );
}

/// §10.6.2: a forcing expression is evaluated again whenever an operand
/// changes, also when the operand is another bit of the signal it forces:
/// `force w[0] = w[1];` on a net, a variable, an `always_comb` variable and
/// a flop, a second piece that reads the first's bit (`force w[2] =
/// ~w[0];`) and a release of the first. Each settles on the signal's new
/// value. A piece that does not read its signal runs its call no more often
/// (T|10 to T|13), and one that reads its own bit (`force z[0] = ~z[0];`)
/// stops. Values from the LRM: Icarus evaluates such an expression once.
#[test]
fn part_force_reading_its_own_signal_follows_its_new_value() {
    const SRC: &str = r#"
module top;
  logic [3:0] d = 4'b0010, e = 4'b0101; wire [3:0] w; assign w = d; logic [3:0] v; logic [3:0] c; always_comb c = d ^ e; logic [1:0] k = 0; int calls = 0;
  reg clk = 0; logic [3:0] q = 0; always @(posedge clk) q <= d;
  function automatic logic f(input logic x); calls++; return ~x; endfunction
  wire [3:0] w2, w3; assign w2 = d; assign w3 = d;
  wire [1:0] z; assign z = 2'b10;
  initial begin
    v = 4'b0010; #1;
    // a part force that reads other bits of its own signal
    force w[0] = w[1]; force v[0] = v[1]; force c[0] = c[1]; force q[0] = q[1];
    #1 $display("T|1 %b %b %b %b", w, v, c, q);
    d = 4'b0100; v = 4'b0100; clk = 1; #1 $display("T|2 %b %b %b %b", w, v, c, q);
    d = 4'b1011; v = 4'b1011; clk = 0; #1 clk = 1; #1 $display("T|3 %b %b %b %b", w, v, c, q);
    // two pieces, one reading the other's bit
    force w[2] = ~w[0]; force v[2] = ~v[0]; #1 $display("T|4 %b %b", w, v);
    d = 4'b0000; v = 4'b0000; #1 $display("T|5 %b %b", w, v);
    d = 4'b0010; v = 4'b0010; #1 $display("T|6 %b %b", w, v);
    release w[0]; release v[0]; #1 $display("T|7 %b %b", w, v);
    d = 4'b0001; v = 4'b0001; #1 $display("T|8 %b %b", w, v);
    release w; release v; release c; release q; #1 $display("T|9 %b %b %b %b", w, v, c, q);
    // an input that changes back and forth in one step, and an unrelated force of the same net
    force w2[1:0] = {e[0], f(e[1])}; #1 $display("T|10 %b calls %0d", w2, calls);
    e[1] = 1; #1 $display("T|11 %b calls %0d", w2, calls);
    force w2[3] = 1'b1; #1 $display("T|12 %b calls %0d", w2, calls);
    d = 4'b0111; #1 $display("T|13 %b calls %0d", w2, calls);
    release w2[0]; #1 $display("T|14 %b", w2); e = 4'b1010; #1 $display("T|15 %b", w2);
    // a whole force, then part forces over it, then its input changes
    force w3 = e; force w3[1] = d[0]; #1 $display("T|16 %b", w3); e = 4'b0110; #1 $display("T|17 %b", w3); d = 4'b0000; #1 $display("T|18 %b", w3);
    release w3[1]; #1 $display("T|19 %b", w3); e = 4'b1001; #1 $display("T|20 %b", w3); release w3; #1 $display("T|21 %b", w3);
    // a piece that reads its own bit: the refresh stops
    force z[0] = ~z[0]; #1 $display("T|22 %b", z[1]);
    $finish;
  end
endmodule
"#;
    check(
        SRC,
        &[
            "T|1 0011 0011 0111 0000",
            "T|2 0100 0100 0000 0100",
            "T|3 1011 1011 1111 1011",
            "T|4 1011 1011",
            "T|5 0100 0100",
            "T|6 0011 0011",
            "T|7 0110 0011",
            "T|8 0001 0001",
            "T|9 0001 0001 0100 1011",
            "T|10 0011 calls 1",
            "T|11 0010 calls 2",
            "T|12 1010 calls 2",
            "T|13 1110 calls 2",
            "T|14 1111",
            "T|15 1101",
            "T|16 1010",
            "T|17 0110",
            "T|18 0100",
            "T|19 0100",
            "T|20 1001",
            "T|21 0000",
            "T|22 1",
        ],
    );
}

/// §10.6.2: a forcing expression is evaluated again whenever an operand
/// changes, and only then: a part force that reads bits of the signal it
/// forces runs again when those bits change, not when its other bits do.
/// A function of another bit, on a net, a variable, a packed struct
/// member, a packed dimension and ascending and offset ranges, and with a
/// second read (`f4(n3[1]) ^ n3[2]`); a function whose value changes from
/// call to call; two pieces calling one function on each other's bits,
/// one of them released; a piece that reads the bits it forces, and one
/// that reads one of its own. Values from the LRM: Icarus evaluates such
/// an expression once.
#[test]
fn part_force_runs_again_only_when_the_bits_it_reads_change() {
    const SRC: &str = r#"
module top;
  typedef struct packed {
    logic [1:0] a;
    logic [1:0] b;
  } s_t;
  logic [3:0] d = 4'b0010, dh = 4'b0000, dk = 4'b0100;
  int c1 = 0, c2 = 0, c3 = 0, c4 = 0, c5 = 0, c6 = 0, c7 = 0, c8 = 0, c9 = 0;
  function automatic logic f1(input logic x); c1++; return x; endfunction
  function automatic logic [1:0] f2(input logic x); c2++; return c2[1:0]; endfunction
  function automatic logic f3(input logic x); c3++; return x; endfunction
  function automatic logic f4(input logic x); c4++; return x; endfunction
  function automatic logic f5(input logic x); c5++; return x; endfunction
  function automatic logic f6(input logic x); c6++; return x; endfunction
  function automatic logic f7(input logic x); c7++; return x; endfunction
  function automatic logic f8(input logic x); c8++; return x; endfunction
  function automatic logic f9(input logic x); c9++; return x; endfunction
  wire [3:0] w1 = d, w2 = d, n3 = d, n4 = d;
  logic [3:0] v = 4'b0010;
  wire s_t sn = d;
  wire [1:0][1:0] nm = d;
  wire [0:3] na = d;
  wire [7:4] no = d;
  wire [3:0] h = dh, k = dk;
  initial begin
    // A function of another bit: called again only when that bit changes.
    force w1[0] = f1(w1[1]);
    force v[0] = f3(v[1]);
    force n3[0] = f4(n3[1]) ^ n3[2];
    force sn.a[0] = f6(sn.b[1]);
    force nm[1][0] = f7(nm[0][1]);
    force na[3] = f8(na[2]);
    force no[4] = f9(no[5]);
    #1 $display("T|1 %b %b %b %b %b %b %b calls %0d %0d %0d %0d %0d %0d %0d", w1, v, n3, sn, nm, na, no, c1, c3, c4, c6, c7, c8, c9);
    d = 4'b1010;
    #1 $display("T|2 %b %b %b %b %b %b calls %0d %0d %0d %0d %0d %0d", w1, n3, sn, nm, na, no, c1, c4, c6, c7, c8, c9);
    d = 4'b1110;
    #1 $display("T|3 %b %b %b %b %b %b calls %0d %0d %0d %0d %0d %0d", w1, n3, sn, nm, na, no, c1, c4, c6, c7, c8, c9);
    d = 4'b1000;
    v = 4'b0000;
    #1 $display("T|4 %b %b %b %b %b %b %b calls %0d %0d %0d %0d %0d %0d %0d", w1, v, n3, sn, nm, na, no, c1, c3, c4, c6, c7, c8, c9);
    v = 4'b1000;
    #1 $display("T|5 %b calls %0d", v, c3);
    // A function whose value changes from call to call.
    force w2[1:0] = f2(w2[3]);
    #1 $display("T|6 %b calls %0d", w2, c2);
    d = 4'b0100;
    #1 $display("T|7 %b calls %0d", w2, c2);
    d = 4'b0110;
    #1 $display("T|8 %b calls %0d", w2, c2);
    // Two pieces on each other's bits.
    d = 4'b0010;
    #1 force n4[0] = f5(n4[1]);
    force n4[1] = f5(n4[0]);
    #1 $display("T|9 %b calls %0d", n4, c5);
    d = 4'b0000;
    #1 $display("T|10 %b calls %0d", n4, c5);
    release n4[0];
    #1 $display("T|11 %b calls %0d", n4, c5);
    // A piece that reads the bits it forces, and one of them its own.
    force h[3:1] = h[2:0];
    force k[1:0] = {k[0], k[2]};
    #1 $display("T|12 %b %b", h, k);
    dh = 4'b0001;
    dk = 4'b0000;
    #1 $display("T|13 %b %b", h, k);
    dh = 4'b1110;
    dk = 4'b0100;
    #1 $display("T|14 %b %b", h, k);
    $finish;
  end
endmodule
"#;
    check(
        SRC,
        &[
            "T|1 0011 0011 0011 0110 0110 0011 0011 calls 1 1 1 1 1 1 1",
            "T|2 1011 1011 1110 1110 1011 1011 calls 1 1 1 1 1 1",
            "T|3 1111 1110 1110 1110 1111 1111 calls 1 2 1 1 1 1",
            "T|4 1000 0000 1000 1000 1000 1000 1000 calls 2 2 3 2 2 2 2",
            "T|5 1000 calls 2",
            "T|6 1001 calls 1",
            "T|7 0110 calls 2",
            "T|8 0110 calls 2",
            "T|9 0011 calls 2",
            "T|10 0011 calls 2",
            "T|11 0000 calls 3",
            "T|12 0000 0111",
            "T|13 1111 0000",
            "T|14 0000 0111",
        ],
    );
}

/// §10.6.2: the bits a part force reads of the signal it forces. An enum
/// method of a member (`s.e.next()`, `s.e.name()`), on a variable, a packed
/// array element and a net, reads that member: storing it evaluates the
/// expression again. A read that resolves to no signal (`k.x`, a class
/// member) is not one of the signal, so the call beside it runs once per
/// change. A select's indices are taken at their values (a parameter, an
/// expression of one, a variable, a part-select bound), in a named argument
/// and under `inside` too: each function runs once per change of the bit it
/// reads, and a change of the variable index moves the bit. Values from the
/// LRM: Icarus evaluates such an expression once.
#[test]
fn part_force_reads_method_receivers_and_indices_at_their_values() {
    const SRC: &str = r#"
module top;
  typedef enum logic [2:0] {A = 0, B = 1, C = 3, D = 6} e_t;
  typedef struct packed {
    logic f;
    e_t e;
  } s_t;
  class K;
    int x = 0;
  endclass
  localparam P = 3;
  s_t s1 = 0, s2 = 0;
  s_t [1:0] ps = 0;
  logic [2:0] d = 0;
  wire s_t w;
  assign w = {1'b0, d};
  K k = new;
  logic [3:0] v = 0, dd = 4'b1000;
  int i = 3, n = 0;
  int c[6];
  function automatic logic cnt(input logic x); n++; return x; endfunction
  function automatic logic [1:0] f(input int j, input logic x); c[j]++; return c[j][1:0]; endfunction
  wire [3:0] w0 = dd, w1 = dd, w2 = dd, w3 = dd, w4 = dd, w5 = dd;
  initial begin
    foreach (c[j]) c[j] = 0;
    // An enum method of a member of the forced signal reads that member.
    force s1.f = (s1.e.next() == D);
    force s2.f = (s2.e.name() == "C");
    force ps[1].f = (ps[0].e.next() == D);
    force w.f = (w.e.next() == D);
    // A read that resolves to no signal is not one of the forced signal.
    force v[0] = cnt(k.x == 0) & v[1];
    // Indices taken at their values: a parameter, an expression of one, a
    // named argument, `inside`, a variable and a part-select.
    force w0[1:0] = f(0, w0[P]);
    force w1[1:0] = f(1, w1[P-1+1]);
    force w2[1:0] = f(.j(2), .x(w2[3]));
    force w3[1:0] = f(3, w3[3] inside {1'b1});
    force w4[1:0] = f(4, w4[i]);
    force w5[1:0] = f(5, w5[3:P]);
    #1 $display("T|1 %b %b %b %b %b n%0d", s1, s2, ps, w, v, n);
    for (int j = 0; j < 4; j++) begin
      s1.e = j[0] ? D : C;
      s2.e = s1.e;
      ps[0].e = s1.e;
      d = s1.e;
      v = j[0] ? 0 : 2;
      v[3] = j[1];
      #1 $display("T|%0d %b %b %b %b %b n%0d", j + 2, s1, s2, ps, w, v, n);
    end
    $display("T|6 %b %b %b %b %b %b c %0d %0d %0d %0d %0d %0d", w0, w1, w2, w3, w4, w5, c[0], c[1], c[2], c[3], c[4], c[5]);
    dd = 4'b1100;
    #1 $display("T|7 %b %b %b %b %b %b c %0d %0d %0d %0d %0d %0d", w0, w1, w2, w3, w4, w5, c[0], c[1], c[2], c[3], c[4], c[5]);
    dd = 4'b0100;
    #1 $display("T|8 %b %b %b %b %b %b c %0d %0d %0d %0d %0d %0d", w0, w1, w2, w3, w4, w5, c[0], c[1], c[2], c[3], c[4], c[5]);
    // The variable index moves to a bit that differs: the bits read move.
    i = 2;
    #1 $display("T|9 %b c%0d", w4, c[4]);
    dd = 4'b0000;
    #1 $display("T|10 %b c%0d", w4, c[4]);
    $finish;
  end
endmodule
"#;
    check(
        SRC,
        &[
            "T|1 0000 0000 00000000 0000 0000 n1",
            "T|2 1011 1011 10000011 1011 0011 n2",
            "T|3 0110 0110 00000110 0110 0000 n3",
            "T|4 1011 1011 10000011 1011 1011 n4",
            "T|5 0110 0110 00000110 0110 1000 n5",
            "T|6 1001 1001 1001 1001 1001 1001 c 1 1 1 1 1 1",
            "T|7 1101 1101 1101 1101 1101 1101 c 1 1 1 1 1 1",
            "T|8 0110 0110 0110 0110 0110 0110 c 2 2 2 2 2 2",
            "T|9 0111 c3",
            "T|10 0000 c4",
        ],
    );
}

/// §10.6.2, §11.5.1: what a part force reads of the signal it forces when
/// an index names no bit, and through the functions it calls. An index
/// that is x, or out of range, picks no bit: the function beside it runs
/// once when the force runs and once per change of the index, and then
/// once per change of the bit the index picks. A part-select partly out of
/// range reads its bits inside the range, not the signal's other bits. A
/// function that reads the signal in its body, also through a second
/// function, follows it. An index read from a class property is taken
/// again when the signal next changes. Values from the LRM: Icarus
/// evaluates such an expression once.
#[test]
fn part_force_reads_no_bit_at_a_missing_index_and_follows_function_bodies() {
    const SRC: &str = r#"
module top;
  class C;
    int k = 2;
  endclass
  C o = new;
  logic [3:0] d = 4'b1000, kl;
  int ko = 9, c = 0, g = 0, m = 0, n = 0;
  wire [3:0] wx = d, wo = d, wp = d, wb = d;
  logic [3:0] vb = 0;
  logic [7:0] e = 0, v = 0;
  wire [7:0] w = e;
  function automatic logic [1:0] f1(input logic x); c++; return c[1:0]; endfunction
  function automatic logic [1:0] f2(input logic x); g++; return g[1:0]; endfunction
  function automatic logic f3(input logic [3:0] x); m++; return ^x[1:0]; endfunction
  function automatic logic rb(); return vb[3]; endfunction
  function automatic logic hb(); n++; return rb(); endfunction
  function automatic logic body(); return wb[3]; endfunction
  initial begin
    // An index that is x or out of range picks no bit.
    force wx[1:0] = f1(wx[kl]);
    force wo[1:0] = f2(wo[ko]);
    // Bits 3:2 of `wp`: a change of bit 1 alone calls nothing.
    force wp[0] = f3(wp[5:2]);
    // Functions that read the forced signal in their bodies.
    force wb[0] = body();
    force vb[0] = hb();
    // An index on a class property.
    force w[0] = w[o.k];
    force v[0] = v[o.k];
    #1 $display("T|1 %b c%0d %b c%0d %b m%0d", wx, c, wo, g, wp, m);
    kl = 3; ko = 3;
    #1 $display("T|2 %b c%0d %b c%0d %b m%0d", wx, c, wo, g, wp, m);
    for (int t = 3; t < 9; t++) begin
      case (t)
        3: d = 4'b0100;
        4: d = 4'b1100;
        5: d = 4'b1110;
        6: d = 4'b0110;
        7: d = 4'b1010;
        default: d = 4'b0100;
      endcase
      vb = d;
      #1 $display("T|%0d %b c%0d %b c%0d %b m%0d %b %b", t, wx, c, wo, g, wp, m, wb, vb);
    end
    o.k = 3; e = 8'b0000_1000; v = e;
    #1 $display("T|9 %b %b", w, v);
    o.k = 2; e = 8'b0000_0110; v = e;
    #1 $display("T|10 %b %b", w, v);
    o.k = 4;
    #1;
    e = 8'b0001_1010; v = e;
    #1 $display("T|11 %b %b", w, v);
    e = 8'b0000_1010; v = e;
    #1 $display("T|12 %b %b", w, v);
    $finish;
  end
endmodule
"#;
    check(
        SRC,
        &[
            "T|1 1001 c1 1001 c1 1001 m1",
            "T|2 1010 c2 1010 c2 1001 m1",
            "T|3 0111 c3 0111 c3 0101 m2 0100 0100",
            "T|4 1100 c4 1100 c4 1100 m3 1101 1101",
            "T|5 1100 c4 1100 c4 1110 m3 1111 1111",
            "T|6 0101 c5 0101 c5 0111 m4 0110 0110",
            "T|7 1010 c6 1010 c6 1011 m5 1011 1011",
            "T|8 0111 c7 0111 c7 0101 m6 0100 0100",
            "T|9 00001001 00001001",
            "T|10 00000111 00000111",
            "T|11 00011011 00011011",
            "T|12 00001010 00001010",
        ],
    );
}

/// §10.6.1, §10.6.2: a force or procedural `assign` whose expression calls
/// a function that stores a variable, a local named like the signal forced
/// (`v`, `w`, `q`) or a module variable (`c = c + 1;`), ends: the store's
/// settle does not evaluate the override again before its value is taken.
/// The forced bits follow `e`, the others take the stores and the driver,
/// and `fc` runs once per change of `e`; a force and an `assign` armed
/// before it that read `c` take its new value in the same time step. It
/// overflowed the stack or hung, for a part force of a variable and of a
/// net, a whole force and an `assign`.
#[test]
fn override_whose_function_stores_a_variable_ends() {
    const SRC: &str = r#"
module top;
  logic [7:0] e = 0, v = 0, z = 0, y = 0, q = 0, g, h;
  wire [7:0] w = z;
  int c = 0;
  function automatic logic [1:0] fv(input logic x);
    logic [7:0] v;
    v = {8{x}};
    return {1'b0, v[3]};
  endfunction
  function automatic logic [1:0] fw(input logic x);
    logic [7:0] w;
    w = {8{x}};
    return {w[0], 1'b1};
  endfunction
  function automatic logic [1:0] fc(input logic x);
    c = c + 1;
    return {x, 1'b0};
  endfunction
  function automatic logic [1:0] fq(input logic x);
    logic [7:0] q;
    q = {8{x}};
    return {q[5], 1'b0};
  endfunction
  initial begin
    force g = c[7:0];
    assign h = c[7:0];
    force v[1:0] = fv(e[3]);
    force w[1:0] = fw(e[2]);
    force y = {6'b0, fc(e[1])};
    assign q = {fq(e[0]), 6'b0};
    for (int t = 1; t < 5; t++) begin
      case (t)
        1: e = 8'b0000_1000;
        2: e = 8'b0000_0111;
        3: e = 8'b1111_0010;
        default: e = 8'b0000_1101;
      endcase
      v = 8'b1010_1100 ^ e;
      z = ~e;
      $display("T|%0d g%0d h%0d", t, g, h);
      #1 $display("T|%0d %b %b %b %b c%0d", t, v, w, y, q, c);
    end
    $finish;
  end
endmodule
"#;
    check_ends(
        SRC,
        &[
            "T|1 g2 h2",
            "T|1 10100101 11110101 00000000 00000000 c2",
            "T|2 g3 h3",
            "T|2 10101000 11111011 00000010 10000000 c3",
            "T|3 g4 h4",
            "T|3 01011100 00001101 00000010 00000000 c4",
            "T|4 g5 h5",
            "T|4 10100001 11110011 00000000 10000000 c5",
        ],
    );
}

/// §10.6.2, §11.5.1: a part force's read of an index outside a packed
/// array's dimension (`p[k][3]`), an unpacked array's (`a[k][3]`) or a
/// member's range (`s.hi[k]`), with `k` 9, picks no bit, and the function
/// runs once at the force and not at the stores after it. Once `k` is 2 it
/// reads the bit `k` picks. A part-select partly outside the inner
/// dimension or a member's range (`p[3][5:2]`, `r.hi[5:2]`) reads the bits
/// inside it: the function runs when those change. Each function ran 4
/// times or more at the force and again at each store, and the counts in
/// its value showed the calls.
#[test]
fn part_force_reads_no_bit_outside_an_array_or_member_dimension() {
    const SRC: &str = r#"
module top;
  logic [3:0] k = 9;
  logic [3:0][3:0] p = 0;
  logic [3:0] a [4];
  struct packed {
    logic [3:0] hi;
    logic [3:0] lo;
  } s = 0, r = 0;
  int cp = 0, ca = 0, cs = 0, cq = 0, cr = 0;
  function automatic logic [1:0] fp(input logic x); cp++; return {cp[0], x}; endfunction
  function automatic logic [1:0] fa(input logic x); ca++; return {ca[0], x}; endfunction
  function automatic logic [1:0] fs(input logic x); cs++; return {cs[0], x}; endfunction
  function automatic logic [1:0] fq(input logic [3:0] x); cq++; return x[1:0]; endfunction
  function automatic logic [1:0] fr(input logic [3:0] x); cr++; return x[1:0]; endfunction
  initial begin
    a = '{0, 0, 0, 0};
    force p[1][1:0] = fp(p[k][3]);
    force a[1][1:0] = fa(a[k][3]);
    force s.lo[1:0] = fs(s.hi[k]);
    force p[0][1:0] = fq(p[3][5:2]);
    force r.lo[1:0] = fr(r.hi[5:2]);
    #1 $display("T|1 c %0d %0d %0d %0d %0d", cp, ca, cs, cq, cr);
    p = 16'h4321; a[1] = 4'h5; s = 8'h78; r = 8'h4f;
    #1 $display("T|2 %h %h %h %h c %0d %0d %0d %0d %0d", p, a[1], s, r, cp, ca, cs, cq, cr);
    p = 16'h7654; a[1] = 4'ha; s = 8'h87; r = 8'h7f;
    #1 $display("T|3 %h %h %h %h c %0d %0d %0d %0d %0d", p, a[1], s, r, cp, ca, cs, cq, cr);
    k = 2;
    #1 $display("T|4 %h %h %h %h c %0d %0d %0d %0d %0d", p, a[1], s, r, cp, ca, cs, cq, cr);
    p = 16'hc8a1; a[2] = 4'h8; s = 8'h47; r = 8'hc0;
    #1 $display("T|5 %h %h %h %h c %0d %0d %0d %0d %0d", p, a[1], s, r, cp, ca, cs, cq, cr);
    $finish;
  end
endmodule
"#;
    check(
        SRC,
        &[
            "T|1 c 1 1 1 1 1",
            "T|2 43X1 X 7X 4d c 1 1 1 2 2",
            "T|3 76X5 X 8X 7d c 1 1 1 2 2",
            "T|4 7645 8 84 7d c 2 2 2 2 2",
            "T|5 c8b3 b 47 c3 c 3 3 3 3 3",
        ],
    );
}

/// A part force of a member of an unpacked struct that a force holds whole
/// replaces that force on its own bits only, and its release leaves the
/// other bits forced.
#[test]
fn part_force_inside_a_forced_unpacked_struct() {
    const SRC: &str = r#"
module top;
  typedef struct { logic [7:0] a, b; } s_t;
  s_t s;
  initial begin
    s = '{8'h00, 8'h00};
    force s = '{8'ha5, 8'h3c};
    force s.a[0] = 1'b0;
    s.a = 8'h01; s.b = 8'h02;
    #1 $display("T|1 %h %h", s.a, s.b);
    release s.a[0];
    s.a = 8'h03;
    #1 $display("T|2 %h %h", s.a, s.b);
    release s;
    s.a = 8'h04; s.b = 8'h05;
    #1 $display("T|3 %h %h", s.a, s.b);
    $finish;
  end
endmodule
"#;
    check(SRC, &["T|1 a4 3c", "T|2 a5 3c", "T|3 04 05"]);
}
