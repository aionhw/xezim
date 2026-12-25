//! §38.36.1 cbStartOfThread / cbEndOfThread, the `vpiThread` handles they
//! pass (§37.44), and the assertion system callbacks of §39.4.1.

use super::vpi_callbacks::{lines_with, run};

const THREAD_C: &str = r#"
#include <string.h>
#include "vpi_user.h"
#include "sv_vpi_user.h"

static vpiHandle seen[16];
static int nseen;

static int number(vpiHandle h) {
    int i;
    for (i = 0; i < nseen; i++)
        if (vpi_compare_objects(seen[i], h)) return i;
    return -1;
}

static PLI_INT32 on_one(p_cb_data cb) {
    vpi_printf("TH one ends t=%u\n", cb->time->low);
    return 0;
}

static PLI_INT32 on_thread(p_cb_data cb) {
    vpiHandle parent = vpi_handle(vpiParent, cb->obj);
    if (cb->reason == cbStartOfThread) {
        s_cb_data one;
        seen[nseen++] = cb->obj;
        if (nseen == 3) {
            memset(&one, 0, sizeof one);
            one.reason = cbEndOfThread;
            one.cb_rtn = on_one;
            one.obj = cb->obj;
            if (!vpi_register_cb(&one)) vpi_printf("TH refused\n");
        }
    }
    vpi_printf("TH %s t=%u n=%d parent=%d type=%s\n",
               cb->reason == cbStartOfThread ? "start" : "end", cb->time->low,
               number(cb->obj), parent ? number(parent) : -1,
               vpi_get_str(vpiType, cb->obj));
    return 0;
}

static void boot(void) {
    s_cb_data cb;
    memset(&cb, 0, sizeof cb);
    cb.cb_rtn = on_thread;
    cb.reason = cbStartOfThread;
    vpi_register_cb(&cb);
    cb.reason = cbEndOfThread;
    vpi_register_cb(&cb);
}
void (*vlog_startup_routines[])(void) = {boot, 0};
"#;

#[test]
fn fork_branches_start_and_end_as_threads() {
    let sv = r#"
module top;
  initial begin
    #1;
    fork
      #2;
      #4;
    join
    fork : late
      #100;
    join_none
    #1 disable fork;
    #1 $display("done");
    #1 $finish;
  end
endmodule
"#;
    let (out, ok) = run("threads", THREAD_C, sv, &[]);
    assert!(ok, "{out}");
    let want = [
        "TH start t=0 n=0 parent=-1 type=vpiThread",
        "TH start t=1 n=1 parent=0 type=vpiThread",
        "TH start t=1 n=2 parent=0 type=vpiThread",
        "TH end t=3 n=1 parent=0 type=vpiThread",
        "TH end t=5 n=2 parent=0 type=vpiThread",
        "TH one ends t=5",
        "TH start t=5 n=3 parent=0 type=vpiThread",
        "TH end t=6 n=3 parent=0 type=vpiThread",
        // `$finish` is the last statement of the `initial` thread.
        "TH end t=8 n=0 parent=-1 type=vpiThread",
    ];
    assert_eq!(lines_with(&out, &["TH "]), want, "{out}");
}

const ASSERT_C: &str = r#"
#include <string.h>
#include "vpi_user.h"
#include "sv_vpi_user.h"

static const int reasons[] = {
    cbAssertionSysInitialized, cbAssertionSysOn, cbAssertionSysOff,
    cbAssertionSysKill, cbAssertionSysEnd, cbAssertionSysReset,
    cbAssertionSysLock, cbAssertionSysUnlock,
    cbAssertionSysEnablePassAction, cbAssertionSysEnableFailAction,
    cbAssertionSysDisablePassAction, cbAssertionSysDisableFailAction,
    cbAssertionSysEnableNonvacuousAction, cbAssertionSysDisableVacuousAction,
    cbStartOfSimulation, 0};
static const char *const names[] = {
    "Initialized", "On", "Off", "Kill", "End", "Reset", "Lock", "Unlock",
    "PassOn", "FailOn", "PassOff", "FailOff", "NonvacuousOn", "VacuousOff",
    "StartOfSimulation"};

