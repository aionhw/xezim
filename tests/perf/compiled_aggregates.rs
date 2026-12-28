//! IEEE 1800-2023 §§7.2, 7.5, 7.6, 7.10, 12.5.4 and 12.7.3.
use super::virtual_interface_reads::run;

#[test]
fn struct_copies_snapshot_elements_and_preserve_queue_order() {
    let text = run(r#"
typedef struct { int x; int y; } pair_t;
class bag;
  pair_t a[2], q[$], d[], bykey[string];
  function void fill();
    d = new[2];
    a[0] = '{y: 5, x: 3};
    a[1] = a[0];
    a[0].x = 9;
    q.push_back(a[1]);
    q.push_back('{7, 11});
    d[1] = q[1];
    bykey["k"] = d[1];
    bykey["k"].x = 12;
  endfunction
endclass
module top;
  initial begin
    bag b = new;
    b.fill();
    $display("data %0d %0d %0d %0d %0d %0d",b.a[0].x,b.q[0].x,b.q[0].y,b.d[1].x,b.bykey["k"].x,b.bykey["k"].y);
  end
endmodule
"#);
    assert!(text.contains("data 9 3 5 7 12 11"), "{text}");
    assert!(text.contains("runs-compiled scope=bag.fill"), "{text}");
    assert!(text.contains(" fallbacks=0"), "{text}");
}

#[test]
fn case_inside_takes_first_match_and_evaluates_selector_once() {
    let text = run(r#"
module top;
  int calls, result;
  function automatic int pick();
    calls++;
    return 6;
  endfunction
  initial begin
    case (pick()) inside
      [1:4], 4'b01?0: result = 1;
      6: result = 2;
      default: result = 3;
    endcase
    $display("case %0d calls %0d", result, calls);
  end
endmodule
"#);
    assert!(text.contains("case 1 calls 1"), "{text}");
    assert!(text.contains(" fallbacks=0"), "{text}");
}

/// §26.3, §7.8.2 and §18.13.1. An unrelated local with the same
/// spelling must not be used for a package-qualified associative array.
#[test]
fn package_keys_and_local_shadow_are_distinct() {
    let text = run(r#"
package p;
  int count;
  int seen[int unsigned];
  class tracker;
    function void sample();
      int unsigned key;
      int seen;
      seen = 7;
      key = $urandom();
      p::seen[key] = p::count;
      p::count++;
      $display("sample %0d %0d", seen, p::seen[key]);
      $fflush;
    endfunction
  endclass
endpackage
module top;
  initial begin
    p::tracker t = new;
    t.sample();
    t.sample();
  end
endmodule
"#);
    assert!(
        text.contains("sample 7 0") && text.contains("sample 7 1"),
        "{text}"
    );
    assert!(
        text.contains("runs-compiled scope=tracker.sample"),
        "{text}"
    );
    assert!(text.contains(" fallbacks=0"), "{text}");
}

/// §7.4.1 and §12.7.3. A range addresses whole packed elements.
#[test]
fn packed_indices_and_slices_follow_declaration_direction() {
    let text = run(r#"
class words;
  bit [0:2][7:0] asc;
  bit [2:0][7:0] desc;
  function void fill();
    foreach (asc[i]) asc[i] = i + 1;
    foreach (desc[j]) desc[j] = j + 1;
    $display("words %h %h", asc[0:1], desc[2:1]);
  endfunction
endclass
module top;
  initial begin
    words w = new;
    w.fill();
  end
endmodule
"#);
    assert!(text.contains("words 0102 0302"), "{text}");
    assert!(text.contains("runs-compiled scope=words.fill"), "{text}");
    assert!(text.contains(" fallbacks=0"), "{text}");
}

// §7.5, §8.25, §12.7.3. A row can be empty or change size between calls.
#[test]
fn nested_foreach_tracks_row_lengths_and_breaks_the_entire_loop() {
    let text = run(r#"
class rows;
  int a[][];
  function int sum();
    int t = 0;
    foreach(a[i,j]) begin
      if (a[i][j] == 3) continue;
      if (a[i][j] == 5) break;
      t += a[i][j];
    end
    return t;
  endfunction
endclass
module top;
  initial begin
    rows r = new;
    r.a = new[4];
    r.a[0] = new[2]; r.a[0][0]=1; r.a[0][1]=3;
    r.a[2] = new[2]; r.a[2][0]=4; r.a[2][1]=5;
    r.a[3] = new[1]; r.a[3][0]=8;
    $display("first %0d",r.sum());
    r.a[2] = new[0];
    $display("second %0d",r.sum());
  end
endmodule
"#);
    assert!(
        text.contains("first 5") && text.contains("second 9"),
        "{text}"
    );
    assert!(text.contains("runs-compiled scope=rows.sum"), "{text}");
    assert!(text.contains(" fallbacks=0"), "{text}");
}

// §3.14.2.3, §20.4.3, §21.2.1. A package clock can have a different
// unit from the module issuing the call. Time fields consume no data slots.
#[test]
fn console_package_clock_keeps_declaring_scope_and_argument_order() {
    let text = run(r#"
package timers;
  timeunit 1ns; timeprecision 1ps;
  function automatic void show(int n);
    $display("clock %0d %0t %0d %0t",n,$time,n+1,$stime);
  endfunction
endpackage
module top;
  timeunit 1ps; timeprecision 1ps;
  initial begin
    $timeformat(-12,0,"ps",0);
    #1600 timers::show(7);
    #1000 timers::show(9);
  end
endmodule
"#);
    assert!(text.contains("clock 7 2000ps 8 2000ps"), "{text}");
    assert!(text.contains("clock 9 3000ps 10 3000ps"), "{text}");
    assert!(text.contains(" fallbacks=0"), "{text}");
}

// §6.21: explicit static initialization runs once per process cell.
#[test]
fn static_literal_survives_repeated_clock_edges() {
    let text = run(r#"
module top;
  bit clk;
  int result;
  always @(posedge clk) begin static int x=7; x++; result=x; end
  initial begin
    repeat(3) begin #1 clk=1; #1 clk=0; end
    $display("counter %0d",result);
  end
endmodule
"#);
    assert!(text.contains("counter 10"), "{text}");
    assert!(text.contains(" fallbacks=0"), "{text}");
}

// §7.2.2, §8.9, §8.25, §10.7 and §13.5.3. Exercise the source fixtures
// with profiling as well as their value checks in the classes suite.
#[test]
fn class_property_and_static_array_methods_stay_compiled() {
    for source in [
        include_str!("../classes/compiled_method_struct_property_copy.sv"),
        include_str!("../classes/static_array_elem_type_fit.sv"),
    ] {
        let text = run(source);
        assert!(text.contains("PASS") && !text.contains("FAIL"), "{text}");
        assert!(text.contains("runs-compiled scope="), "{text}");
        assert!(text.contains(" fallbacks=0"), "{text}");
    }
}

// §7.10.2, §8.14. A derived property of a different shape must not
// capture a base method's store. Verify both paths on the same object.
#[test]
fn lexical_collection_stores_retain_the_declaring_class() {
    let text = run(include_str!("../classes/shadowed_collection_access.sv"));
    assert!(text.contains("PASS base handle nd"), "{text}");
    assert!(
        text.contains("PASS nested") && !text.contains("FAIL"),
        "{text}"
    );
    assert!(text.contains(" fallbacks=0"), "{text}");
}

// §10.4.2: an indexed member NBA captures the RHS before the update
// region, and the last assignment wins when a target repeats.
#[test]
fn member_nba_preserves_scheduling_and_rhs_snapshot() {
    let text = run(r#"
typedef struct { bit [7:0] data[2]; } packet_t;
class holder;
  packet_t p;
endclass
module top;
  holder h;
  bit clk;
  int x=21;
  always @(posedge clk) begin
    h.p.data[0] <= 1;
    h.p.data[0] <= x;
    x=33;
  end
  initial begin
    h=new;
    #1 clk=1;
    #0 $display("now %0d",h.p.data[0]);
    #1 $display("later %0d",h.p.data[0]);
  end
endmodule
"#);
    assert!(
        text.contains("now 0") && text.contains("later 21"),
        "{text}"
    );
    assert!(text.contains(" fallbacks=0"), "{text}");
}
