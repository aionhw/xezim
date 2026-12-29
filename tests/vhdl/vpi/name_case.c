/* Looks names up at 1 ns: those of the VHDL entity match in any case, those
 * of the SystemVerilog module only as declared. The entity is also run as the
 * top. */
#include <stdio.h>
#include "vpi_user.h"

static void show(const char *name) {
  vpiHandle h = vpi_handle_by_name((PLI_BYTE8 *)name, NULL);
  if (!h) { vpi_printf("vpi: no %s\n", name); return; }
  s_vpi_value v = {vpiBinStrVal};
  vpi_get_value(h, &v);
  vpi_printf("vpi: %s=%s\n", name, v.value.str);
}

static PLI_INT32 at1(p_cb_data cb) {
  (void)cb;
  show("top.U_Vh.PixelClk");
  show("top.U_Vh.MixedSig");
  show("top.U_Vh.mixedsig");
  show("top.U_Vh.DATA_IN[2]");
  show("top.U_Vh.Missing");
  show("top.u_vh.MixedSig");
  show("top.Clk");
  show("top.clk");
  show("namecase.PixelClk");
  show("namecase.MixedSig");
  show("namecase.Missing");
  return 0;
}
static void reg(void) {
  s_vpi_time t = {vpiSimTime, 0, 1, 0.0};
  s_cb_data cb = {cbAfterDelay, at1, NULL, &t, NULL, 0, NULL};
  vpi_free_object(vpi_register_cb(&cb));
}
void (*vlog_startup_routines[])(void) = {reg, 0};
