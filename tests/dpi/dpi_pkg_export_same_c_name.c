/* Two packages export `who` under one C name (IEEE 1800-2017 sec. 35.5.3).
 * A context import declared in a package runs in that package's scope, so
 * its call of who() reaches that package's export; svSetScope picks one
 * by name. dpi_pkg_export_same_c_name_test.sv checks the results.
 */
#include "svdpi.h"

extern int who(void);

int call_who_a(void) { return who(); }
int call_who_b(void) { return who(); }

/* who() of the scope named `path`, the caller's scope restored after. */
int call_who_in(const char *path) {
    svScope prev = svSetScope(svGetScopeFromName(path));
    int r = who();
    svSetScope(prev);
    return r;
}
