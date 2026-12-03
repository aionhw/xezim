#include <stddef.h>
#include "vpi_user.h"

static int failures;

/* §38.34: no put mode writes a parameter, a select of one or a member of a
 * structure parameter; each keeps the value it had at the end of
 * elaboration (§37.28). */
static void reject(const char *name, int expected) {
    vpiHandle h = vpi_handle_by_name((PLI_BYTE8 *)name, NULL);
    if (!h) {
        ++failures;
        vpi_printf("VPI FAIL: %s missing handle\n", name);
        return;
    }
    const int flags[] = {vpiNoDelay, vpiForceFlag};
    for (size_t i = 0; i < sizeof flags / sizeof flags[0]; ++i) {
        s_vpi_value v = {.format = vpiIntVal};
        v.value.integer = 0;
        (void)vpi_chk_error(NULL);
        vpi_put_value(h, &v, NULL, flags[i]);
        int error = vpi_chk_error(NULL);
        s_vpi_value got = {.format = vpiIntVal};
        vpi_get_value(h, &got);
        if (error == 0 || got.value.integer != expected) {
            ++failures;
            vpi_printf("VPI FAIL: %s flag %d error %d value %d\n", name, flags[i], error,
                       (int)got.value.integer);
        }
    }
    vpi_free_object(h);
}

int check_parameter_paths(void) {
    failures = 0;
    reject("param_pkg::PP", 7);
    reject("param_pkg::PL", 15);
    reject("param_pkg::PL[0]", 1);
    reject("top.i0.W", 8);
    reject("top.s0.SP", 5);
    reject("top.g[1].GP", 21);
    reject("top.S.a", 1);
    reject("top.U.y", 6);
    return failures;
}
