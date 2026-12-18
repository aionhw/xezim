/* VPI walk of the interface instance arrays of
 * tests/dpi/vpi_interface_array.sv (see tests/strings/vpi_interface_array.rs).
 * At time 1 it looks each array up by name, prints its type, size and name,
 * the elements vpi_iterate(vpiInterface, ...) gives, and one member read
 * through vpi_handle_by_index. Prints `T|...` lines. */
#include <stdio.h>
#include <string.h>
#include "vpi_user.h"
#include "sv_vpi_user.h"

static void walk(const char *n, int pick) {
    vpiHandle h = vpi_handle_by_name((PLI_BYTE8 *)n, NULL), it, e, d;
    s_vpi_value v;
    if (!h) {
        vpi_printf("T|%s|no handle\n", n);
        return;
    }
    char name[128];
    const char *short_name = vpi_get_str(vpiName, h);
    /* Successive string queries may use the same simulator-owned buffer. */
    snprintf(name, sizeof name, "%s", short_name ? short_name : "<none>");
    const char *full_name = vpi_get_str(vpiFullName, h);
    vpi_printf("T|%s|type %d size %d name %s full %s\n", n, (int)vpi_get(vpiType, h),
               (int)vpi_get(vpiSize, h), name, full_name ? full_name : "<none>");
    it = vpi_iterate(vpiInterface, h);
    while (it && (e = vpi_scan(it)))
        vpi_printf("T|%s|elem %s type %d\n", n, vpi_get_str(vpiFullName, e), (int)vpi_get(vpiType, e));
    e = vpi_handle_by_index(h, pick);
    if (!e) {
        vpi_printf("T|%s|no element %d\n", n, pick);
        return;
    }
    d = vpi_handle_by_name((PLI_BYTE8 *)"d", e);
    if (!d) {
        vpi_printf("T|%s|no member d of %s\n", n, vpi_get_str(vpiFullName, e));
        return;
    }
    v.format = vpiHexStrVal;
    vpi_get_value(d, &v);
    vpi_printf("T|%s|[%d] %s.d = %s\n", n, pick, vpi_get_str(vpiFullName, e), v.value.str);
}

static PLI_INT32 late(p_cb_data cb) {
    (void)cb;
    walk("top.a", 1);
    walk("top.r", 3);
    {
        vpiHandle s = vpi_handle_by_name((PLI_BYTE8 *)"top.s", NULL);
        vpi_printf("T|top.s|type %d\n", s ? (int)vpi_get(vpiType, s) : -1);
    }
    return 0;
}

static PLI_INT32 start(p_cb_data cb) {
    s_cb_data d;
    s_vpi_time t;
    (void)cb;
    memset(&d, 0, sizeof d);
    t.type = vpiSimTime;
    t.high = 0;
    t.low = 1;
    d.reason = cbAfterDelay;
    d.cb_rtn = late;
    d.time = &t;
    vpi_register_cb(&d);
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
