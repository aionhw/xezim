#include <string.h>
#include "vpi_user.h"
#include "sv_vpi_user.h"

static PLI_INT32 compare_arrays(PLI_BYTE8 *u) {
  (void)u;
  const char *names[] = {"top.down", "top.up"};
  vpiHandle top = vpi_handle_by_name((PLI_BYTE8 *)"top", NULL);
  if (!top) {
    vpi_printf("FAIL: no top handle\n");
    return 0;
  }

  for (int i = 0; i < 2; i++) {
    vpiHandle by_name = vpi_handle_by_name((PLI_BYTE8 *)names[i], NULL);
    if (!by_name) {
      vpi_printf("FAIL: no name handle for %s\n", names[i]);
      continue;
    }
    vpiHandle it = vpi_iterate(vpiRegArray, top);
    vpiHandle scanned = NULL;
    vpiHandle h;

    while (it && (h = vpi_scan(it))) {
      if (!strcmp(vpi_get_str(vpiFullName, h), names[i])) {
        scanned = h;
        break;
      }
    }

    if (scanned == NULL) {
      vpi_printf("FAIL: no scanned handle for %s\n", names[i]);
      continue;
    }

    vpiHandle again = vpi_handle_by_name((PLI_BYTE8 *)names[i], NULL);
    vpi_printf("CHK|%s same=%d again=%d\n", names[i],
               vpi_compare_objects(by_name, scanned),
               vpi_compare_objects(by_name, again));
  }

  vpiHandle down = vpi_handle_by_name((PLI_BYTE8 *)"top.down", NULL);
  vpiHandle up = vpi_handle_by_name((PLI_BYTE8 *)"top.up", NULL);
  vpi_printf("CHK|distinct=%d\n", vpi_compare_objects(down, up));
  return 0;
}

static void register_compare(void) {
  s_vpi_systf_data data = {
      vpiSysTask, 0, "$compare", compare_arrays, 0, 0, 0};
  vpi_register_systf(&data);
}

void (*vlog_startup_routines[])(void) = {register_compare, 0};
