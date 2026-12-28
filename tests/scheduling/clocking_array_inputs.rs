//! IEEE 1800-2017 §7.4, §14.3, §14.13: every element of an unpacked array
//! input of a clocking block is sampled at the clocking event, so an event,
//! a wait or a combinational read of one follows the sample. They followed
//! the raw element. A path that starts at the top module or `$root` names the
//! same sample (§23.6).

/// The lines starting with `T|` that `src` prints.
fn t_lines(src: &str) -> Vec<String> {
    let sim = xezim::simulate(src, 100_000).expect("simulate");
    (sim.output.iter())
        .filter_map(|o| o.message.strip_prefix("T|"))
        .map(|l| l.trim_end().to_string())
        .collect()
}

/// `v[1]`, bit 1 of `w[1]` and `st[1].x` are sampled as 0, 1, 0 and 1 at 5,
/// 15, 35 and 55, here and in the interface `i`.
fn check(body: &str, want: &str) {
    let data = "logic v[2] = '{0, 0}; logic [3:0] w[2] = '{0, 0}; \
                logic m[2][2] = '{'{0, 0}, '{0, 0}}; pair st[2] = '{0, 0}; logic a = 0; \
                clocking cb @(posedge clk); input v, w, m, st, a; endclocking \
                initial #12 forever begin v[1] = !v[1]; w[1][1] = !w[1][1]; \
                m[1][0] = !m[1][0]; st[1].x = !st[1].x; a = !a; #20; end";
    let src = format!(
        r#"`timescale 1ns/1ns
typedef struct packed {{logic x; logic y;}} pair;
interface ifc(input bit clk); {data} endinterface
class drv;
  virtual ifc vif; string s = ""; int ix = 1;
  task pos; forever begin @(posedge vif.cb.v[ix]); s = {{s, $sformatf(" %0d", $time)}}; end endtask
  task hold; wait (vif.cb.v[1]); s = {{s, $sformatf(" %0d", $time)}}; endtask
endclass
module top;
  bit clk; always #5 clk = !clk;
  {data}
  ifc i(clk);
  string s = ""; int ix = 1; drv d = new;
  initial d.vif = i;
  {body}
  initial begin #70 $display("T|%s", s == "" ? d.s : s); $finish; end
endmodule
"#,
        body = body.replace("NOTE", "s = {s, $sformatf(\" %0d\", $time)}")
    );
    assert_eq!(t_lines(&src), [format!(" {want}")], "{src}");
}

#[test]
fn events_on_an_element_of_an_array_input() {
    for (body, want) in [
        ("initial forever @(posedge cb.v[1]) NOTE;", "15 55"),
        ("initial forever @(negedge cb.v[1]) NOTE;", "5 35"),
        ("always @(posedge cb.v[1]) NOTE;", "15 55"),
        ("always @(posedge i.cb.v[1]) NOTE;", "15 55"),
        ("initial #7 forever @(cb.v[1]) NOTE;", "15 35 55"),
        ("initial #7 forever @(posedge cb.v[ix]) NOTE;", "15 55"),
        ("initial #7 forever @(cb.w[1]) NOTE;", "15 35 55"),
        ("initial #7 forever @(posedge cb.w[1][1]) NOTE;", "15 55"),
        ("initial #7 forever @(cb.w[1][3:1]) NOTE;", "15 35 55"),
        ("initial #7 forever @(posedge cb.w[1][0]) NOTE; initial #20 NOTE;", "20"),
        ("initial #7 forever @(posedge cb.m[1][0]) NOTE;", "15 55"),
        ("initial #7 forever @(posedge cb.st[1].x) NOTE;", "15 55"),
        ("initial #7 forever @(cb.v[1] ^ cb.v[0]) NOTE;", "15 35 55"),
        ("initial fork d.pos; join_none", "15 55"),
        // The raw element is not affected.
        ("initial #7 forever @(posedge v[1]) NOTE;", "12 52"),
    ] {
        check(body, want);
    }
}

#[test]
fn reads_of_an_element_of_an_array_input() {
    for (body, want) in [
        ("initial begin wait (cb.v[1]); NOTE; wait (!cb.v[1]); NOTE; end", "15 35"),
        ("initial begin wait (i.cb.w[1] == 2); NOTE; end", "15"),
        ("initial fork d.hold; join_none", "15"),
        ("logic y; always_comb y = cb.v[1]; always @(posedge y) NOTE;", "15 55"),
        ("wire y = cb.v[1] & i.cb.v[ix]; always @(posedge y) NOTE;", "15 55"),
        ("logic y; always @* y = cb.st[1].x; always @(posedge y) NOTE;", "15 55"),
        ("initial #13 if (v[1] && !cb.v[1] && !cb.st[1].x && !cb.w[1][1]) NOTE;", "13"),
        ("initial #3 if (cb.v[1] === 1'bx) NOTE;", "3"),
        ("assert property (@(posedge cb.v[1]) 1) NOTE;", "15 55"),
    ] {
        check(body, want);
    }
}

#[test]
fn a_path_from_the_top_module() {
    for path in ["top.i.cb.a", "$root.top.i.cb.a", "top.cb.a", "$root.top.cb.a", "top.i.cb.v[1]"] {
        for (body, want) in [
            (format!("initial forever @(posedge {path}) NOTE;"), "15 55"),
            (format!("always @(negedge {path}) NOTE;"), "5 35"),
            (format!("initial begin wait ({path}); NOTE; end"), "15"),
            (format!("wire y = {path}; always @(posedge y) NOTE;"), "15 55"),
            (format!("initial #13 if ({path} === 0) NOTE;"), "13"),
        ] {
            check(&body, want);
        }
    }
    check("initial forever begin @(top.i.cb); NOTE; end", "5 15 25 35 45 55 65");
}
