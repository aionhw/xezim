/* Drive t38rw.clk (10 ns period) and t38rw.rst_n the way cocotb does by
   default: every 5 ns, from a cbReadWriteSynch callback, with a zero-delay
   vpiInertialDelay deposit. Reset is asserted at step 4 and released at 8. */
#include <string.h>
#include "vpi_user.h"

static int step;

static void put(const char *name, int v) {
  s_vpi_value val;
  s_vpi_time t0 = {vpiSimTime, 0, 0, 0.0};
  val.format = vpiScalarVal;
  val.value.scalar = v ? vpi1 : vpi0;
  vpiHandle h = vpi_handle_by_name((PLI_BYTE8 *)name, NULL);
  vpi_put_value(h, &val, &t0, vpiInertialDelay);
  vpi_free_object(h);
}

static void show(const char *when) {
  s_vpi_value v;
  v.format = vpiBinStrVal;
  vpiHandle h = vpi_handle_by_name((PLI_BYTE8 *)"t38rw.q", NULL);
  vpi_get_value(h, &v);
  vpi_printf("T|38.34|%s q=%s\n", when, v.value.str);
  vpi_free_object(h);
}

static PLI_INT32 rw(p_cb_data d);

static PLI_INT32 tick(p_cb_data d) {
  s_cb_data cb;
  s_vpi_time t = {vpiSimTime, 0, 0, 0.0};
  (void)d;
  memset(&cb, 0, sizeof cb);
  cb.reason = cbReadWriteSynch;
  cb.cb_rtn = rw;
  cb.time = &t;
  vpi_free_object(vpi_register_cb(&cb));
  return 0;
}

static void arm(void) {
  s_cb_data cb;
  s_vpi_time t = {vpiSimTime, 0, 5, 0.0};
  memset(&cb, 0, sizeof cb);
  cb.reason = cbAfterDelay;
  cb.cb_rtn = tick;
  cb.time = &t;
  vpi_free_object(vpi_register_cb(&cb));
}

static PLI_INT32 rw(p_cb_data d) {
  (void)d;
  if (step == 6) show("in reset");
  if (step == 12) {
    show("after release");
    vpi_control(vpiFinish, 0);
    return 0;
  }
  put("t38rw.clk", step & 1);
  if (step == 0) put("t38rw.rst_n", 1);
  if (step == 4) put("t38rw.rst_n", 0);
  if (step == 8) put("t38rw.rst_n", 1);
  step++;
  arm();
  return 0;
}

static PLI_INT32 start(p_cb_data d) {
  (void)d;
  arm();
  return 0;
}

static void reg(void) {
  s_cb_data cb;
  memset(&cb, 0, sizeof cb);
  cb.reason = cbStartOfSimulation;
  cb.cb_rtn = start;
  vpi_register_cb(&cb);
}

void (*vlog_startup_routines[])(void) = {reg, 0};
