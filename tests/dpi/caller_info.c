/* IEEE 1800-2023 Annex H.9.3: svGetCallerInfo reports the SystemVerilog
 * file and line of the import call that is running. */
#include <stdio.h>
#include <string.h>
#include "svdpi.h"

static void report(const char *who) {
    const char *file = "unset";
    int line = -1;
    int got = svGetCallerInfo(&file, &line);
    const char *base = strrchr(file, '/');
    printf("T|%s got=%d file=%s line=%d\n", who, got, base ? base + 1 : file, line);
    fflush(stdout);
}

int where_f(int v) {
    report("func");
    return v + 1;
}

int where_task(int v) {
    report("task");
    (void)v;
    return 0;
}

int inner(int v) {
    report("inner");
    return v * 2;
}

int outer(int v) {
    report("outer");
    return v;
}
