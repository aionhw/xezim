// IEEE 1800-2023 §3.12.1, §6.18, §7.4, §26.3, §35.5.6, H.7.6 and H.7.8.
typedef int X;
import "DPI-C" dpi_td_scalar = function int dpi_td_unit_scalar(input X x);

typedef int B;
typedef B Scalar;
typedef real BaseReal;
typedef BaseReal AliasReal;
import "DPI-C" dpi_td_scalar = function int dpi_td_alias(input Scalar x);
import "DPI-C" function real dpi_td_scale(input AliasReal x);

// §20.6.2: each packed member contributes eight bits to the bound.
localparam int DPI_MEMBER_WIDTH = 8;
typedef struct packed {
  bit [DPI_MEMBER_WIDTH-1:0] a, b;
} dpi_packed_t;
localparam int DPI_COUNT = ($bits(dpi_packed_t) / 8) + 1;
typedef int dpi_counted_t[DPI_COUNT];
import "DPI-C" dpi_td_scalar = function int dpi_td_count(input int n);
import "DPI-C" function int dpi_td_counted(input dpi_counted_t v);

// §3.12.1 and H.7.8: the member's typedef is bound here.
typedef int dpi_pair_t[2];
typedef struct { dpi_pair_t a; int b; } dpi_unit_group_t;
import "DPI-C" function int dpi_td_unit_group(input dpi_unit_group_t g);
function int dpi_td_export_group(input dpi_unit_group_t g);
  return g.a[0] + 10 * g.a[1] + 100 * g.b;
endfunction
export "DPI-C" function dpi_td_export_group;
import "DPI-C" context function int dpi_td_call_group();

// §20.6.2: a storage declaration supplies the width of the array member.
logic [63:0] dpi_unit_bus;
localparam int DPI_BUS_COUNT = $bits(dpi_unit_bus) / 8;
typedef int dpi_bus_row_t[DPI_BUS_COUNT];
typedef struct { dpi_bus_row_t a; int b; } dpi_bus_group_t;
import "DPI-C" function void dpi_td_fill_bus_group(output dpi_bus_group_t g);
import "DPI-C" function int dpi_td_bus_group(input dpi_bus_group_t g);
function int dpi_td_export_bus(input dpi_bus_row_t v);
  return v[0] + 10 * v[7];
endfunction
export "DPI-C" function dpi_td_export_bus;
import "DPI-C" context function int dpi_td_call_bus();

// §35.5.4: separate C linkage names for subroutines with the same SV name.
function int dpi_td_shadow(input int v);
  return v + 1;
endfunction
export "DPI-C" dpi_td_unit_shadow = function dpi_td_shadow;

function int dpi_td_unit_static(input dpi_pair_t v);
  static int acc = 10;
  acc = acc + v[0] + v[1];
  return acc;
endfunction
export "DPI-C" dpi_td_unit_static_c = function dpi_td_unit_static;

function automatic int dpi_td_hot(input int x);
  return x + 2;
endfunction
export "DPI-C" dpi_td_hot_unit_c = function dpi_td_hot;

// §20.6.1: exporting a function preserves its SV formal type.
typedef dpi_unit_group_t dpi_group_rows_t[2];
function automatic string dpi_td_type_twin(input dpi_group_rows_t v);
  return $typename(v);
endfunction
function automatic string dpi_td_type_export(input dpi_group_rows_t v);
  return $typename(v);
endfunction
export "DPI-C" function dpi_td_type_export;

interface dpi_typedef_array_if;
  typedef int local_t[4];
  import "DPI-C" dpi_td_sum_ints = function int dpi_td_if_sum(input local_t v);
  local_t values = '{1, 2, 3, 4};
  int result;
  initial result = dpi_td_if_sum(values);
  import "DPI-C" context function int dpi_td_call_unit_shadow();
  int unit_export_result;
  initial unit_export_result = dpi_td_call_unit_shadow();
endinterface

