#include <string.h>
#include "vpi_user.h"

#define COUNT(a) (sizeof(a) / sizeof((a)[0]))
#define REAL(v) { .format = vpiRealVal, .value.real = (v) }
#define INT(v) { .format = vpiIntVal, .value.integer = (v) }
#define STRING(v) { .format = vpiStringVal, .value.str = (v) }

struct parameter {
    const char *name;
    int local;
    s_vpi_value value;
};

static const struct parameter top_params[] = {
    {"PR", 0, REAL(3.25)}, {"LR", 1, REAL(-1.5)},
    {"PS", 0, REAL(2.5)}, {"LS", 1, REAL(-2.5)},
    {"IP", 0, INT(19)}, {"LI", 1, INT(-11)},
    {"IL", 0, INT(0xa5)}, {"LL", 1, INT(0x3c)},
    {"PT", 0, STRING("parameter")}, {"LT", 1, STRING("localparam")},
};
static const struct parameter child_params[] = {
    {"IP", 0, INT(44)}, {"PR", 0, REAL(8.5)},
};

static int failures;

static void check(int ok, const char *route, const char *name, const char *what, int flag) {
    if (!ok) {
        ++failures;
        vpi_printf("VPI FAIL: %s %s %s (flag %d)\n", route, name, what, flag);
    }
}

static int reads_as(vpiHandle h, s_vpi_value expected) {
    s_vpi_value actual = { .format = expected.format };
    vpi_get_value(h, &actual);
    if (actual.format != expected.format) return 0;
    if (expected.format == vpiRealVal) return actual.value.real == expected.value.real;
    if (expected.format == vpiIntVal) return actual.value.integer == expected.value.integer;
    return actual.value.str && strcmp(actual.value.str, expected.value.str) == 0;
}

/* §37.28 reads return the elaborated value. §38.34 excludes parameters
 * from the writable target list for every put mode. */
static void reject_puts(vpiHandle h, const char *route, const char *name, int type,
                        int local, s_vpi_value expected, s_vpi_value input) {
    check(h != NULL, route, name, "missing handle", 0);
    if (!h) return;
    check(vpi_get(vpiType, h) == type, route, name, "wrong vpiType", 0);
    if (type == vpiParameter)
        check(vpi_get(vpiLocalParam, h) == local, route, name, "wrong vpiLocalParam", 0);
    check(reads_as(h, expected), route, name, "wrong initial value", 0);
    const int flags[] = {vpiNoDelay, vpiInertialDelay, vpiTransportDelay,
                         vpiPureTransportDelay, vpiForceFlag, vpiReleaseFlag};
    s_vpi_time delay = { .type = vpiSimTime, .low = 1000 };
    for (size_t i = 0; i < COUNT(flags); ++i) {
        int flag = flags[i];
        s_vpi_value payload = input;
        (void)vpi_chk_error(NULL);
        vpiHandle event = vpi_put_value(h, &payload, &delay, flag);
        int error = vpi_chk_error(NULL);
        check(event == NULL && error != 0, route, name, "put accepted", flag);
        check(reads_as(h, expected), route, name, "value changed", flag);
    }
}

static void check_param(vpiHandle h, const char *route, const struct parameter *p) {
    s_vpi_value input = p->value;
    if (input.format == vpiRealVal) input.value.real = 99.5;
    else if (input.format == vpiIntVal) input.value.integer = 90;
    else input.value.str = "overwritten";
    reject_puts(h, route, p->name, vpiParameter, p->local, p->value, input);
    if (h) vpi_free_object(h);
}

static vpiHandle by_name(const char *name, vpiHandle scope) {
    return vpi_handle_by_name((PLI_BYTE8 *)name, scope);
}

