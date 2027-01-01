/* VPI walk of a vpiClassDefn's child iterators (see
 * tests/strings/vpi_class_defn.rs). At the end of simulation it finds the
 * `inspected_c` class defn (top-level vpi_iterate(vpiClassDefn, NULL)), then
 * reports its class-body parameters ({vpiName, vpiLocalParam}) and its
 * methods ({vpiName, vpiType, vpiVirtual}) under vpiParameter / vpiTaskFunc
 * / vpiFunction / vpiTask. Prints `C|...` lines. */
#include <stdio.h>
#include <string.h>
#include "vpi_user.h"
#include "sv_vpi_user.h"

static void walk_class(const char *want) {
    vpiHandle it = vpi_iterate(vpiClassDefn, NULL), d, pit, mit, p, m;
    while (it && (d = vpi_scan(it))) {
        const char *n = vpi_get_str(vpiName, d);
        if (!n || strcmp(n, want))
            continue;
        vpi_printf("C|class %s type %d\n", n, (int)vpi_get(vpiType, d));
        pit = vpi_iterate(vpiParameter, d);
        while (pit && (p = vpi_scan(pit)))
            vpi_printf("C|param %s type %d local %d\n",
                       vpi_get_str(vpiName, p), (int)vpi_get(vpiType, p),
                       (int)vpi_get(vpiLocalParam, p));
        mit = vpi_iterate(vpiTaskFunc, d);
        while (mit && (m = vpi_scan(mit)))
            vpi_printf("C|method %s type %d virtual %d\n",
                       vpi_get_str(vpiName, m), (int)vpi_get(vpiType, m),
                       (int)vpi_get(vpiVirtual, m));
        {
            vpiHandle fit = vpi_iterate(vpiFunction, d), tit = vpi_iterate(vpiTask, d), x;
            vpi_printf("C|vpiFunction:");
            while (fit && (x = vpi_scan(fit)))
                vpi_printf(" %s", vpi_get_str(vpiName, x));
            vpi_printf("\nC|vpiTask:");
            while (tit && (x = vpi_scan(tit)))
                vpi_printf(" %s", vpi_get_str(vpiName, x));
            vpi_printf("\n");
        }
        return;
    }
    vpi_printf("C|class %s NOT FOUND\n", want);
}

static PLI_INT32 late(p_cb_data cb) {
    (void)cb;
    walk_class("inspected_c");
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