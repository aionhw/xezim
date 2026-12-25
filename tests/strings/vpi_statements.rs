//! IEEE 1800-2023 §37.60: statement handles of processes, blocks, loops and
//! conditions, and `cbStmt` on one statement (§38.36.1.1).
use super::vpi_callbacks::{lines_with, run};

const WALK: &str = r#"
#include <stdio.h>
#include <string.h>
#include "vpi_user.h"

static void show(vpiHandle s, int depth) {
    vpiHandle it, k;
    if (!s) return;
    vpi_printf("W %*s%s:%d\n", depth, "", vpi_get_str(vpiType, s), vpi_get(vpiLineNo, s));
    if ((it = vpi_iterate(vpiStmt, s)) != NULL) {
        while ((k = vpi_scan(it)) != NULL) show(k, depth + 1);
        return;
    }
    show(vpi_handle(vpiStmt, s), depth + 1);
    show(vpi_handle(vpiElseStmt, s), depth + 1);
}

static PLI_INT32 start(p_cb_data cb) {
    vpiHandle it = vpi_iterate(vpiProcess, vpi_handle_by_name("top", NULL)), p;
    while ((p = vpi_scan(it)) != NULL) show(vpi_handle(vpiStmt, p), 0);
    return 0;
}

static void boot(void) {
    s_cb_data cb;
    memset(&cb, 0, sizeof cb);
    cb.reason = cbStartOfSimulation;
    cb.cb_rtn = start;
    vpi_register_cb(&cb);
}
void (*vlog_startup_routines[])(void) = {boot, 0};
"#;

const WALK_SV: &str = "\
module top;
  logic clk = 0;
  int x;
  initial begin
    int i;
    x = 1;
    if (x == 1) x = 2; else $display(\"no\");
    #1 x = 3;
    begin : named
      while (x < 5) x++;
      fork
        #1;
        @(posedge clk) x = 9;
      join_any
    end
    case (x)
      1: x = 0;
      default: ;
    endcase
  end
  always #5 clk = ~clk;
  initial #20 $finish;
endmodule
";

#[test]
fn statements_are_reached_from_their_process() {
    let (out, ok) = run("stmt_walk", WALK, WALK_SV, &[]);
    assert!(ok, "{out}");
    let want = [
        "W vpiBegin:4",
        "W  vpiAssignment:6",
        "W  vpiIfElse:7",
        "W   vpiAssignment:7",
        "W   vpiSysTaskCall:7",
        "W  vpiDelayControl:8",
        "W   vpiAssignment:8",
        "W  vpiNamedBegin:9",
        "W   vpiWhile:10",
        "W    vpiAssignment:10",
        "W   vpiFork:11",
        "W    vpiDelayControl:12",
        "W     vpiNullStmt:12",
        "W    vpiEventControl:13",
        "W     vpiAssignment:13",
        "W  vpiCase:16",
        "W   vpiAssignment:17",
        "W   vpiNullStmt:18",
        "W vpiDelayControl:21",
        "W  vpiAssignment:21",
        "W vpiDelayControl:22",
        "W  vpiSysTaskCall:22",
    ];
    assert_eq!(lines_with(&out, &["W "]), want, "{out}");
}

const CB: &str = r#"
#include <stdio.h>
#include <string.h>
#include "vpi_user.h"

static int get_x(void) {
    s_vpi_value v;
    v.format = vpiIntVal;
    vpi_get_value(vpi_handle_by_name("top.x", NULL), &v);
    return (int)v.value.integer;
}

static PLI_INT32 on_stmt(p_cb_data cb) {
    vpi_printf("S %s %s:%d t=%u x=%d\n", cb->user_data, vpi_get_str(vpiType, cb->obj),
               vpi_get(vpiLineNo, cb->obj), cb->time->low, get_x());
    return 0;
}

static void watch(vpiHandle s, const char *tag) {
    static s_vpi_time tm = {vpiSimTime, 0, 0, 0};
    s_cb_data d;
    memset(&d, 0, sizeof d);
    d.reason = cbStmt;
    d.cb_rtn = on_stmt;
    d.obj = s;
    d.time = &tm;
    d.user_data = (PLI_BYTE8 *)tag;
    if (!vpi_register_cb(&d)) vpi_printf("S %s refused\n", tag);
}

/* The process of `scope`, its block, and the block's statement at `line`. */
static vpiHandle block_of(const char *scope) {
    vpiHandle it = vpi_iterate(vpiProcess, vpi_handle_by_name((PLI_BYTE8 *)scope, NULL));
    vpiHandle p = it ? vpi_scan(it) : NULL;
    return p ? vpi_handle(vpiStmt, p) : NULL;
}

static vpiHandle at_line(vpiHandle block, int line) {
    vpiHandle it = vpi_iterate(vpiStmt, block), s;
    while (it && (s = vpi_scan(it)) != NULL)
        if (vpi_get(vpiLineNo, s) == line) return s;
    return NULL;
}

static PLI_INT32 start(p_cb_data cb) {
    vpiHandle b = block_of("top");
    watch(b, "block");
    watch(at_line(b, 8), "assign");
    watch(at_line(b, 9), "loop");
    watch(vpi_handle(vpiStmt, at_line(b, 9)), "body");
    watch(at_line(b, 10), "delay");
    watch(vpi_handle(vpiStmt, at_line(b, 10)), "after");
    watch(at_line(block_of("top.u1"), 3), "u1");
    return 0;
}

static void boot(void) {
    s_cb_data cb;
    memset(&cb, 0, sizeof cb);
    cb.reason = cbStartOfSimulation;
    cb.cb_rtn = start;
    vpi_register_cb(&cb);
}
void (*vlog_startup_routines[])(void) = {boot, 0};
"#;

const CB_SV: &str = "\
module sub #(int N = 0);
  initial begin #N;
    $display(\"S sub %0d\", N);
  end
endmodule
module top;
  int x; sub #(3) u0(); sub #(4) u1(); initial begin
    x = 1;
    while (x < 3) x = x + 1;
    #2 x = 7;
    x = 8;
  end
endmodule
";

#[test]
fn a_statement_callback_fires_for_its_statement_only() {
    let (out, ok) = run("stmt_one", CB, CB_SV, &[]);
    assert!(ok, "{out}");
    let want = [
        "S block vpiBegin:7 t=0 x=0",
        "S assign vpiAssignment:8 t=0 x=0",
        "S loop vpiWhile:9 t=0 x=1",
        "S body vpiAssignment:9 t=0 x=1",
        "S body vpiAssignment:9 t=0 x=2",
        "S delay vpiDelayControl:10 t=0 x=3",
        "S after vpiAssignment:10 t=2 x=3",
        "S sub 3",
        "S u1 vpiSysTaskCall:3 t=4 x=8",
        "S sub 4",
    ];
    assert_eq!(lines_with(&out, &["S "]), want, "{out}");
}