static void check_scope(const char *name, const struct parameter *params, size_t count) {
    vpiHandle scope = by_name(name, NULL);
    check(scope != NULL, "scope", name, "missing handle", 0);
    if (!scope) return;
    for (size_t i = 0; i < count; ++i)
        check_param(by_name(params[i].name, scope), name, &params[i]);

    unsigned seen = 0;
    vpiHandle iterator = vpi_iterate(vpiParameter, scope);
    vpiHandle h;
    while (iterator && (h = vpi_scan(iterator))) {
        const char *leaf = vpi_get_str(vpiName, h);
        size_t i = 0;
        while (i < count && (!leaf || strcmp(leaf, params[i].name) != 0)) ++i;
        if (i == count) vpi_free_object(h);
        else {
            seen |= 1u << i;
            check_param(h, "iteration", &params[i]);
        }
    }
    check(seen == ((1u << count) - 1), "iteration", name, "missing parameters", 0);
    vpi_free_object(scope);
}

static void check_select(vpiHandle h, const char *route, const char *name, int type, int value) {
    reject_puts(h, route, name, type, 0, (s_vpi_value)INT(value), (s_vpi_value)INT(0));
    if (h) vpi_free_object(h);
}

static void writable(const char *name, s_vpi_value input) {
    vpiHandle h = by_name(name, NULL);
    check(h != NULL, "control", name, "missing handle", 0);
    if (!h) return;
    (void)vpi_chk_error(NULL);
    vpi_put_value(h, &input, NULL, vpiNoDelay);
    check(vpi_chk_error(NULL) == 0, "control", name, "put rejected", vpiNoDelay);
    check(reads_as(h, input), "control", name, "wrong value", vpiNoDelay);
    vpi_free_object(h);
}

static void bulk_put(vpiHandle h, const char *name, int expect_error) {
    check(h != NULL, "array put", name, "missing handle", 0);
    if (!h) return;
    PLI_INT32 index = 0, value = 90;
    s_vpi_arrayvalue input = { .format = vpiIntVal, .value.integers = &value };
    (void)vpi_chk_error(NULL);
    vpi_put_value_array(h, &input, &index, 1);
    check((vpi_chk_error(NULL) != 0) == expect_error, "array put", name, "wrong status", 0);
}

int check_parameter_puts(void) {
    failures = 0;
    check_scope("top", top_params, COUNT(top_params));
    check_scope("top.u", child_params, COUNT(child_params));

    check_select(by_name("top.IL[0]", NULL), "name", "IL[0]", vpiRegBit, 1);
    check_select(by_name("top.AP[0]", NULL), "name", "AP[0]", vpiIntVar, 31);
    vpiHandle il = by_name("top.IL", NULL), ap = by_name("top.AP", NULL);
    PLI_INT32 index = 0;
    check_select(vpi_handle_by_index(il, index), "index", "IL[0]", vpiRegBit, 1);
    check_select(vpi_handle_by_multi_index(il, 1, &index), "multi-index", "IL[0]", vpiRegBit, 1);
    check_select(vpi_handle_by_index(ap, index), "index", "AP[0]", vpiIntVar, 31);
    bulk_put(ap, "AP", 1);
    vpiHandle row = by_name("top.GRID[0]", NULL);
    bulk_put(row, "GRID[0]", 1);
    check_select(by_name("top.GRID[0][0]", NULL), "name", "GRID[0][0]", vpiIntVar, 41);
    if (row) vpi_free_object(row);
    if (il) vpi_free_object(il);
    if (ap) vpi_free_object(ap);

    writable("top.rv", (s_vpi_value)REAL(9.5));
    writable("top.sr", (s_vpi_value)REAL(9.5));
    writable("top.iv", (s_vpi_value)INT(90));
    writable("top.bits", (s_vpi_value)INT(0x5b));
    writable("top.bits[0]", (s_vpi_value)INT(0));
    writable("top.g.PR", (s_vpi_value)REAL(9.5));
    writable("top.v.IP", (s_vpi_value)INT(90));
    vpiHandle words = by_name("top.words", NULL);
    bulk_put(words, "words", 0);
    if (words) vpi_free_object(words);
    return failures;
}
