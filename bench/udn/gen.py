#!/usr/bin/env python3
"""Write the bench/udn cases: one net with four drivers, 1,000,000 updates.

Every case runs the same loop: at each 1 fs step one driver (round robin)
takes a new value, so each step is one driver change and one re-resolution
of the net. The cases differ only in the net the drivers feed. The net is
read once at the end so a wrong sum shows up as a wrong final line.

    b_none         the loop and the four driver variables, no net
    b_wreal        wreal net; xezim sums multiple wreal drivers
    b_pair         two `nettype real ... with resolve_sum` nets, g and j;
                   only j's drivers change
    b_struct       one `nettype struct {real g; real j;}` net, field-sum
                   resolution; each step writes field j of one driver struct
    b_structwhole  as b_struct, but each step assigns the whole driver struct
    b_struct6      a six-field Norton struct (g, j, dj, t_ev, v_lo, v_hi) with
                   its resolve_norton; each step writes field j

usage: python3 gen.py [N]   (default N = 1000000)
"""
import sys
from pathlib import Path

N = int(sys.argv[1]) if len(sys.argv) > 1 else 1_000_000
HERE = Path(__file__).resolve().parent

HEAD = "`timescale 1fs/1fs\n"


def loop(update):
    """The shared stimulus. `update` is a format string with {k} (driver
    index) and {v} (the new value expression)."""
    arms = "\n".join("        %d: %s" % (k, update.format(k=k, v="real'(i)"))
                     for k in range(4))
    return (
        "  int i;\n"
        "  initial begin\n"
        "    for (i = 0; i < %d; i++) begin\n"
        "      #1;\n"
        "      case (i & 3)\n%s\n"
        "      endcase\n"
        "    end\n"
        "    #1 $display(\"FINAL %%s\", result());\n"
        "    $finish;\n"
        "  end\n" % (N, arms))


PKG_SUM = (
    "package bp;\n"
    "  function automatic real resolve_sum(input real drivers[]);\n"
    "    real total;\n"
    "    total = 0.0;\n"
    "    foreach (drivers[k]) total += drivers[k];\n"
    "    return total;\n"
    "  endfunction\n"
    "  nettype real rsum with resolve_sum;\n"
    "  typedef struct { real g; real j; } gj_t;\n"
    "  function automatic gj_t resolve_gj(input gj_t drivers[]);\n"
    "    gj_t tot;\n"
    "    tot.g = 0.0;\n"
    "    tot.j = 0.0;\n"
    "    foreach (drivers[k]) begin\n"
    "      tot.g += drivers[k].g;\n"
    "      tot.j += drivers[k].j;\n"
    "    end\n"
    "    return tot;\n"
    "  endfunction\n"
    "  nettype gj_t gjnet with resolve_gj;\n"
    "endpackage\n")

CASES = {}

CASES["b_none"] = HEAD + (
    "module top;\n"
    "  real d0 = 0.0, d1 = 0.0, d2 = 0.0, d3 = 0.0;\n"
    "  function automatic string result();\n"
    "    return $sformatf(\"%g\", d0 + d1 + d2 + d3);\n"
    "  endfunction\n"
    + loop("d{k} = {v};") +
    "endmodule\n")

CASES["b_wreal"] = HEAD + (
    "module top;\n"
    "  real d0 = 0.0, d1 = 0.0, d2 = 0.0, d3 = 0.0;\n"
    "  wreal n;\n"
    "  assign n = d0;\n  assign n = d1;\n  assign n = d2;\n  assign n = d3;\n"
    "  function automatic string result();\n"
    "    return $sformatf(\"%g\", n);\n"
    "  endfunction\n"
    + loop("d{k} = {v};") +
    "endmodule\n")

CASES["b_pair"] = HEAD + PKG_SUM + (
    "module top;\n"
    "  import bp::*;\n"
    "  real g0 = 1.0, g1 = 2.0, g2 = 3.0, g3 = 4.0;\n"
    "  real j0 = 0.0, j1 = 0.0, j2 = 0.0, j3 = 0.0;\n"
    "  rsum g, j;\n"
    + "".join("  assign g = g%d;\n  assign j = j%d;\n" % (k, k) for k in range(4)) +
    "  function automatic string result();\n"
    "    return $sformatf(\"%g %g\", g, j);\n"
    "  endfunction\n"
    + loop("j{k} = {v};") +
    "endmodule\n")


def struct_case(update, init):
    return HEAD + PKG_SUM + (
        "module top;\n"
        "  import bp::*;\n"
        "  gj_t d0, d1, d2, d3;\n"
        "  gjnet n;\n"
        "  assign n = d0;\n  assign n = d1;\n  assign n = d2;\n  assign n = d3;\n"
        "  initial begin\n%s  end\n"
        "  function automatic string result();\n"
        "    return $sformatf(\"%%g %%g\", n.g, n.j);\n"
        "  endfunction\n" % init
        + loop(update) +
        "endmodule\n")


INIT_GJ = "".join("    d%d.g = %d.0;\n    d%d.j = 0.0;\n" % (k, k + 1, k) for k in range(4))
CASES["b_struct"] = struct_case("d{k}.j = {v};", INIT_GJ)
# Whole-struct write: each driver keeps its own g (k+1), so the result
# matches b_struct exactly.
CASES["b_structwhole"] = struct_case("d{k} = '{{g: G{k}, j: {v}}};", INIT_GJ)
for k in range(4):
    CASES["b_structwhole"] = CASES["b_structwhole"].replace("G%d" % k, "%d.0" % (k + 1))

PKG_NORTON = (HERE / "s2r_norton_pkg.sv").read_text()
INIT_N = "".join(
    "    d%d.g = %d.0;\n    d%d.j = 0.0;\n    d%d.dj = 0.0;\n    d%d.t_ev = 0.0;\n"
    "    d%d.v_lo = 1.0;\n    d%d.v_hi = 0.0;\n" % (k, k + 1, k, k, k, k, k) for k in range(4))
CASES["b_struct6"] = HEAD + PKG_NORTON + (
    "module top;\n"
    "  import s2r_bench_pkg::*;\n"
    "  s2r_norton_t d0, d1, d2, d3;\n"
    "  s2r_norton n;\n"
    "  assign n = d0;\n  assign n = d1;\n  assign n = d2;\n  assign n = d3;\n"
    "  initial begin\n%s  end\n"
    "  function automatic string result();\n"
    "    return $sformatf(\"%%g %%g\", n.g, n.j);\n"
    "  endfunction\n" % INIT_N
    + loop("d{k}.j = {v};") +
    "endmodule\n")

for name, text in CASES.items():
    assert "{k}" not in text and "{v}" not in text, name
    (HERE / (name + ".sv")).write_text(text)
    print("wrote", name + ".sv")
