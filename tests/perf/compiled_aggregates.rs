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
