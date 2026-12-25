//! IEEE 1800-2023 §40.5: `vpi_control` coverage operations and the coverage
//! type properties of an instance.
use super::vpi_callbacks::{lines_with, run};

const APP: &str = r#"
#include <stdio.h>
#include <string.h>
#include "vpi_user.h"
#include "sv_vpi_user.h"

static vpiHandle named(int type, vpiHandle scope, const char *name) {
    vpiHandle it = vpi_iterate(type, scope), h;
    while (it && (h = vpi_scan(it))) {
        const char *n = vpi_get_str(vpiName, h);
        if (n && !strcmp(n, name)) {
            vpi_free_object(it);
            return h;
        }
    }
    return NULL;
}

static PLI_INT32 report(PLI_BYTE8 *unused) {
    vpiHandle top = vpi_handle_by_name("top", NULL);
    vpiHandle u = vpi_handle_by_name("top.u", NULL);
    vpiHandle ap = named(vpiAssertion, u, "ap");
    int covered = vpi_get(vpiStatementCoverage, u);
    vpi_printf("V items %d %d\n", covered > 0, vpi_get(vpiAssertCoverage, u));
    vpi_printf("V fsm %d\n", vpi_get(vpiFsmStateCoverage, u));
    vpi_printf("V check %d %d\n",
               vpi_control(vpiCoverageCheck, vpiStatementCoverage, u),
               vpi_control(vpiCoverageCheck, vpiToggleCoverage, u));
    vpi_printf("V save %d\n", vpi_control(vpiCoverageSave, vpiStatementCoverage, "cov"));
    int reset = vpi_control(vpiCoverageReset, vpiStatementCoverage, u);
    int left = vpi_get(vpiStatementCoverage, u);
    vpi_printf("V reset %d %d %d\n", reset, left, vpi_get(vpiStatementCoverage, top) > 0);
    int merge = vpi_control(vpiCoverageMerge, vpiStatementCoverage, "cov");
    vpi_printf("V merge %d %d\n", merge, vpi_get(vpiStatementCoverage, u) == covered);
    int off = vpi_control(vpiCoverageStop, vpiStatementCoverage, u);
    vpi_printf("V stop start %d %d\n", off, vpi_control(vpiCoverageStart, vpiStatementCoverage, u));
    int one = vpi_control(vpiCoverageReset, vpiAssertCoverage, ap);
    vpi_printf("V assertion %d %d\n", one, vpi_get(vpiAssertCoverage, u));
    int wrong = vpi_control(vpiCoverageReset, vpiStatementCoverage, ap);
    vpi_printf("V wrong %d %d\n", wrong, vpi_chk_error(NULL) != 0);
    return 0;
}

static void setup(void) {
    s_vpi_systf_data tf = {vpiSysTask, 0, "$report", report, NULL, NULL, NULL};
    vpi_register_systf(&tf);
}

void (*vlog_startup_routines[])(void) = {setup, 0};
"#;

const DESIGN: &str = "\
module sub(input logic clk);
  int n = 0;
  always @(posedge clk) n = n + 1;
  ap: assert property (@(posedge clk) 1'b1);
  sibling: assert property (@(posedge clk) n >= 0);
endmodule
module top;
  logic clk = 0;
  sub u(clk);
  initial begin
    repeat (4) #5 clk = ~clk;
    #1 $report;
    $finish;
  end
endmodule
";

#[test]
fn vpi_control_drives_coverage_collection() {
    let (text, ok) = run(
        "coverage_control",
        APP,
        DESIGN,
        &["--code-coverage=statement"],
    );
    assert!(ok, "{text}");
    assert_eq!(
        lines_with(&text, &["V "]),
        [
            "V items 1 2",
            "V fsm 0",
            "V check 1 0",
            "V save 1",
            "V reset 1 0 1",
            "V merge 1 1",
            "V stop start 1 1",
            "V assertion 1 1",
            "V wrong 0 1",
        ],
        "{text}"
    );
}