module dpi_typedef_array_child(output int scalar_result, local_scalar_result);
  typedef int Y;
  typedef int bare_vec_t;
  typedef int vec3_t;
  typedef int member_array_t;
  typedef int local_t[4];
  import "DPI-C" dpi_td_sum_ints = function int dpi_td_child_sum(input local_t v);
  local_t values = '{1, 2, 3, 4};
  int result;
  initial result = dpi_td_child_sum(values);
  import "DPI-C" dpi_td_scalar = function int dpi_td_child_scalar(input X x);
  import "DPI-C" dpi_td_scalar = function int dpi_td_child_local_scalar(input Y y);
  X value = 42;
  initial begin
    scalar_result = dpi_td_child_scalar(value);
    local_scalar_result = dpi_td_child_local_scalar(42);
  end

  // §6.18 and H.7.8: the array aliases retain the struct's array member.
  typedef int child_pair_t[2];
  typedef struct { child_pair_t a; int b; } child_group_t;
  typedef child_group_t child_row_t[2];
  typedef child_row_t child_alias_t;
  typedef child_alias_t child_rows_t;
  import "DPI-C" function int dpi_td_child_rows(input child_rows_t v);
  import "DPI-C" context function int dpi_td_call_child_shadow();
  function void dpi_td_shadow(output child_rows_t v);
    v[0].a[0] = 1; v[0].a[1] = 2; v[0].b = 3;
    v[1].a[0] = 4; v[1].a[1] = 5; v[1].b = 6;
  endfunction
  export "DPI-C" dpi_td_child_shadow = function dpi_td_shadow;
  child_rows_t rows = '{'{'{1, 2}, 3}, '{'{4, 5}, 6}};
  int rows_result, child_export_result;
  initial begin
    rows_result = dpi_td_child_rows(rows);
    child_export_result = dpi_td_call_child_shadow();
  end
endmodule

// §13.4.1 and §35.7: an unexported local function sharing a $unit export's
// SV name is not a DPI export and may return an unpacked array typedef.
module dpi_typedef_array_local_only;
  typedef int pair_t[2];
  function automatic pair_t dpi_td_shadow(input int x);
    return '{x, x + 10};
  endfunction
  pair_t out;
  initial out = dpi_td_shadow(5);
endmodule

package dpi_typedef_array_pkg;
  typedef real vec3_t[3];
  typedef vec3_t mat_t[2];
  typedef int ints_t[4];
  typedef int T;

  import "DPI-C" function void dpi_td_fill(output vec3_t v);
  import "DPI-C" function void dpi_td_increment(inout ints_t v);
  import "DPI-C" function int dpi_td_matrix(input mat_t a, input vec3_t b[2]);
  import "DPI-C" dpi_td_scalar = function int dpi_td_pkg_scalar(input T x);

  import "DPI-C" function int dpi_td_sum_ints(input ints_t v);

  // Keep the actual in package storage so the method body can compile.
  int runner_values[4] = '{1, 2, 3, 4};
  class Runner;
    function int run();
      int acc = 0;
      for (int i = 0; i < 300; i++)
        acc += dpi_td_sum_ints(runner_values);
      return acc;
    endfunction
  endclass
endpackage

module top;
  import dpi_typedef_array_pkg::*;
  typedef real bare_vec_t[3];
  typedef struct { real v; int k; } sample_t;
  typedef sample_t samples_t[2];
  import "DPI-C" function real dpi_td_sum(input bare_vec_t v);
  import "DPI-C" dpi_td_fill = function void dpi_td_fill_bare(output bare_vec_t v);
  import "DPI-C" function real dpi_td_structs(input samples_t a);
  import "DPI-C" dpi_td_sum = function real dpi_td_sum_qualified(input dpi_typedef_array_pkg::vec3_t v);
  import "DPI-C" context function real dpi_td_call_export();
  export "DPI-C" function dpi_td_export_sum;

  // The child also declares bare_vec_t, as a scalar.
  function real dpi_td_export_sum(input bare_vec_t v);
    return v[0] + 2 * v[1] + 4 * v[2];
  endfunction

  typedef int B[2];
  typedef real AliasReal;
  typedef shortreal BaseReal;
  typedef int member_array_t[3];
  typedef struct {member_array_t a; int b;} group_t;
  group_t group_value = '{'{1,2,3},4};
  import "DPI-C" function int dpi_td_group(input group_t g);
  dpi_typedef_array_local_only local_only();
  dpi_typedef_array_if bus();
  if (1) begin : gen
    typedef int local_t[4];
    import "DPI-C" dpi_td_sum_ints = function int dpi_td_gen_sum(input local_t v);
    local_t values = '{1, 2, 3, 4};
    int result;
    initial result = dpi_td_gen_sum(values);
  end
  typedef int X[2];
  typedef int Y[2];
  typedef int T[2];
  ints_t counters = '{1, 20, 300, 4000};
  int child_scalar_result, child_local_scalar_result;
  dpi_typedef_array_child child(child_scalar_result, child_local_scalar_result);

  bare_vec_t a = '{1.5, 2.5, 3.5}, b;
  vec3_t package_values;
  samples_t samples = '{'{1.5, 10}, '{2.5, 20}};
  mat_t m = '{'{1.0, 2.0, 3.0}, '{4.0, 5.0, 6.0}};
  vec3_t n[2] = '{'{10.0, 20.0, 30.0}, '{40.0, 50.0, 60.0}};
  Runner runner = new;

  typedef int dpi_pair_t[4];
  dpi_counted_t counted = '{1, 2, 3};
  dpi_unit_group_t unit_group = '{'{1, 2}, 3};
  dpi_group_rows_t group_rows;
  dpi_bus_group_t bus_group;
  string exported_type;

  function int dpi_td_shadow(input bare_vec_t v);
    return int'(v[0] + 10 * v[1] + 100 * v[2]);
  endfunction
  export "DPI-C" dpi_td_top_shadow = function dpi_td_shadow;
  import "DPI-C" context function int dpi_td_call_top_shadow();
  import "DPI-C" context function int dpi_td_call_unit_shadow();

  typedef int top_pair_t[2];
  function top_pair_t dpi_td_unit_static(input int x);
    static int acc = 500;
    acc = acc + x;
    return '{acc, acc * 2};
  endfunction
  import "DPI-C" context function int dpi_td_call_unit_static(input int a, input int b);
  top_pair_t static_shadow_out;

  function automatic int dpi_td_hot(input int x);
    return x + 2000;
  endfunction
  import "DPI-C" context function int dpi_td_warm_unit_hot(input int n, input int x);

  initial begin
    #1;
    dpi_td_fill_bus_group(bus_group);
    if ($size(counted) != 3 || dpi_td_count(DPI_COUNT) != 3 ||
        counted[2] != 3 || dpi_td_counted(counted) != 321)
      $fatal(1, "DPI bounds from a compilation-unit packed struct");
    if (dpi_td_unit_group(unit_group) != 321 || dpi_td_call_group() != 321)
      $fatal(1, "DPI compilation-unit struct member typedef");
    if (DPI_BUS_COUNT != 8 || bus_group.a[0] != 1 || bus_group.a[7] != 8 ||
        bus_group.b != 777 || dpi_td_bus_group(bus_group) != 858 ||
        dpi_td_call_bus() != 81)
      $fatal(1, "DPI typedef bound from compilation-unit storage");
    if (bus.unit_export_result != 43 || dpi_td_call_unit_shadow() != 43 ||
        dpi_td_call_top_shadow() != 321 ||
        child.rows_result != 654321 || child.child_export_result != 654321 ||
        local_only.out[0] != 5 || local_only.out[1] != 15)
      $fatal(1, "DPI same-name exports and child struct array layout");
    static_shadow_out = dpi_td_unit_static(3);
    if (static_shadow_out[0] != 503 || static_shadow_out[1] != 1006 ||
        dpi_td_call_unit_static(1, 2) != 13 ||
        dpi_td_call_unit_static(4, 5) != 22)
      $fatal(1, "DPI shadowed $unit static-local export vs local function");
    static_shadow_out = dpi_td_unit_static(4);
    if (static_shadow_out[0] != 507 || static_shadow_out[1] != 1014)
      $fatal(1, "DPI shadowing local static-local cell must stay isolated");
    if (dpi_td_warm_unit_hot(1050, 7) != 9 || dpi_td_hot(7) != 2007)
      $fatal(1, "DPI shadowed $unit compiled free-function cache isolation");
    exported_type = dpi_td_type_export(group_rows);
    if (exported_type != dpi_td_type_twin(group_rows))
      $fatal(1, "Exported function's SV formal type");
    for (int i = 0; i + 6 < exported_type.len(); i++)
      if (exported_type.substr(i, i + 6) == "$unit::")
        $fatal(1, "Internal scope name in $typename");
    if (dpi_td_unit_scalar(42) != 42 || child_scalar_result != 42 ||
        child_local_scalar_result != 42 ||
        dpi_td_pkg_scalar(43) != 43)
      $fatal(1, "DPI scalar typedef shadowing");
    if (dpi_td_alias(42) != 42 || dpi_td_scale(0.1) != 1.0)
      $fatal(1, "DPI scalar alias in compilation-unit scope");
    if (bus.result != 4321 || child.result != 4321 || gen.result != 4321 ||
        dpi_td_group(group_value) != 4321)
      $fatal(1, "DPI array in declaring scope");
    dpi_td_fill_bare(b);
    dpi_td_fill(package_values);
    dpi_td_increment(counters);
    if (counters[0] != 2 || counters[1] != 22 ||
        counters[2] != 303 || counters[3] != 4004)
      $fatal(1, "DPI int array inout");
    // C receives consecutive elements, including both fields of each struct.
    if (dpi_td_sum(a) != 7.5 || dpi_td_sum_qualified(package_values) != 34.5 ||
        b[0] != 10.0 || b[1] != 11.5 ||
        b[2] != 13.0 || dpi_td_structs(samples) != 34.0)
      $fatal(1, "DPI real or struct array");
    // The outer and inner unpacked dimensions reach C in that order.
    if (dpi_td_matrix(m, n) != 674)
      $fatal(1, "DPI chained or mixed dimensions");
    if (dpi_td_call_export() != 421.0 || runner.run() != 1296300)
      $fatal(1, "DPI export or class method");
    $display("TEST_PASS");
    $finish;
  end
endmodule