static PLI_INT32 on_sys(p_cb_data cb) {
    int i;
    for (i = 0; reasons[i] != cb->reason; i++) {}
    vpi_printf("SYS %s t=%u ud=%d\n", names[i], cb->time->low,
               cb->user_data == (PLI_BYTE8 *)&reasons[i]);
    return 0;
}

static PLI_INT32 control(PLI_BYTE8 *op) {
    vpi_control((PLI_INT32)(long)op);
    return 0;
}

static void boot(void) {
    s_cb_data cb;
    s_vpi_systf_data tf;
    int i;
    memset(&cb, 0, sizeof cb);
    cb.cb_rtn = on_sys;
    for (i = 0; reasons[i]; i++) {
        cb.reason = reasons[i];
        cb.user_data = (PLI_BYTE8 *)&reasons[i];
        if (!vpi_register_cb(&cb)) vpi_printf("SYS refused %s\n", names[i]);
    }
    memset(&tf, 0, sizeof tf);
    tf.type = vpiSysTask;
    tf.calltf = control;
    tf.tfname = "$sys_reset";
    tf.user_data = (PLI_BYTE8 *)(long)vpiAssertionSysReset;
    vpi_register_systf(&tf);
    tf.tfname = "$sys_end";
    tf.user_data = (PLI_BYTE8 *)(long)vpiAssertionSysEnd;
    vpi_register_systf(&tf);
}
void (*vlog_startup_routines[])(void) = {boot, 0};
"#;

/// Table 20-8: a control task without a scope list reports to the system
/// callbacks; one with a list does not.
#[test]
fn assertion_control_tasks_reach_the_system_callbacks() {
    let sv = r#"
module top;
  reg clk = 0;
  always #5 clk = ~clk;
  a1: assert property (@(posedge clk) 1'b1);
  initial begin
    #1 $assertoff;
    #1 $asserton;
    #1 $assertkill;
    #1 $assertoff(0, top.a1);
    #1 $assertcontrol(1);
    #1 $assertcontrol(2);
    #1 $assertpasson;
    #1 $assertpassoff;
    #1 $assertfailon;
    #1 $assertfailoff;
    #1 $assertnonvacuouson;
    #1 $assertvacuousoff;
    #1 $sys_reset;
    #1 $finish;
  end
endmodule
"#;
    let (out, ok) = run("assertsys", ASSERT_C, sv, &[]);
    assert!(ok, "{out}");
    let want = [
        "SYS Initialized t=0 ud=1",
        "SYS On t=0 ud=1",
        "SYS StartOfSimulation t=0 ud=1",
        "SYS Off t=1 ud=1",
        "SYS On t=2 ud=1",
        "SYS Kill t=3 ud=1",
        "SYS Lock t=5 ud=1",
        "SYS Unlock t=6 ud=1",
        "SYS PassOn t=7 ud=1",
        "SYS PassOff t=8 ud=1",
        "SYS FailOn t=9 ud=1",
        "SYS FailOff t=10 ud=1",
        "SYS NonvacuousOn t=11 ud=1",
        "SYS VacuousOff t=12 ud=1",
        "SYS Reset t=13 ud=1",
        "SYS End t=14 ud=1",
    ];
    assert_eq!(lines_with(&out, &["SYS "]), want, "{out}");
}

/// vpiAssertionSysEnd: one End, and nothing after it.
#[test]
fn no_system_callback_follows_the_end() {
    let sv = r#"
module top;
  initial begin
    #1 $sys_end;
    #1 $assertoff;
    #1 $finish;
  end
endmodule
"#;
    let (out, ok) = run("assertsysend", ASSERT_C, sv, &[]);
    assert!(ok, "{out}");
    let want = [
        "SYS Initialized t=0 ud=1",
        "SYS On t=0 ud=1",
        "SYS StartOfSimulation t=0 ud=1",
        "SYS End t=1 ud=1",
    ];
    assert_eq!(lines_with(&out, &["SYS "]), want, "{out}");
}
